import CryptoKit
import Foundation

/// Bytes that no log, reply or error may hold. The buffer is wiped when the last holder lets it go. What AppKit and
/// CoreFoundation copied on the way in or out is theirs and lives until they reuse it (ADR 0006).
final class SecretBytes: @unchecked Sendable {
    private let buffer: UnsafeMutableRawBufferPointer

    init(_ bytes: some Collection<UInt8>) {
        buffer = .allocate(byteCount: bytes.count, alignment: 1)
        buffer.copyBytes(from: bytes)
    }

    deinit {
        if let base = buffer.baseAddress { memset_s(base, buffer.count, 0, buffer.count) }
        buffer.deallocate()
    }

    var count: Int { buffer.count }

    func withBytes<T>(_ body: (UnsafeRawBufferPointer) throws -> T) rethrows -> T {
        try body(UnsafeRawBufferPointer(buffer))
    }

    /// The text for the one call that has to have it as a string.
    func cfString() -> CFString? {
        withBytes {
            CFStringCreateWithBytes(
                nil, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, CFStringBuiltInEncodings.UTF8.rawValue, false)
        }
    }

    static func == (lhs: SecretBytes, rhs: SecretBytes) -> Bool {
        lhs.withBytes { l in rhs.withBytes { r in l.count == r.count && memcmp(l.baseAddress, r.baseAddress, l.count) == 0 } }
    }
}

/// The key of one-time codes as a site gives it, and the codes it makes (RFC 6238).
struct OneTimeCode {
    enum Algorithm: String, Codable {
        case sha1 = "SHA1"
        case sha256 = "SHA256"
        case sha512 = "SHA512"
    }

    /// The part that is no secret.
    struct Shape: Codable, Equatable {
        var algorithm = Algorithm.sha1
        var digits = 6
        var period: UInt64 = 30

        /// Also asked of what was stored: a period of zero has no steps.
        var isUsable: Bool { (digits == 6 || digits == 8) && (15...300).contains(period) }
    }

    let key: SecretBytes
    let shape: Shape

    /// Less than this is left of a step: the site could get the code too late.
    static let freshSeconds: Double = 5
    /// A job waits this long for a new code. Beyond it the owner or the agent comes back later.
    static let longestWait: Double = 10

    init(key: SecretBytes, shape: Shape) {
        self.key = key
        self.shape = shape
    }

    /// Reads what a site shows: the key in base32, or the whole `otpauth://` address behind its picture code.
    init(parsing raw: String) throws {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.lowercased().hasPrefix("otpauth:") else {
            self.init(key: try Self.base32(text), shape: Shape())
            return
        }
        guard let link = URLComponents(string: text), link.host?.lowercased() == "totp" else {
            throw HelperError.message("This kind of one-time code is not supported. It must change with the time.")
        }
        var query: [String: String] = [:]
        for item in link.queryItems ?? [] { query[item.name.lowercased()] = item.value }
        var shape = Shape()
        if let name = query["algorithm"] {
            guard let known = Algorithm(rawValue: name.uppercased().replacingOccurrences(of: "-", with: "")) else {
                throw HelperError.message("This one-time code uses a method that is not supported.")
            }
            shape.algorithm = known
        }
        if let digits = query["digits"] {
            guard digits == "6" || digits == "8" else {
                throw HelperError.message("A one-time code must have 6 or 8 digits.")
            }
            shape.digits = digits == "8" ? 8 : 6
        }
        if let period = query["period"] {
            guard let seconds = UInt64(period) else {
                throw HelperError.message("This one-time code changes at a pace that is not supported.")
            }
            shape.period = seconds
        }
        guard shape.isUsable else {
            throw HelperError.message("This one-time code changes at a pace that is not supported.")
        }
        self.init(key: try Self.base32(query["secret"] ?? ""), shape: shape)
    }

    /// The key as its base32 letters alone, whichever way the owner typed it. Empty when there is none.
    static func letters(of raw: String) -> String {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let link = text.lowercased().hasPrefix("otpauth:") ? URLComponents(string: text) : nil
        let key = link.map { $0.queryItems?.first { $0.name.lowercased() == "secret" }?.value ?? "" } ?? text
        return key.uppercased().filter { !" -=".contains($0) }
    }

    private static func base32(_ text: String) throws -> SecretBytes {
        var out: [UInt8] = []
        // An array that grows leaves its old copy behind unwiped.
        out.reserveCapacity(text.utf8.count)
        defer { out.withUnsafeMutableBytes { if let base = $0.baseAddress { memset_s(base, $0.count, 0, $0.count) } } }
        let wrong = HelperError.message("This is not a key for one-time codes.")
        var held: UInt32 = 0
        var bits = 0
        var (letters, padding) = (0, 0)
        for byte in text.utf8 where !" -".utf8.contains(byte) {
            if byte == UInt8(ascii: "=") {
                padding += 1
                continue
            }
            guard padding == 0 else { throw wrong }
            letters += 1
            let value: UInt8
            switch byte {
            case UInt8(ascii: "A")...UInt8(ascii: "Z"): value = byte - UInt8(ascii: "A")
            case UInt8(ascii: "a")...UInt8(ascii: "z"): value = byte - UInt8(ascii: "a")
            case UInt8(ascii: "2")...UInt8(ascii: "7"): value = byte - UInt8(ascii: "2") + 26
            default: throw wrong
            }
            held = (held << 5 | UInt32(value)) & 0xFFFF
            bits += 5
            if bits >= 8 {
                bits -= 8
                out.append(UInt8(held >> UInt32(bits) & 0xFF))
            }
        }
        // What is left over must be empty and less than one letter, and padding must fill the last group of eight.
        guard bits < 5, held & (1 << UInt32(bits) - 1) == 0, padding == 0 || (letters + padding) % 8 == 0 && padding < 8
        else { throw wrong }
        // 80 bits is the shortest key that sites give out. A password typed here by mistake is mostly shorter.
        guard out.count >= 10 else { throw HelperError.message("This key for one-time codes is too short.") }
        return SecretBytes(out)
    }

    func code(step: UInt64) -> SecretBytes {
        let counter = withUnsafeBytes(of: step.bigEndian) { Data($0) }
        let mac: [UInt8] = key.withBytes { raw in
            let key = SymmetricKey(data: raw)
            switch shape.algorithm {
            case .sha1: return Array(HMAC<Insecure.SHA1>.authenticationCode(for: counter, using: key))
            case .sha256: return Array(HMAC<SHA256>.authenticationCode(for: counter, using: key))
            case .sha512: return Array(HMAC<SHA512>.authenticationCode(for: counter, using: key))
            }
        }
        let at = Int(mac[mac.count - 1] & 0xF)
        let number = mac[at..<at + 4].reduce(UInt32(0)) { $0 << 8 | UInt32($1) } & 0x7FFF_FFFF
        let cut = number % (shape.digits == 8 ? 100_000_000 : 1_000_000)
        return SecretBytes(String(format: "%0\(shape.digits)u", cut).utf8)
    }

    /// The step to use now and how long to wait for it. Each step makes one code, and a code is used once: after `last`
    /// the next one is the step that follows.
    func next(now: Double, last: UInt64?) -> (step: UInt64, wait: Double) {
        let period = Double(shape.period)
        var step = UInt64(max(now, 0) / period)
        if Double(step + 1) * period - now < Self.freshSeconds { step += 1 }
        // A clock that went back must not use an old code again.
        if let last, step <= last { step = last + 1 }
        return (step, max(0, Double(step) * period - now))
    }

    static func runSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("OneTimeCode self-test failed: \(what)") }
        }
        func text(_ code: SecretBytes) -> String { code.withBytes { String(decoding: $0, as: UTF8.self) } }
        func refuses(_ raw: String) -> Bool { (try? OneTimeCode(parsing: raw)) == nil }

        // RFC 6238, appendix B.
        let digits = Array("1234567890".utf8)
        func rfc(_ algorithm: Algorithm, _ length: Int) -> OneTimeCode {
            let key = (0..<length).map { digits[$0 % 10] }
            return OneTimeCode(key: SecretBytes(key), shape: Shape(algorithm: algorithm, digits: 8))
        }
        let (one, two, five) = (rfc(.sha1, 20), rfc(.sha256, 32), rfc(.sha512, 64))
        for (time, a, b, c) in [
            (59.0, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ] {
            let step = UInt64(time / 30)
            try check(text(one.code(step: step)) == a, "SHA-1 at \(time)")
            try check(text(two.code(step: step)) == b, "SHA-256 at \(time)")
            try check(text(five.code(step: step)) == c, "SHA-512 at \(time)")
        }
        let six = OneTimeCode(key: one.key, shape: Shape())
        try check(text(six.code(step: 1)) == "287082", "six digits are the last six")

        // "12345678901234567890" in base32, as sites show it.
        let shown = "GEZD GNBV-gy3t qojq GEZDGNBVGY3TQOJQ"
        try check(try OneTimeCode(parsing: shown).key == one.key, "spaces, dashes and small letters")
        let link = "otpauth://totp/Example:me?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Example"
        let plain = try OneTimeCode(parsing: link)
        try check(plain.key == one.key && plain.shape == Shape(), "an address without extras has the usual shape")
        let full = try OneTimeCode(parsing: link + "&algorithm=SHA512&digits=8&period=60")
        try check(full.shape == Shape(algorithm: .sha512, digits: 8, period: 60), "an address names its own shape")
        try check(text(full.code(step: 1)) == text(OneTimeCode(key: one.key, shape: full.shape).code(step: 1)), "and uses it")
        try check(refuses(link.replacingOccurrences(of: "totp", with: "hotp")), "a counter code is refused")
        for extra in ["&digits=7", "&period=0", "&period=x", "&algorithm=MD5"] {
            try check(refuses(link + extra), "\(extra) is refused")
        }
        for bad in ["", "hunter2!", "GEZDGNBV", "otpauth://totp/x"] { try check(refuses(bad), "`\(bad)` is no key") }
        // Padding only at the end and only as much as fits, and no bits left over that belong to no byte.
        let padded = "GEZDGNBVGY3TQOJQGEZA===="
        try check(!refuses(padded) && !refuses("GEZDGNBVGY3TQOJQGEZA"), "a key with its padding, and without it")
        for (bad, why) in [
            ("GEZDGNBVGY====3TQOJQGEZA", "padding in the middle"), ("=GEZDGNBVGY3TQOJQ", "padding at the start"),
            ("GEZDGNBVGY3TQOJQGEZA==", "too little padding"), ("GEZDGNBVGY3TQOJQ========", "a group of padding alone"),
            ("GEZDGNBVGY3TQOJQGEZB", "bits left over"), ("GEZDGNBVGY3TQOJQA", "one letter too many"),
        ] { try check(refuses(bad), why) }
        for (raw, key) in [(" gezd-GNBV ==", "GEZDGNBV"), (link, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"), ("otpauth://totp/x", "")] {
            try check(letters(of: raw) == key, "the letters of a key")
        }

        // A step that is about to end is not used, and no step is used twice.
        func at(_ now: Double, _ last: UInt64? = nil) -> (UInt64, Double) { six.next(now: now, last: last) }
        try check(at(60) == (2, 0) && at(84.9) == (2, 0), "a fresh step is used at once")
        try check(at(85) == (2, 0), "five seconds are enough")
        try check(at(86) == (3, 4), "with four seconds left it waits for the next one")
        try check(at(60, 2) == (3, 30), "a used step is not used again")
        try check(at(86, 2) == (3, 4) && at(89, 3) == (4, 31), "also when the wait already took the next one")
        try check(at(60, 9) == (10, 240), "a clock that went back makes no old code")
        try check(at(5) == (0, 0) && at(5, 0) == (1, 25) && at(-90) == (0, 90), "the first step is a step like any other")
    }
}
