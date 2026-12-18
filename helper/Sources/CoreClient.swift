import CryptoKit
import Darwin
import Foundation
import Security

enum HelperError: Error, LocalizedError {
    case message(String)

    var errorDescription: String? {
        switch self {
        case .message(let msg): return msg
        }
    }
}

struct CoreClient {
    let socketPath: String
    let token: String

    /// Maximum serialized request frame size (strictly below core's 512 KiB FRAME_BYTES).
    static let maxFrameBytes = 480 * 1024
    /// Minimum protocol version floor spoken for Kill-Switch and Layer 1 jobs.
    static let handsProtocolFloor: Int = 2
    /// Hands wire protocol version spoken by this helper (v3 = batched reads, readable snapshot v2, two-pass scoped facts
    /// v3; v4 = `hands_cancel`, the owner's Esc, the stop marker, and the last checks before a write). The core gives
    /// acting jobs to v4 and later only. v5 = the `sign_in_*` jobs: the address of a sign-in, the end of every picture
    /// before the owner types, and the proof that the form is gone. v6 = saved sign-ins: the `vault_*` jobs, the panels
    /// for a password and a code, and the fill of one field. v7 = every write asks one gate right before it happens
    /// (AX writes, calendar and reminder saves, a shortcut run, a removed sign-in), and the owner's stop closes that gate
    /// before it writes its marker. v8 = Pause in the menu bar and Esc close the same gate and end the helper at once.
    /// The core gives writes and the hotkey to v8 and later only.
    static let handsProtocolVersion: Int = 8

    private static let solLocal: Int32 = 0
    private static let localPeerToken: Int32 = 0x006

    func send(request: [String: Any], timeoutSeconds: Int = 15) throws -> [String: Any] {
        try Self.verifySocketPath(socketPath)

        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            throw HelperError.message("socket() failed errno=\(errno)")
        }
        defer { close(fd) }

        var tv = timeval(tv_sec: timeoutSeconds, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let maxLen = MemoryLayout.size(ofValue: addr.sun_path)
        let pathBytes = Array(socketPath.utf8)
        guard pathBytes.count < maxLen else {
            throw HelperError.message("socket path exceeds sun_path limit")
        }
        withUnsafeMutablePointer(to: &addr.sun_path) { ptr in
            ptr.withMemoryRebound(to: UInt8.self, capacity: maxLen) { buf in
                buf.initialize(repeating: 0, count: maxLen)
                for (i, b) in pathBytes.enumerated() {
                    buf[i] = b
                }
            }
        }

        let connectRes = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sptr in
                connect(fd, sptr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connectRes == 0 else {
            throw HelperError.message("connect() failed errno=\(errno)")
        }

        // Mutual peer auth BEFORE transmitting core.token or polling hands_next.
        try verifyCorePeer(fd: fd)

        let envelope: [String: Any] = ["token": token, "request": request]
        var payload = try JSONSerialization.data(withJSONObject: envelope, options: [])
        payload.append(0x0A)
        guard payload.count <= Self.maxFrameBytes else {
            throw HelperError.message("hands_payload_too_large: request exceeds \(Self.maxFrameBytes) bytes")
        }
        try writeAll(fd: fd, data: payload)

        let line = try readLine(fd: fd, maxBytes: 4 * 1024 * 1024)
        guard let obj = try JSONSerialization.jsonObject(with: line, options: []) as? [String: Any] else {
            throw HelperError.message("malformed JSON response from core")
        }
        if let err = obj["Err"] as? String {
            throw HelperError.message(err)
        }
        guard let ok = obj["Ok"] as? [String: Any] else {
            throw HelperError.message("unexpected core response envelope")
        }
        return ok
    }

    private static func verifySocketPath(_ path: String) throws {
        var st = stat()
        guard lstat(path, &st) == 0 else {
            throw HelperError.message("core.sock unavailable errno=\(errno)")
        }
        guard (st.st_mode & S_IFMT) == S_IFSOCK else {
            throw HelperError.message("hands_peer_untrusted: core.sock is not a Unix socket")
        }
        guard st.st_uid == getuid() else {
            throw HelperError.message("hands_peer_untrusted: core.sock owner uid mismatch")
        }
    }

    private func verifyCorePeer(fd: Int32) throws {
        var peerUid: uid_t = 0
        var peerGid: gid_t = 0
        guard getpeereid(fd, &peerUid, &peerGid) == 0, peerUid == getuid() else {
            throw HelperError.message("hands_peer_untrusted: core peer uid mismatch")
        }

        var auditToken = [UInt32](repeating: 0, count: 8)
        var len = socklen_t(auditToken.count * MemoryLayout<UInt32>.size)
        let optRc = auditToken.withUnsafeMutableBytes { raw in
            getsockopt(fd, Self.solLocal, Self.localPeerToken, raw.baseAddress, &len)
        }
        guard optRc == 0, Int(len) == auditToken.count * MemoryLayout<UInt32>.size else {
            throw HelperError.message("hands_peer_untrusted: LOCAL_PEERTOKEN failed errno=\(errno)")
        }

        let tokenData = auditToken.withUnsafeBytes { Data($0) }
        let attrs: NSDictionary = [kSecGuestAttributeAudit: tokenData]
        var peerCode: SecCode?
        let guestSt = SecCodeCopyGuestWithAttributes(nil, attrs, [], &peerCode)
        guard guestSt == errSecSuccess, let guest = peerCode else {
            throw HelperError.message("hands_peer_untrusted: SecCodeCopyGuestWithAttributes OSStatus=\(guestSt)")
        }

        guard let reqString = Self.expectedCoreRequirement() else {
            #if NUNCHIRO_HANDS_TEST_OVERRIDE
            return
            #else
            throw HelperError.message("hands_peer_untrusted: helper has no signing authority to verify core peer (fail-closed)")
            #endif
        }

        var req: SecRequirement?
        let reqSt = SecRequirementCreateWithString(reqString as CFString, [], &req)
        guard reqSt == errSecSuccess, let requirement = req else {
            throw HelperError.message("hands_peer_untrusted: SecRequirementCreateWithString OSStatus=\(reqSt)")
        }
        let validSt = SecCodeCheckValidity(guest, [], requirement)
        guard validSt == errSecSuccess else {
            throw HelperError.message("hands_peer_untrusted: core peer signature rejected OSStatus=\(validSt)")
        }
    }

    /// Derives the expected `nunchiro` core code-signing requirement from this helper's own
    /// signing authority (Developer ID Team ID or local signing leaf certificate SHA-1).
    /// Returns `nil` for unsigned/ad-hoc builds so production fails closed.
    private static func expectedCoreRequirement() -> String? {
        var selfCode: SecCode?
        guard SecCodeCopySelf([], &selfCode) == errSecSuccess, let code = selfCode else {
            return nil
        }
        var selfStatic: SecStaticCode?
        guard SecCodeCopyStaticCode(code, [], &selfStatic) == errSecSuccess, let staticCode = selfStatic else {
            return nil
        }
        var infoRef: CFDictionary?
        let flags = SecCSFlags(rawValue: kSecCSSigningInformation)
        guard SecCodeCopySigningInformation(staticCode, flags, &infoRef) == errSecSuccess,
              let info = infoRef as? [String: Any] else {
            return nil
        }
        let idClause = "(identifier \"nunchiro\" or identifier \"dev.nunchiro.app\" or identifier \"dev.nunchiro.app.rc\")"
        if let team = info[kSecCodeInfoTeamIdentifier as String] as? String,
           !team.isEmpty,
           team.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber) }) {
            return "\(idClause) and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = \"\(team)\""
        }
        if let certs = info[kSecCodeInfoCertificates as String] as? [SecCertificate],
           let leaf = certs.first {
            let der = SecCertificateCopyData(leaf) as Data
            let sha1 = Insecure.SHA1.hash(data: der).map { String(format: "%02x", $0) }.joined()
            return "\(idClause) and certificate leaf = H\"\(sha1)\""
        }
        return nil
    }

    private func writeAll(fd: Int32, data: Data) throws {
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var offset = 0
            while offset < data.count {
                let n = Darwin.send(fd, base.advanced(by: offset), data.count - offset, 0)
                if n <= 0 {
                    if errno == EINTR { continue }
                    throw HelperError.message("send() failed errno=\(errno)")
                }
                offset += n
            }
        }
    }

    private func readLine(fd: Int32, maxBytes: Int) throws -> Data {
        var out = Data()
        var chunk = [UInt8](repeating: 0, count: 4096)
        while out.count < maxBytes {
            let n = Darwin.recv(fd, &chunk, chunk.count, 0)
            if n < 0 {
                if errno == EINTR { continue }
                throw HelperError.message("recv() failed errno=\(errno)")
            }
            if n == 0 { break }
            out.append(contentsOf: chunk[0..<n])
            if let nl = out.firstIndex(of: 0x0A) {
                return out.subdata(in: 0..<nl)
            }
        }
        if out.isEmpty {
            throw HelperError.message("core closed connection without reply")
        }
        return out
    }
}
