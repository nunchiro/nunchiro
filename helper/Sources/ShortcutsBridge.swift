import CryptoKit
import Darwin
import Foundation
import SQLite3

/// Shortcuts bridge with stable-identifier keying, strict subprocess hardening, and fail-closed
/// action-content hash verification (never requiring Full Disk Access and never forging hashes
/// over empty/NULL action blobs).
enum ShortcutsBridge {
    private static let shortcutsBin = "/usr/bin/shortcuts"
    private static let listTimeoutSeconds: TimeInterval = 10.0
    private static let runTimeoutSeconds: TimeInterval = 30.0
    private static let maxOutputBytes = 256 * 1024

    static func list() throws -> [String: Any] {
        let items = try listShortcuts()
        let hashesById = readShortcutActionHashesByIdentifier()
        let rows: [[String: Any]] = items.map { item in
            var row: [String: Any] = [
                "name": item.name,
                "identifier": item.identifier,
            ]
            if let sha = hashesById[item.identifier] {
                row["content_sha256"] = sha
                row["hash_available"] = true
            } else {
                row["hash_available"] = false
            }
            return row
        }
        return ["shortcuts": rows]
    }

    static func run(args: [String: Any]) throws -> [String: Any] {
        let reqName = (args["name"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        let reqId = (args["identifier"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (reqId != nil && !reqId!.isEmpty) || (reqName != nil && !reqName!.isEmpty) else {
            throw HelperError.message("shortcut_run: missing `identifier` or `name`")
        }
        guard let expectedSha = args["content_sha256"] as? String,
              expectedSha.count == 64,
              expectedSha.allSatisfy({ ("0"..."9").contains($0) || ("a"..."f").contains($0) }) else {
            throw HelperError.message("shortcut_run: missing 64-char lowercase `content_sha256`")
        }

        let items = try listShortcuts()
        let resolved: ListedShortcut
        if let id = reqId, !id.isEmpty {
            guard let match = items.first(where: { $0.identifier == id }) else {
                throw HelperError.message("shortcut_run: shortcut identifier not found: \(id)")
            }
            if let name = reqName, !name.isEmpty, match.name != name {
                throw HelperError.message("shortcut_run: shortcut name mismatch for identifier \(id)")
            }
            resolved = match
        } else {
            let name = reqName!
            let matches = items.filter { $0.name == name }
            if matches.isEmpty {
                throw HelperError.message("shortcut_run: shortcut not found: \(name)")
            }
            if matches.count > 1 {
                throw HelperError.message("shortcut_run: ambiguous duplicate shortcut name `\(name)`; specify `identifier`")
            }
            resolved = matches[0]
        }

        // Fail closed cleanly if macOS seals Shortcuts.sqlite behind Full Disk Access:
        // NEVER execute an unverified shortcut and NEVER hash empty/NULL action bytes.
        let hashesById = readShortcutActionHashesByIdentifier()
        guard let liveSha = hashesById[resolved.identifier] else {
            throw HelperError.message(
                "hands_shortcut_hash_unavailable: macOS seals Shortcut action definitions behind Full Disk Access; cannot verify content hash for \(resolved.name) (\(resolved.identifier)) without FDA"
            )
        }
        if liveSha != expectedSha {
            throw HelperError.message(
                "hands_shortcut_revoked: shortcut_hash_mismatch expected=\(expectedSha) live=\(liveSha)"
            )
        }

        let inputData = (args["input"] as? String)?.data(using: .utf8)
        // A shortcut changes things too: none starts once the owner stopped the helper.
        try ActGate.shared.refuseIfEnding("shortcut_run")
        // Always pass `--` before the shortcut identifier to prevent `-`-prefixed option injection.
        let output = try runSubprocess(
            arguments: ["run", "--", resolved.identifier],
            stdinData: inputData,
            timeoutSeconds: runTimeoutSeconds
        )
        if output.timedOut {
            throw HelperError.message(
                "shortcut_run_ambiguous: timed out after \(Int(runTimeoutSeconds))s"
            )
        }
        if output.status != 0 {
            throw HelperError.message(
                "shortcut_run_ambiguous: failed after start (exit \(output.status)): \(output.stderr.trimmingCharacters(in: .whitespacesAndNewlines))"
            )
        }
        return [
            "name": resolved.name,
            "identifier": resolved.identifier,
            "content_sha256": liveSha,
            "output": output.stdout,
            "truncated": output.stdoutTruncated,
        ]
    }

    private struct ListedShortcut {
        let name: String
        let identifier: String
    }

    private struct SubprocessOutput {
        let status: Int32
        let stdout: String
        let stderr: String
        let stdoutTruncated: Bool
        let timedOut: Bool
    }

    /// Runs `/usr/bin/shortcuts` with concurrent stdout/stderr draining BEFORE `waitUntilExit()`,
    /// bounded output byte caps (below FRAME_BYTES), and a hard execution timeout.
    private static func runSubprocess(
        arguments: [String],
        stdinData: Data?,
        timeoutSeconds: TimeInterval
    ) throws -> SubprocessOutput {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: shortcutsBin)
        proc.arguments = arguments
        proc.environment = ["PATH": "/usr/bin:/bin", "HOME": NSHomeDirectory()]

        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        proc.standardOutput = stdoutPipe
        proc.standardError = stderrPipe

        let stdinPipe: Pipe?
        if stdinData != nil {
            let p = Pipe()
            proc.standardInput = p
            stdinPipe = p
        } else {
            stdinPipe = nil
        }

        try proc.run()

        // Write stdin asynchronously and close immediately so large input never deadlocks.
        if let data = stdinData, let p = stdinPipe {
            DispatchQueue.global(qos: .userInitiated).async {
                p.fileHandleForWriting.write(data)
                try? p.fileHandleForWriting.close()
            }
        }

        // Drain stdout and stderr concurrently BEFORE waitUntilExit() with strict byte caps.
        let group = DispatchGroup()
        var outData = Data()
        var errData = Data()
        var outTruncated = false

        group.enter()
        DispatchQueue.global(qos: .userInitiated).async {
            let (d, t) = drainCapped(handle: stdoutPipe.fileHandleForReading, limit: maxOutputBytes)
            outData = d
            outTruncated = t
            group.leave()
        }
        group.enter()
        DispatchQueue.global(qos: .userInitiated).async {
            let (d, _) = drainCapped(handle: stderrPipe.fileHandleForReading, limit: 64 * 1024)
            errData = d
            group.leave()
        }

        let exitSem = DispatchSemaphore(value: 0)
        proc.terminationHandler = { _ in exitSem.signal() }
        var timedOut = false
        if exitSem.wait(timeout: .now() + timeoutSeconds) == .timedOut {
            timedOut = true
            proc.terminate()
            if exitSem.wait(timeout: .now() + 1.0) == .timedOut {
                kill(proc.processIdentifier, SIGKILL)
                _ = exitSem.wait(timeout: .now() + 1.0)
            }
        }
        proc.waitUntilExit()
        group.wait()

        return SubprocessOutput(
            status: proc.terminationStatus,
            stdout: String(decoding: outData, as: UTF8.self),
            stderr: String(decoding: errData, as: UTF8.self),
            stdoutTruncated: outTruncated,
            timedOut: timedOut
        )
    }

    private static func drainCapped(handle: FileHandle, limit: Int) -> (Data, Bool) {
        var collected = Data()
        var truncated = false
        while true {
            let chunk = handle.availableData
            if chunk.isEmpty { break }
            if collected.count < limit {
                let remaining = limit - collected.count
                if chunk.count <= remaining {
                    collected.append(chunk)
                } else {
                    collected.append(chunk.prefix(remaining))
                    truncated = true
                }
            } else {
                truncated = true
            }
        }
        return (collected, truncated)
    }

    private static func listShortcuts() throws -> [ListedShortcut] {
        let res = try runSubprocess(
            arguments: ["list", "--show-identifiers"],
            stdinData: nil,
            timeoutSeconds: listTimeoutSeconds
        )
        if res.timedOut {
            throw HelperError.message("shortcut_list timed out")
        }
        guard res.status == 0 else {
            throw HelperError.message("shortcut_list failed (exit \(res.status))")
        }
        return res.stdout.split(separator: "\n").compactMap { rawLine in
            let line = String(rawLine).trimmingCharacters(in: .whitespacesAndNewlines)
            if line.isEmpty { return nil }
            guard let openParen = line.lastIndex(of: "("), line.hasSuffix(")") else {
                return nil
            }
            let name = String(line[..<openParen]).trimmingCharacters(in: .whitespaces)
            let idStart = line.index(after: openParen)
            let idEnd = line.index(before: line.endIndex)
            let ident = String(line[idStart..<idEnd]).trimmingCharacters(in: .whitespaces)
            guard !name.isEmpty, !ident.isEmpty else { return nil }
            return ListedShortcut(name: name, identifier: ident)
        }
    }

    /// Reads Shortcut action-graph hashes keyed strictly by `ZWORKFLOWID` (stable UUID).
    /// Returns empty when `Shortcuts.sqlite` is unavailable/EPERM (standard without FDA) and
    /// NEVER produces a hash when `ZDATA` action bytes are NULL or empty.
    private static func readShortcutActionHashesByIdentifier() -> [String: String] {
        let dbPath = (NSHomeDirectory() as NSString).appendingPathComponent("Library/Shortcuts/Shortcuts.sqlite")
        guard FileManager.default.isReadableFile(atPath: dbPath) else { return [:] }
        var db: OpaquePointer?
        guard sqlite3_open_v2(dbPath, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK, let handle = db else {
            if let handle = db { sqlite3_close(handle) }
            return [:]
        }
        defer { sqlite3_close(handle) }

        let sql = """
        SELECT s.ZWORKFLOWID, a.ZDATA
        FROM ZSHORTCUT s
        INNER JOIN ZSHORTCUTACTIONS a ON a.ZSHORTCUT = s.Z_PK
        WHERE s.ZWORKFLOWID IS NOT NULL AND a.ZDATA IS NOT NULL
        """
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(handle, sql, -1, &stmt, nil) == SQLITE_OK, let query = stmt else {
            return [:]
        }
        defer { sqlite3_finalize(query) }

        var hashes: [String: String] = [:]
        while sqlite3_step(query) == SQLITE_ROW {
            guard let idC = sqlite3_column_text(query, 0) else { continue }
            let wfId = String(cString: idC)
            guard !wfId.isEmpty else { continue }
            guard let blob = sqlite3_column_blob(query, 1) else { continue }
            let len = Int(sqlite3_column_bytes(query, 1))
            // Never hash empty/NULL action bytes into a fake valid SHA-256.
            guard len > 0 else { continue }
            var hasher = SHA256()
            hasher.update(data: Data(wfId.utf8))
            hasher.update(data: Data([0]))
            hasher.update(data: Data(bytes: blob, count: len))
            let digest = hasher.finalize().map { String(format: "%02x", $0) }.joined()
            hashes[wfId] = digest
        }
        return hashes
    }
}
