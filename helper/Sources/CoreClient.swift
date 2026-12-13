import Darwin
import Foundation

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

    func send(request: [String: Any], timeoutSeconds: Int = 15) throws -> [String: Any] {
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

        let envelope: [String: Any] = ["token": token, "request": request]
        var payload = try JSONSerialization.data(withJSONObject: envelope, options: [])
        payload.append(0x0A)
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
