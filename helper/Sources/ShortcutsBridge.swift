import CryptoKit
import Foundation
import SQLite3

/// Shortcuts bridge with content-hash pinning.
///
/// Computes a deterministic SHA-256 over each shortcut's persisted action graph from the local
/// Shortcuts SQLite store (opened strictly `SQLITE_OPEN_READONLY`) and verifies the live hash
/// before invoking fixed-argv `/usr/bin/shortcuts run <name>`.
enum ShortcutsBridge {
    private static let shortcutsBin = "/usr/bin/shortcuts"

    static func list() throws -> [String: Any] {
        let names = try listShortcutNames()
        let hashes = readShortcutHashes()
        let rows: [[String: Any]] = names.map { item in
            var row: [String: Any] = ["name": item.name]
            if let ident = item.identifier { row["identifier"] = ident }
            if let sha = hashes[item.name] { row["content_sha256"] = sha }
            return row
        }
        return ["shortcuts": rows]
    }

    static func run(args: [String: Any]) throws -> [String: Any] {
        guard let name = args["name"] as? String, !name.isEmpty else {
            throw HelperError.message("shortcut_run: missing `name`")
        }
        guard let expectedSha = args["content_sha256"] as? String, expectedSha.count == 64 else {
            throw HelperError.message("shortcut_run: missing 64-char `content_sha256`")
        }
        let hashes = readShortcutHashes()
        guard let liveSha = hashes[name] else {
            throw HelperError.message("hands_shortcut_revoked: shortcut content hash unavailable for \(name)")
        }
        if liveSha != expectedSha {
            throw HelperError.message("hands_shortcut_revoked: shortcut_hash_mismatch expected=\(expectedSha) live=\(liveSha)")
        }

        let input = args["input"] as? String
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: shortcutsBin)
        proc.arguments = ["run", name]
        proc.environment = ["PATH": "/usr/bin:/bin", "HOME": NSHomeDirectory()]

        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        proc.standardOutput = stdoutPipe
        proc.standardError = stderrPipe
        if let inputData = input?.data(using: .utf8) {
            let stdinPipe = Pipe()
            proc.standardInput = stdinPipe
            try proc.run()
            stdinPipe.fileHandleForWriting.write(inputData)
            try? stdinPipe.fileHandleForWriting.close()
        } else {
            try proc.run()
        }
        proc.waitUntilExit()
        let outStr = String(decoding: stdoutPipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        let errStr = String(decoding: stderrPipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        if proc.terminationStatus != 0 {
            throw HelperError.message("shortcut_run failed (exit \(proc.terminationStatus)): \(errStr.trimmingCharacters(in: .whitespacesAndNewlines))")
        }
        return [
            "name": name,
            "content_sha256": liveSha,
            "output": outStr,
        ]
    }

    private struct ListedShortcut {
        let name: String
        let identifier: String?
    }

    private static func listShortcutNames() throws -> [ListedShortcut] {
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: shortcutsBin)
        proc.arguments = ["list", "--show-identifiers"]
        proc.environment = ["PATH": "/usr/bin:/bin", "HOME": NSHomeDirectory()]
        let outPipe = Pipe()
        proc.standardOutput = outPipe
        proc.standardError = Pipe()
        try proc.run()
        proc.waitUntilExit()
        guard proc.terminationStatus == 0 else {
            throw HelperError.message("shortcut_list failed (exit \(proc.terminationStatus))")
        }
        let text = String(decoding: outPipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        return text.split(separator: "\n").compactMap { rawLine in
            let line = String(rawLine).trimmingCharacters(in: .whitespacesAndNewlines)
            if line.isEmpty { return nil }
            if let openParen = line.lastIndex(of: "("), line.hasSuffix(")") {
                let name = String(line[..<openParen]).trimmingCharacters(in: .whitespaces)
                let idStart = line.index(after: openParen)
                let idEnd = line.index(before: line.endIndex)
                let ident = String(line[idStart..<idEnd])
                return ListedShortcut(name: name, identifier: ident)
            }
            return ListedShortcut(name: line, identifier: nil)
        }
    }

    private static func readShortcutHashes() -> [String: String] {
        let dbPath = (NSHomeDirectory() as NSString).appendingPathComponent("Library/Shortcuts/Shortcuts.sqlite")
        guard FileManager.default.fileExists(atPath: dbPath) else { return [:] }
        var db: OpaquePointer?
        guard sqlite3_open_v2(dbPath, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK, let handle = db else {
            if let handle = db { sqlite3_close(handle) }
            return [:]
        }
        defer { sqlite3_close(handle) }

        let sql = """
        SELECT s.ZNAME, s.ZWORKFLOWID, a.ZDATA
        FROM ZSHORTCUT s
        LEFT JOIN ZSHORTCUTACTIONS a ON a.ZSHORTCUT = s.Z_PK
        WHERE s.ZNAME IS NOT NULL
        """
        var stmt: OpaquePointer?
        guard sqlite3_prepare_v2(handle, sql, -1, &stmt, nil) == SQLITE_OK, let query = stmt else {
            return [:]
        }
        defer { sqlite3_finalize(query) }

        var hashes: [String: String] = [:]
        while sqlite3_step(query) == SQLITE_ROW {
            guard let nameC = sqlite3_column_text(query, 0) else { continue }
            let name = String(cString: nameC)
            let wfId = sqlite3_column_text(query, 1).map { String(cString: $0) } ?? ""
            var hasher = SHA256()
            hasher.update(data: Data(name.utf8))
            hasher.update(data: Data([0]))
            hasher.update(data: Data(wfId.utf8))
            hasher.update(data: Data([0]))
            if let blob = sqlite3_column_blob(query, 2) {
                let len = Int(sqlite3_column_bytes(query, 2))
                if len > 0 {
                    hasher.update(data: Data(bytes: blob, count: len))
                }
            }
            let digest = hasher.finalize().map { String(format: "%02x", $0) }.joined()
            hashes[name] = digest
        }
        return hashes
    }
}
