import AppKit
import ApplicationServices
import CoreGraphics
import CryptoKit
import Foundation
import Security

extension AXEngine {
    // MARK: - Witness Hashing, Luhn Redaction, Screen State & Menu Policy

    /// Deterministic SHA-256 witness digest binding element metadata to its app, live window title,
    /// scoped container state hash, and optional resolved `Select` child witness.
    static func computeElementWitnessHash(
        bundleId: String,
        teamId: String,
        windowTitle: String,
        role: String,
        subrole: String = "",
        title: String,
        label: String,
        linkedLabel: String = "",
        description: String,
        identifier: String,
        frameHash: String,
        isDefaultButton: Bool,
        windowStateHash: String = "",
        optionSpec: String = ""
    ) -> String {
        let spec = [
            "ax-witness-v3",
            HandsPolicy.asciiLower(bundleId),
            teamId,
            windowTitle,
            role,
            subrole,
            title,
            label,
            linkedLabel,
            description,
            identifier,
            frameHash,
            isDefaultButton ? "1" : "0",
            windowStateHash,
            optionSpec,
        ].joined(separator: "\0")
        let digest = SHA256.hash(data: Data(spec.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    static func isDefaultButtonMatch(
        role: String,
        isWindowDefault: Bool,
        isSheetDefault: Bool
    ) -> Bool {
        role == "AXDefaultButton" || isWindowDefault || isSheetDefault
    }

    static func sha256Hex(_ text: String) -> String {
        let digest = SHA256.hash(data: Data(text.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    /// Process-local 32-byte random salt generated once per helper launch so value/row digests
    /// stay deterministic within a process lifetime (precheck == execute) while preventing offline
    /// brute-force guessing of short CVVs/PINs from captured IPC/witness digests.
    private static let processDigestSalt: Data = {
        var bytes = [UInt8](repeating: 0, count: 32)
        if SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes) == errSecSuccess {
            return Data(bytes)
        }
        var rng = SystemRandomNumberGenerator()
        for i in 0..<bytes.count {
            bytes[i] = UInt8.random(in: 0...255, using: &rng)
        }
        return Data(bytes)
    }()

    static func saltedSha256Hex(_ text: String, domain: String = "v3") -> String {
        var hasher = SHA256()
        hasher.update(data: processDigestSalt)
        hasher.update(data: Data(domain.utf8))
        hasher.update(data: Data([0]))
        hasher.update(data: Data(text.utf8))
        let digest = hasher.finalize()
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    static func isInvisibleOrFormatScalar(_ v: UInt32) -> Bool {
        v == 0x00AD
            || v == 0x034F
            || v == 0x061C
            || (0x115F...0x1160).contains(v)
            || (0x17B4...0x17B5).contains(v)
            || (0x180B...0x180F).contains(v)
            || (0x200B...0x200F).contains(v)
            || (0x2028...0x202E).contains(v)
            || (0x2060...0x206F).contains(v)
            || v == 0x3164
            || (0xFE00...0xFE0F).contains(v)
            || v == 0xFEFF
            || v == 0xFFA0
            || (0xE0000...0xE007F).contains(v)
            || (0xE0100...0xE01EF).contains(v)
            || (0x0300...0x036F).contains(v)
            || (0x1AB0...0x1AFF).contains(v)
            || (0x1DC0...0x1DFF).contains(v)
            || (0x20D0...0x20FF).contains(v)
            || (0xFE20...0xFE2F).contains(v)
    }

    static func cleanDisplayText(_ raw: String, maxLen: Int = 200) -> String {
        guard maxLen > 0 else { return "" }
        var cleaned = ""
        cleaned.reserveCapacity(min(raw.utf8.count, maxLen))
        var scalarCount = 0
        var lastWasSpace = true
        for scalar in raw.unicodeScalars {
            if isInvisibleOrFormatScalar(scalar.value) {
                continue
            }
            if CharacterSet.controlCharacters.contains(scalar) || CharacterSet.whitespacesAndNewlines.contains(scalar) {
                if !lastWasSpace {
                    cleaned.append(" ")
                    scalarCount += 1
                    lastWasSpace = true
                }
            } else {
                cleaned.unicodeScalars.append(scalar)
                scalarCount += 1
                lastWasSpace = false
            }
            if scalarCount >= maxLen {
                break
            }
        }
        return cleaned.trimmingCharacters(in: .whitespaces)
    }

    /// Cleans invisible/control characters, redacts Luhn card numbers BEFORE truncating,
    /// and enforces `maxLen` so no cut card number or >480 KiB attribute can ever leave the helper.
    static func cleanAndRedactText(_ raw: String, maxLen: Int = 200) -> String {
        let normalized = cleanDisplayText(raw, maxLen: max(maxLen, 65536))
        if normalized.isEmpty { return "" }
        let redacted = redactLuhnCardNumbers(normalized)
        if redacted.count <= maxLen {
            return redacted
        }
        return String(redacted.prefix(maxLen)).trimmingCharacters(in: .whitespaces)
    }

    private enum LuhnSeparatorKind: Equatable {
        case space
        case dash
    }

    private static func asciiDigitValue(_ ch: Character) -> Int? {
        guard ch.unicodeScalars.count == 1, let v = ch.unicodeScalars.first?.value else { return nil }
        if (0x30...0x39).contains(v) { return Int(v - 0x30) }
        if (0xFF10...0xFF19).contains(v) { return Int(v - 0xFF10) }
        return nil
    }

    private static func luhnSeparatorKind(_ ch: Character) -> LuhnSeparatorKind? {
        guard ch.unicodeScalars.count == 1, let v = ch.unicodeScalars.first?.value else { return nil }
        if v == 0x20 || v == 0x00A0 || (0x2000...0x200A).contains(v)
            || v == 0x202F || v == 0x205F || v == 0x3000
        {
            return .space
        }
        if v == 0x2D || (0x2010...0x2015).contains(v) || v == 0x2212 || v == 0xFE63 || v == 0xFF0D {
            return .dash
        }
        return nil
    }

    private static func isLuhnSeparator(_ ch: Character) -> Bool {
        luhnSeparatorKind(ch) != nil
    }

    private static func passesLuhn(_ digits: ArraySlice<Int>) -> Bool {
        guard digits.count >= 13 && digits.count <= 19 else { return false }
        var sum = 0
        for (i, d) in digits.reversed().enumerated() {
            var n = d
            if i % 2 == 1 {
                n *= 2
                if n > 9 { n -= 9 }
            }
            sum += n
        }
        return sum % 10 == 0
    }

    private static func stripInvisibleForLuhn(_ raw: String) -> String {
        var out = ""
        out.reserveCapacity(raw.utf8.count)
        for scalar in raw.unicodeScalars where !isInvisibleOrFormatScalar(scalar.value) {
            out.unicodeScalars.append(scalar)
        }
        return out
    }

    /// Kept in Swift so raw payment card numbers NEVER leave the helper process.
    /// Normalizes invisible chars, NBSP/thin spaces, Unicode dashes, and fullwidth digits first.
    static func looksLikeLuhnCardNumber(_ raw: String) -> Bool {
        let cleaned = stripInvisibleForLuhn(raw).trimmingCharacters(in: .whitespacesAndNewlines)
        var digits: [Int] = []
        for ch in cleaned {
            if let d = asciiDigitValue(ch) {
                digits.append(d)
            } else if !isLuhnSeparator(ch) {
                return false
            }
        }
        return passesLuhn(digits[...])
    }

    /// Loose sliding 13-19 digit window check used ONLY for redaction so PANs adjacent to dates
    /// or expiries (`"2026-12-16 4242..."`, `"4111... 12/28"`) are always redacted.
    static func containsLuhnForRedaction(_ raw: String) -> Bool {
        let cleaned = stripInvisibleForLuhn(raw)
        let chars = Array(cleaned)
        var i = 0
        while i < chars.count {
            if asciiDigitValue(chars[i]) != nil {
                var digits: [Int] = []
                var j = i
                while j < chars.count {
                    if let d = asciiDigitValue(chars[j]) {
                        digits.append(d)
                        j += 1
                    } else if isLuhnSeparator(chars[j]), j + 1 < chars.count, asciiDigitValue(chars[j + 1]) != nil {
                        j += 1
                    } else {
                        break
                    }
                }
                if digits.count >= 13 {
                    for start in 0..<(digits.count - 12) {
                        let maxLen = min(19, digits.count - start)
                        for len in 13...maxLen {
                            if passesLuhn(digits[start..<(start + len)]) {
                                return true
                            }
                        }
                    }
                }
                i = j
            } else {
                i += 1
            }
        }
        return false
    }

    /// Group-boundary-aligned Luhn check for `Pay` classification: accepts standalone card numbers
    /// or embedded 13-19 digit sequences aligned to digit-group boundaries with consistent separator
    /// kind and non-zero leading digit (so two phone numbers like `010-1234-5678 010-9876-5432`
    /// never falsely classify a page as a payment form).
    static func containsLuhnForPaymentClassification(_ raw: String) -> Bool {
        let cleaned = stripInvisibleForLuhn(raw)
        if looksLikeLuhnCardNumber(cleaned) {
            let trimmed = cleaned.trimmingCharacters(in: .whitespacesAndNewlines)
            if let first = trimmed.first, let d = asciiDigitValue(first), d != 0 {
                return true
            }
        }
        let chars = Array(cleaned)
        var i = 0
        while i < chars.count {
            if asciiDigitValue(chars[i]) != nil {
                var groups: [[Int]] = []
                var seps: [LuhnSeparatorKind] = []
                var j = i
                while j < chars.count {
                    var grp: [Int] = []
                    while j < chars.count, let d = asciiDigitValue(chars[j]) {
                        grp.append(d)
                        j += 1
                    }
                    if !grp.isEmpty {
                        groups.append(grp)
                    }
                    if j + 1 < chars.count,
                       let sep = luhnSeparatorKind(chars[j]),
                       asciiDigitValue(chars[j + 1]) != nil
                    {
                        seps.append(sep)
                        j += 1
                    } else {
                        break
                    }
                }
                for start in 0..<groups.count {
                    guard let firstDigit = groups[start].first, firstDigit != 0 else { continue }
                    var acc: [Int] = []
                    var requiredSep: LuhnSeparatorKind?
                    for end in start..<groups.count {
                        if end > start {
                            let sep = seps[end - 1]
                            if let req = requiredSep, req != sep {
                                break
                            }
                            requiredSep = sep
                        }
                        acc.append(contentsOf: groups[end])
                        if acc.count > 19 {
                            break
                        }
                        if acc.count >= 13 && passesLuhn(acc[...]) {
                            return true
                        }
                    }
                }
                i = j
            } else {
                i += 1
            }
        }
        return false
    }

    static func containsLuhnCardNumber(_ raw: String) -> Bool {
        containsLuhnForPaymentClassification(raw)
    }

    /// Replaces standalone or embedded Luhn-valid 13-19 digit card numbers with `[card number]`
    /// using a union of sliding 13-19 digit windows so adjacent dates, ZIP codes, or expiries
    /// (`"2026-12-16 4242..."`, `"4111... 12/28"`) can never evade redaction.
    static func redactLuhnCardNumbers(_ raw: String) -> String {
        let cleaned = stripInvisibleForLuhn(raw)
        if looksLikeLuhnCardNumber(cleaned) {
            return "[card number]"
        }
        let chars = Array(cleaned)
        var out = ""
        out.reserveCapacity(chars.count)
        var i = 0
        while i < chars.count {
            if asciiDigitValue(chars[i]) != nil {
                var digitPositions: [(charIdx: Int, digit: Int)] = []
                var j = i
                while j < chars.count {
                    if let d = asciiDigitValue(chars[j]) {
                        digitPositions.append((charIdx: j, digit: d))
                        j += 1
                    } else if isLuhnSeparator(chars[j]), j + 1 < chars.count, asciiDigitValue(chars[j + 1]) != nil {
                        j += 1
                    } else {
                        break
                    }
                }
                let digits = digitPositions.map { $0.digit }
                if digits.count >= 13 {
                    // Collect union of all Luhn-valid 13-19 digit windows in this run.
                    var ranges: [(Int, Int)] = []
                    for start in 0..<(digits.count - 12) {
                        let maxLen = min(19, digits.count - start)
                        for len in 13...maxLen {
                            if passesLuhn(digits[start..<(start + len)]) {
                                let lo = digitPositions[start].charIdx
                                let hi = digitPositions[start + len - 1].charIdx
                                ranges.append((lo, hi))
                            }
                        }
                    }
                    if !ranges.isEmpty {
                        ranges.sort { $0.0 < $1.0 || ($0.0 == $1.0 && $0.1 < $1.1) }
                        var merged: [(Int, Int)] = []
                        for r in ranges {
                            if let last = merged.last, r.0 <= last.1 + 1 {
                                merged[merged.count - 1] = (last.0, max(last.1, r.1))
                            } else {
                                merged.append(r)
                            }
                        }
                        var cursor = i
                        for (lo, hi) in merged {
                            if cursor < lo {
                                out.append(String(chars[cursor..<lo]))
                            }
                            out.append("[card number]")
                            cursor = hi + 1
                        }
                        if cursor < j {
                            out.append(String(chars[cursor..<j]))
                        }
                    } else {
                        out.append(String(chars[i..<j]))
                    }
                } else {
                    out.append(String(chars[i..<j]))
                }
                i = j
            } else {
                out.append(chars[i])
                i += 1
            }
        }
        return out
    }

    /// Detects CVV / CVC / card-number / expiry fields so plaintext values never leave the helper.
    static func isPaymentSensitiveField(label: String, id: String, placeholder: String) -> Bool {
        let joined = HandsPolicy.asciiLower("\(label) \(id) \(placeholder)")
        let tokens = [
            "cvv", "cvc", "csc", "cc-csc", "cc_csc",
            "cc-number", "cc_number", "cardnumber", "card_number", "card-number", "card number",
            "cc-exp", "cc_exp", "exp-date", "exp_date", "mm/yy", "mm/yyyy",
            "security code", "security_code", "security-code", "securitycode",
            "카드번호", "카드 번호", "유효기간", "유효 기간", "보안코드", "보안 코드",
            "カード番号", "有効期限", "セキュリティコード", "卡号", "卡號", "安全码", "安全碼",
        ]
        for tok in tokens where joined.contains(tok) {
            return true
        }
        return false
    }

    /// Screen-lock and console-session facts from `CGSessionCopyCurrentDictionary()` (fail-closed on nil/off-console/unknown type).
    static func currentScreenState() -> (onConsole: Bool, screenLocked: Bool) {
        let dict = CGSessionCopyCurrentDictionary() as? [String: Any]
        return parseScreenState(from: dict)
    }

    static func parseScreenState(from dict: [String: Any]?) -> (onConsole: Bool, screenLocked: Bool) {
        guard let dict else {
            return (onConsole: false, screenLocked: true)
        }
        let rawOnConsole = dict[kCGSessionOnConsoleKey as String]
        let onConsole: Bool
        if let b = rawOnConsole as? Bool {
            onConsole = b
        } else if let n = rawOnConsole as? NSNumber {
            onConsole = n.boolValue
        } else {
            onConsole = false
        }
        if !onConsole {
            return (onConsole: false, screenLocked: true)
        }
        if let rawLoginDone = dict[kCGSessionLoginDoneKey as String] {
            let loginDone: Bool
            if let b = rawLoginDone as? Bool {
                loginDone = b
            } else if let n = rawLoginDone as? NSNumber {
                loginDone = n.boolValue
            } else {
                loginDone = false
            }
            if !loginDone {
                return (onConsole: true, screenLocked: true)
            }
        }
        let locked: Bool
        if let rawLocked = dict["CGSSessionScreenIsLocked"] {
            if let b = rawLocked as? Bool {
                locked = b
            } else if let n = rawLocked as? NSNumber {
                locked = n.boolValue
            } else {
                // Present key with unexpected type fails closed to locked.
                locked = true
            }
        } else {
            locked = false
        }
        return (onConsole: true, screenLocked: locked)
    }

    /// The origin of a web address, the same as the core reads (`nunchiro_vocab::WebPlace`): both judge whether two pages
    /// are one. Nil for anything that is not a plain `http` or `https` address. `Fixtures/origins.tsv` holds both to it.
    static func originKey(from address: String) -> String? {
        // By scalars: a letter mark after a slash would make one `Character` of the two.
        guard let mark = address.range(of: "://", options: .literal) else { return nil }
        let scheme = address[..<mark.lowerBound].lowercased()
        guard scheme == "https" || scheme == "http" else { return nil }
        let authority = address[mark.upperBound...].unicodeScalars.prefix { !"/?#\\".unicodeScalars.contains($0) }
        // `https://bank.com@evil.com` is evil.com.
        var host = authority.split(separator: "@", omittingEmptySubsequences: false).last ?? authority[...]
        var after = ""
        if let colon = host.lastIndex(of: ":"), host.last != "]" {
            let port = String(host[host.index(after: colon)...])
            host = host[..<colon]
            guard port.isEmpty || UInt16(port) != nil else { return nil }
            if !port.isEmpty && port != (scheme == "https" ? "443" : "80") { after = ":\(port)" }
        }
        return asciiHost(String(host)).map { "\(scheme)://\($0)\(after)" }
    }

    /// Nil for a host that no browser would open, or that could be read in two ways.
    private static func asciiHost(_ raw: String) -> String? {
        if raw.hasPrefix("["), raw.hasSuffix("]") {
            var ip = in6_addr()
            var text = [CChar](repeating: 0, count: Int(INET6_ADDRSTRLEN))
            guard !raw.contains("%"), inet_pton(AF_INET6, String(raw.dropFirst().dropLast()), &ip) == 1,
                  inet_ntop(AF_INET6, &ip, &text, socklen_t(text.count)) != nil
            else { return nil }
            let shown = String(decoding: text.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
            // The core writes only a mapped address with dots.
            return shown.contains(".") && !shown.hasPrefix("::ffff:") ? nil : "[\(shown)]"
        }
        var host = (raw.hasSuffix(".") ? String(raw.dropLast()) : raw).lowercased()
        if !host.utf8.allSatisfy({ $0 < 0x80 }) {
            guard let made = URLComponents(string: "https://\(host)/")?.encodedHost else { return nil }
            host = made
        }
        let labels = host.utf8.split(separator: UInt8(ascii: "."), omittingEmptySubsequences: false)
        let fine = labels.allSatisfy { label in
            (1...63).contains(label.count) && label.allSatisfy { (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 95 }
        }
        return fine && host.utf8.count <= 253 ? host : nil
    }

    /// The origin of the frame nearest to a field and of the page around all of them. `around` holds every page between
    /// them, from the inside out. A page without an address leaves the nearest one unknown, and a frame of another origin
    /// anywhere in between is the one to name: whoever made it can have put the next one into it.
    static func frameOrigins(_ around: [String?]) -> (near: String?, out: String?)? {
        guard let out = around.last else { return nil }
        guard !around.contains(nil) else { return (nil, out) }
        return (around.first { $0 != out } ?? out, out)
    }

    // MARK: - Menu Policy

    private static let localizedServicesTitles: Set<String> = [
        "services", "서비스", "サービス", "服务", "服務", "servicios", "serviços", "servicos",
        "dienste", "servizi", "voorzieningen", "службы", "usługi", "uslugi", "servisler",
        "tjänster", "tjanster", "tjenester", "palvelut", "služby", "sluzby", "szolgáltatások",
        "الخدمات", "שירותים", "บริการ", "dịch vụ", "сервіси", "послуги", "serveis", "υπηρεσίες",
        "servicii", "usluge", "layanan", "perkhidmatan", "सेवाएँ", "सेवाएं",
    ]

    static func isLocalizedServicesTitle(_ raw: String) -> Bool {
        let normalized = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !normalized.isEmpty else { return false }
        if localizedServicesTitles.contains(normalized) { return true }
        let folded = normalized.folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
        return localizedServicesTitles.contains(folded)
    }

    static func validateMenuPath(_ path: [String]) throws {
        guard !path.isEmpty else {
            throw HelperError.message("hands_unsupported_op: menu requires non-empty `path`")
        }
        for (depth, raw) in path.enumerated() {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            let lowered = HandsPolicy.asciiLower(trimmed)
            if depth == 0 && (lowered.isEmpty || lowered == "apple" || trimmed == "\u{f8ff}") {
                throw HelperError.message("hands_app_denied: Apple system menu is forbidden")
            }
            if isLocalizedServicesTitle(trimmed) {
                throw HelperError.message("hands_app_denied: Services submenu is forbidden")
            }
        }
    }

    static func isForbiddenMenuChild(
        depth: Int,
        index: Int,
        title: String,
        subrole: String?,
        identifier: String?,
        inAppMenu: Bool = false,
        hasSubmenu: Bool = false,
        cmdChar: String? = nil,
        submenuTitle: String? = nil,
        submenuIdentifier: String? = nil
    ) -> Bool {
        if depth == 0 && index == 0 { return true }
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let lowered = HandsPolicy.asciiLower(trimmed)
        if depth == 0 && (lowered.isEmpty || lowered == "apple" || trimmed == "\u{f8ff}") {
            return true
        }
        if isLocalizedServicesTitle(trimmed) { return true }
        if let st = submenuTitle, isLocalizedServicesTitle(st) { return true }
        for token in [subrole, identifier, submenuIdentifier].compactMap({ $0 }) {
            let low = HandsPolicy.asciiLower(token)
            if low.contains("services") || low.contains("_nsservices") { return true }
        }
        if depth == 1 && inAppMenu && hasSubmenu {
            let cmd = (cmdChar ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if cmd.isEmpty { return true }
        }
        return false
    }

    // MARK: - Two-Pass Scoped Context Inspection (Facts v3)

    private func nodeHasEditableDescendant(_ node: any AXNode, expectedPid: pid_t, remainingDepth: Int) -> Bool {
        guard remainingDepth > 0 else { return false }
        let (children, _) = node.childrenWithStatus()
        for child in children.prefix(64) where child.belongsToPid(expectedPid) {
            let attrs = child.readBatchedAttrs()
            let role = attrs.role.value ?? ""
            if Self.isSecureAttrs(attrs) || Self.valueFieldRoles.contains(role) {
                return true
            }
            if remainingDepth > 1 && nodeHasEditableDescendant(child, expectedPid: expectedPid, remainingDepth: remainingDepth - 1) {
                return true
            }
        }
        return false
    }

    private static let textInputRoles: Set<String> = [
        "AXTextField",
        "AXTextArea",
        "AXSearchField",
        "AXComboBox",
        "AXDateField",
    ]

    /// Known leaf roles whose read errors in Pass B may be tolerated up to `maxOutsideSiblingErrors`.
    /// Any read error on ANY other role (including containers, tables, rows, cells, lists, outlines,
    /// layout areas, toolbars, web areas, or `AXUnknown`) MUST immediately mark `restRead = "partial"`.
    private static let passBToleratedLeafRoles: Set<String> = [
        "AXStaticText",
        "AXImage",
        "AXSplitter",
        "AXGrowArea",
        "AXScrollBar",
        "AXValueIndicator",
        "AXRulerMarker",
        "AXRelevanceIndicator",
        "AXBusyIndicator",
        "AXHelpTag",
    ]

    /// Ancestor roles/subroles that identify a row, cell, or list item for row-shift protection
    /// (excludes arbitrary outer `AXGroup` wrappers so unrelated page changes don't void a Yes).
    /// Browsers expose `<li>` as a plain `AXGroup` directly under `AXList`, and `role="article"` as
    /// subrole `AXDocumentArticle`.
    private static func isRowShiftAncestor(role: String, subrole: String, parentRole: String) -> Bool {
        if role == "AXRow" || role == "AXOutlineRow" || role == "AXCell" || role == "AXListItem" {
            return true
        }
        if role == "AXGroup" && parentRole == "AXList" {
            return true
        }
        return subrole == "AXTableRow" || subrole == "AXOutlineRow" || subrole == "AXListItem"
            || subrole == "AXDocumentArticle"
    }

    /// Returns `true` when `text` contains a digit, currency symbol, or wallet/payment signal and
    /// therefore matters for `container.texts` (so ordinary prose paragraphs on large chat/mail/shop
    /// pages do not trip the 120-text cap and falsely mark `containerRead = "partial"`).
    static func hasAmountOrWalletSignal(_ text: String) -> Bool {
        for scalar in text.unicodeScalars {
            let v = scalar.value
            if (0x30...0x39).contains(v) || (0xFF10...0xFF19).contains(v)
                || v == 0x24 || v == 0xFE69
                || v == 0x20AC
                || v == 0x00A3 || v == 0xFFE1
                || v == 0x00A5 || v == 0xFFE5
                || v == 0x20A9 || v == 0xFFE6
                || v == 0x20B9
                || v == 0x00A2 || v == 0xFFE0
                || v == 0xC6D0 || v == 0x5186 || v == 0x5143
            {
                return true
            }
        }
        // Wallet names are also written with a space ("애플 페이"), so compare without whitespace.
        var compact = String.UnicodeScalarView()
        for scalar in text.unicodeScalars
        where !scalar.properties.isWhitespace && !isInvisibleOrFormatScalar(scalar.value) {
            compact.append(scalar)
        }
        let lower = HandsPolicy.asciiLower(String(compact))
        for tok in [
            "pay", "paypal", "wallet", "kakaopay", "naverpay", "tosspay",
            "카카오", "네이버페이", "토스페이", "삼성페이", "애플페이",
            "アップルペイ", "微信支付", "支付宝", "zł",
        ] {
            if lower.contains(tok) {
                return true
            }
        }
        return false
    }

    /// Extracts BOTH a full raw salted digest (BEFORE redaction, WITHOUT 16-child / 4-part / 100-200
    /// char truncation) and a cleaned, redacted display preview for an enclosing row/cell/list-item
    /// or selected row. Sets `complete = false` if any read error, PID mismatch, or safety cap fires.
    /// Node and depth caps match the container walk: a row that the container reads in full must not
    /// turn the container partial.
    private func extractRowContext(
        _ root: any AXNode,
        attrs rootAttrs: BatchedNodeAttrs,
        expectedPid: pid_t,
        deadline: Date,
        maxRawBytes: Int = 256 * 1024,
        maxValueBytes: Int = 4 * 1024 * 1024
    ) -> (display: String, rawDigest: String, complete: Bool) {
        var complete = !rootAttrs.hasReadError
        var visited = 0
        var rawBytes = 0
        var rawParts: [String] = []
        var displayParts: [String] = []

        func appendRaw(_ piece: String) {
            guard !piece.isEmpty else { return }
            let byteCount = piece.utf8.count
            if rawBytes + byteCount > maxRawBytes {
                complete = false
                let remaining = max(0, maxRawBytes - rawBytes)
                if remaining > 0 {
                    rawParts.append(String(piece.utf8.prefix(remaining)) ?? "")
                    rawBytes = maxRawBytes
                }
                return
            }
            rawParts.append(piece)
            rawBytes += byteCount
        }

        func appendDisplay(_ raw: String) {
            guard displayParts.count < 4 else { return }
            let clean = Self.cleanAndRedactText(raw, maxLen: 100)
            if !clean.isEmpty && !displayParts.contains(clean) {
                displayParts.append(clean)
            }
        }

        func walkRow(_ node: any AXNode, attrs: BatchedNodeAttrs, depth: Int) {
            if Date() >= deadline || depth > maxTreeDepth || visited >= maxContainerNodes {
                complete = false
                return
            }
            guard node.belongsToPid(expectedPid) else {
                complete = false
                return
            }
            visited += 1
            if attrs.hasReadError {
                complete = false
                return
            }
            let role = attrs.role.value ?? ""
            let rawTitle = attrs.title.value ?? ""
            let desc = attrs.description.value ?? ""
            let ident = attrs.identifier.value ?? ""
            let (linkedOpt, linkedSt) = node.linkedLabelTextWithStatus(expectedPid: expectedPid)
            if linkedSt == .error { complete = false }
            let linked = linkedOpt ?? ""

            if Self.isSecureAttrs(attrs) {
                let filled = node.secureFieldIsFilled().map { $0 ? "filled" : "empty" } ?? "unknown"
                appendRaw("sec:\(role):\(ident):\(filled)")
                return
            }

            if !rawTitle.isEmpty { appendRaw("t:\(rawTitle)") }
            if !desc.isEmpty { appendRaw("d:\(desc)") }
            if !linked.isEmpty { appendRaw("l:\(linked)") }
            if !ident.isEmpty { appendRaw("i:\(ident)") }

            let ownDisplay = !rawTitle.isEmpty ? rawTitle : (!desc.isEmpty ? desc : linked)
            if !ownDisplay.isEmpty && (depth == 0 || Self.staticTextRoles.contains(role)) {
                appendDisplay(ownDisplay)
            }

            if Self.staticTextRoles.contains(role) || Self.valueFieldRoles.contains(role) {
                let (valRaw, valSt, valTrunc) = node.rawValueWithStatus(role: role, maxBytes: maxValueBytes)
                if valSt == .error || valTrunc {
                    complete = false
                }
                if let valRaw, !valRaw.isEmpty {
                    appendRaw("v:\(role):\(valRaw)")
                    if Self.staticTextRoles.contains(role) {
                        appendDisplay(valRaw)
                    } else if role == "AXTextField" || role == "AXTextArea" || role == "AXComboBox" {
                        let isPaySens = Self.isPaymentSensitiveField(
                            label: ownDisplay,
                            id: ident,
                            placeholder: attrs.placeholder.value ?? ""
                        )
                        if !isPaySens {
                            appendDisplay(valRaw)
                        }
                    }
                }
            }

            let (children, childStatus) = node.childrenWithStatus()
            if childStatus == .error {
                complete = false
                return
            }
            if !children.isEmpty && depth >= maxTreeDepth {
                complete = false
                return
            }
            for child in children {
                if Date() >= deadline || visited >= maxContainerNodes {
                    complete = false
                    break
                }
                let ca = child.readBatchedAttrs()
                walkRow(child, attrs: ca, depth: depth + 1)
            }
        }

        walkRow(root, attrs: rootAttrs, depth: 0)
        let display: String
        if !displayParts.isEmpty {
            display = Self.cleanAndRedactText(displayParts.joined(separator: " · "), maxLen: 200)
        } else {
            display = Self.cleanAndRedactText(rootAttrs.identifier.value ?? "", maxLen: 200)
        }
        let digestInput = rawParts.joined(separator: "\u{1f}") + (complete ? "\u{1f}ok" : "\u{1f}partial")
        let rawDigest = Self.saltedSha256Hex(digestInput, domain: "row-raw")
        return (display: display, rawDigest: rawDigest, complete: complete)
    }

    private func resolveContainerAndOrigins(
        target: any AXNode,
        window: any AXNode,
        expectedPid: pid_t,
        deadline: Date,
        maxValueBytes: Int = 4 * 1024 * 1024
    ) -> (
        container: any AXNode,
        containerPath: [[String: String]],
        targetAncestors: [[String: String]],
        originOuter: String,
        originInner: String,
        pageUrl: String,
        inWebContent: Bool,
        ancestryIncomplete: Bool
    ) {
        // Walk upward from target to window collecting ancestry (max 48 raw hops).
        var chainFromTarget: [(node: any AXNode, attrs: BatchedNodeAttrs)] = []
        var cur: (any AXNode)? = target
        var reachedWindow = false
        var sawAncestryReadError = false
        for _ in 0..<maxTreeDepth {
            guard let n = cur, n.belongsToPid(expectedPid) else { break }
            let attrs = n.readBatchedAttrs()
            if attrs.hasReadError {
                sawAncestryReadError = true
            }
            chainFromTarget.append((n, attrs))
            if n.isEqualNode(window) {
                reachedWindow = true
                break
            }
            cur = n.parentNode()
        }
        if !reachedWindow {
            let winAttrs = window.readBatchedAttrs()
            if winAttrs.hasReadError {
                sawAncestryReadError = true
            }
            chainFromTarget.append((window, winAttrs))
        }

        // Collect inner (nearest) and outer (outermost) AXWebArea URLs & normalized origins.
        var pageUrlInner = ""
        var pageUrlOuter = ""
        var origins: [String?] = []
        for item in chainFromTarget {
            if item.attrs.role.value == "AXWebArea" {
                let urlStr = item.attrs.url.value ?? ""
                origins.append(Self.originKey(from: urlStr))
                if !urlStr.isEmpty {
                    if pageUrlInner.isEmpty { pageUrlInner = urlStr }
                    pageUrlOuter = urlStr
                }
            }
        }
        let pageUrl = !pageUrlInner.isEmpty ? pageUrlInner : pageUrlOuter
        let frames = Self.frameOrigins(origins)
        let (originInner, originOuter) = (frames?.near ?? "", frames?.out ?? "")
        let inWebContent = frames != nil

        // 1. Check if any ancestor is a modal sheet/dialog or a popover: NEVER let an inner AXToolbar, <form>,
        //    or group inside an AXSheet/AXDialog hide `in_sheet_or_dialog` or sibling amounts.
        var modalIdx: Int?
        var innermostWebIdx: Int?
        for (idx, item) in chainFromTarget.enumerated() {
            let role = item.attrs.role.value ?? ""
            let subrole = item.attrs.subrole.value ?? ""
            if role == "AXWebArea" && innermostWebIdx == nil {
                innermostWebIdx = idx
            }
            if idx == 0 && !item.node.isEqualNode(window) { continue }
            if modalIdx == nil {
                if role == "AXSheet"
                    || role == "AXPopover"
                    || (role == "AXWindow" && (subrole == "AXDialog" || subrole == "AXSystemDialog"))
                    || subrole == "AXApplicationDialog"
                    || subrole == "AXApplicationAlertDialog"
                {
                    modalIdx = idx
                }
            }
        }

        var chosenIdx = chainFromTarget.count - 1
        if let mIdx = modalIdx {
            chosenIdx = mIdx
        } else {
            for (idx, item) in chainFromTarget.enumerated() {
                if idx == 0 && !item.node.isEqualNode(window) { continue }
                let role = item.attrs.role.value ?? ""
                let subrole = item.attrs.subrole.value ?? ""
                if subrole == "AXLandmarkForm"
                    && nodeHasEditableDescendant(item.node, expectedPid: expectedPid, remainingDepth: 6)
                {
                    chosenIdx = idx
                    break
                }
                if role == "AXGroup",
                   let t = item.attrs.title.value, !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                   nodeHasEditableDescendant(item.node, expectedPid: expectedPid, remainingDepth: 4)
                {
                    chosenIdx = idx
                    break
                }
                if role == "AXToolbar" {
                    chosenIdx = idx
                    break
                }
            }
            if chosenIdx == chainFromTarget.count - 1, let webIdx = innermostWebIdx {
                chosenIdx = webIdx
            }
        }

        // Build path from window down to chosen container.
        var path: [[String: String]] = []
        for idx in stride(from: chainFromTarget.count - 1, through: chosenIdx, by: -1) {
            let a = chainFromTarget[idx].attrs
            path.append([
                "role": a.role.value ?? "",
                "identifier": Self.cleanAndRedactText(a.identifier.value ?? "", maxLen: 120),
            ])
        }

        // Walk the ENTIRE target-to-window chain (including ancestors ABOVE an inner AXToolbar/form
        // container) collecting row, cell, list-item, and article context ONLY (excluding arbitrary outer
        // AXGroup wrappers so unrelated page changes do not void a valid Yes).
        var targetAncestors: [[String: String]] = []
        var rowContextIncomplete = false
        if chainFromTarget.count > 1 {
            for idx in 1..<chainFromTarget.count {
                let item = chainFromTarget[idx]
                let role = item.attrs.role.value ?? ""
                let subrole = item.attrs.subrole.value ?? ""
                let parentRole = idx + 1 < chainFromTarget.count
                    ? (chainFromTarget[idx + 1].attrs.role.value ?? "")
                    : ""
                guard Self.isRowShiftAncestor(role: role, subrole: subrole, parentRole: parentRole) else {
                    continue
                }
                let ident = Self.cleanAndRedactText(item.attrs.identifier.value ?? "", maxLen: 120)
                let rowCtx = extractRowContext(
                    item.node,
                    attrs: item.attrs,
                    expectedPid: expectedPid,
                    deadline: deadline,
                    maxValueBytes: maxValueBytes
                )
                if !rowCtx.complete {
                    rowContextIncomplete = true
                }
                targetAncestors.append([
                    "role": role,
                    "identifier": ident,
                    "text": rowCtx.display,
                    "text_sha256": rowCtx.rawDigest,
                ])
            }
        }

        let ancestryIncomplete = !reachedWindow || sawAncestryReadError || rowContextIncomplete
        return (
            container: chainFromTarget[chosenIdx].node,
            containerPath: path,
            targetAncestors: targetAncestors,
            originOuter: originOuter,
            originInner: originInner,
            pageUrl: pageUrl,
            inWebContent: inWebContent,
            ancestryIncomplete: ancestryIncomplete
        )
    }

    /// Two-pass scoped context scan producing pure v3 facts (no word-list decisions in Swift).
    /// - Pass A walks the target's semantic container (1,500 nodes, depth 48, 400 ms); ANY unread
    ///   node or silent cap inside the container marks `containerRead = "partial"`.
    /// - Pass B walks the rest of the window (and the whole window when Pass A was partial!)
    ///   for payment fields (including nested `AXWebArea`s) plus whole-window inputs & selected rows
    ///   (4,000 nodes, depth 48, 400 ms). Read errors are tolerated (up to 16) ONLY on known leaf
    ///   roles; any non-leaf/container/table/row/cell/list/outline/layout/toolbar/unknown role
    ///   error immediately marks `restRead = "partial"`.
    func inspectScopedContextNode(
        target: any AXNode,
        window: any AXNode,
        windowTitle: String,
        expectedPid: pid_t,
        maxFullValueBytesOverride: Int? = nil
    ) -> ScopedContextSummary {
        let maxFullValueBytes = maxFullValueBytesOverride ?? (4 * 1024 * 1024)
        // Ancestor row context and Pass A share one time budget.
        let containerDeadline = Date().addingTimeInterval(maxContainerSeconds)
        let resolved = resolveContainerAndOrigins(
            target: target,
            window: window,
            expectedPid: expectedPid,
            deadline: containerDeadline,
            maxValueBytes: maxFullValueBytes
        )
        let containerNode = resolved.container
        let containerAttrs = containerNode.readBatchedAttrs()
        let containerRole = containerAttrs.role.value ?? ""
        let containerSubrole = containerAttrs.subrole.value ?? ""
        let containerTitle = Self.cleanAndRedactText(
            containerAttrs.title.value ?? containerAttrs.description.value ?? "",
            maxLen: 200
        )
        let (windowEdited, editedStatus) = window.isEditedWithStatus()

        // Resolve default button label inside container (if any).
        var containerDefaultButton = ""
        if let defBtn = containerNode.defaultButton(), defBtn.belongsToPid(expectedPid) {
            let da = defBtn.readBatchedAttrs()
            let lbl = da.title.value ?? da.description.value ?? da.identifier.value ?? ""
            containerDefaultButton = Self.cleanAndRedactText(lbl, maxLen: 200)
        }

        // --- Pass A: Container ---
        var containerRead = (containerAttrs.hasReadError || resolved.ancestryIncomplete || editedStatus == .error)
            ? "partial"
            : "complete"
        var containerVisited = 0
        var containerButtons: [String] = []
        var containerFieldHints: [FieldHintFact] = []
        var containerTexts: [String] = []
        var containerEditableValues: [[String: String]] = []
        var allContainerValueDigests: [String] = []
        var containerValuesCount = 0
        var fields: [[String: String]] = []
        var textWindowInputs: [[String: String]] = []
        var otherWindowInputs: [[String: String]] = []
        var allWindowInputDigests: [String] = []
        var selectedRows: [String] = []
        var selectedRowDigests: [String] = []
        var selectedRowsCount = 0
        var passAVisitedNodes: Set<AXNodeRef> = []

        func recordContainerValue(role: String, id: String, label: String, fullHash: String) {
            containerValuesCount += 1
            allContainerValueDigests.append("\(role):\(id):\(label):\(fullHash)")
        }

        func recordWindowInput(_ entry: [String: String], role: String, fullHash: String) {
            let id = entry["id"] ?? ""
            let lbl = entry["label"] ?? ""
            allWindowInputDigests.append("\(role):\(id):\(lbl):\(fullHash)")
            if Self.textInputRoles.contains(role) || Self.secureRoleTokens.contains(HandsPolicy.asciiLower(role)) {
                textWindowInputs.append(entry)
            } else {
                otherWindowInputs.append(entry)
            }
        }

        func recordSelectedRow(
            _ node: any AXNode,
            attrs: BatchedNodeAttrs,
            inPassA: Bool,
            inSelectedRow: Bool,
            deadline: Date
        ) {
            let rowCtx = extractRowContext(
                node,
                attrs: attrs,
                expectedPid: expectedPid,
                deadline: deadline,
                maxValueBytes: maxFullValueBytes
            )
            if !rowCtx.complete {
                if inPassA {
                    containerRead = "partial"
                } else {
                    restRead = "partial"
                }
            }
            selectedRowDigests.append(rowCtx.rawDigest)
            // A selected cell of a counted row stays in the digest, but is not one more selected item.
            if inSelectedRow && attrs.role.value == "AXCell" { return }
            selectedRowsCount += 1
            if !rowCtx.display.isEmpty && selectedRows.count < 40 {
                selectedRows.append(rowCtx.display)
            }
        }

        var restRead = "complete"

        func walkContainer(_ node: any AXNode, rawDepth: Int, inSelectedRow: Bool) {
            if Date() >= containerDeadline || rawDepth > maxTreeDepth || containerVisited >= maxContainerNodes {
                containerRead = "partial"
                return
            }
            guard node.belongsToPid(expectedPid) else {
                containerRead = "partial"
                return
            }
            containerVisited += 1
            let attrs = node.readBatchedAttrs()
            if attrs.hasReadError {
                // Strict inside-container rule: ANY unread node inside container makes it Partial.
                containerRead = "partial"
                return
            }
            // Only a node that was read counts as visited, so Pass B records one that failed here.
            passAVisitedNodes.insert(AXNodeRef(node: node))
            let role = attrs.role.value ?? ""
            let rawTitle = attrs.title.value ?? ""
            let desc = attrs.description.value ?? ""
            let help = attrs.help.value ?? ""
            let ident = attrs.identifier.value ?? ""
            let placeholder = Self.cleanAndRedactText(attrs.placeholder.value ?? "", maxLen: 200)
            let (linkedOpt, linkedSt) = node.linkedLabelTextWithStatus(expectedPid: expectedPid)
            if linkedSt == .error {
                containerRead = "partial"
            }
            let linked = linkedOpt ?? ""
            let cleanIdent = Self.cleanAndRedactText(ident, maxLen: 120)
            let keyLabel = Self.cleanAndRedactText(
                !rawTitle.isEmpty ? rawTitle
                    : (!desc.isEmpty ? desc
                        : (!linked.isEmpty ? linked : (!help.isEmpty ? help : ident))),
                maxLen: 200
            )

            if Self.isSecureAttrs(attrs) {
                let filled = node.secureFieldIsFilled()
                let filledText = filled.map { $0 ? "filled" : "empty" } ?? "unknown"
                let valHash = Self.saltedSha256Hex("secure:\(filledText)", domain: "field-val")
                containerFieldHints.append(FieldHintFact(
                    label: keyLabel,
                    id: cleanIdent,
                    placeholder: placeholder,
                    luhn: false,
                    secure: true
                ))
                let entry: [String: String] = [
                    "role": role,
                    "label": keyLabel,
                    "id": cleanIdent,
                    "value": filledText,
                    "value_sha256": valHash,
                ]
                containerEditableValues.append(entry)
                recordContainerValue(role: role, id: cleanIdent, label: keyLabel, fullHash: valHash)
                recordWindowInput(entry, role: role, fullHash: valHash)
                return
            }

            if role == "AXButton" || role == "AXDefaultButton" || role == "AXMenuButton" {
                if !keyLabel.isEmpty {
                    if containerButtons.count < 80 {
                        containerButtons.append(keyLabel)
                    } else {
                        containerRead = "partial"
                    }
                    if Self.hasAmountOrWalletSignal(keyLabel) {
                        if containerTexts.count < 120 {
                            containerTexts.append(keyLabel)
                        } else {
                            containerRead = "partial"
                        }
                    }
                }
            } else if Self.staticTextRoles.contains(role) {
                let (valRaw, valSt, valTrunc) = node.rawValueWithStatus(role: role, maxBytes: maxFullValueBytes)
                if valSt == .error || valTrunc { containerRead = "partial" }
                let rawText = (valRaw?.isEmpty == false) ? valRaw! : rawTitle
                if Self.hasAmountOrWalletSignal(rawText) {
                    let text = Self.cleanAndRedactText(rawText, maxLen: 200)
                    if !text.isEmpty {
                        if containerTexts.count < 120 {
                            containerTexts.append(text)
                        } else {
                            containerRead = "partial"
                        }
                    }
                }
            } else if Self.valueFieldRoles.contains(role) {
                let (valRaw, valSt, valTrunc) = node.rawValueWithStatus(role: role, maxBytes: maxFullValueBytes)
                if valSt == .error || valTrunc { containerRead = "partial" }
                let fullVal = valRaw ?? ""
                let valHash = Self.saltedSha256Hex(fullVal, domain: "field-val")
                let isLuhn = Self.containsLuhnForPaymentClassification(fullVal)
                let isPaySensitive = Self.isPaymentSensitiveField(label: keyLabel, id: cleanIdent, placeholder: placeholder)
                containerFieldHints.append(FieldHintFact(
                    label: keyLabel,
                    id: cleanIdent,
                    placeholder: placeholder,
                    luhn: isLuhn,
                    secure: false
                ))
                let safeVal: String
                if isLuhn {
                    safeVal = "[card number]"
                } else if isPaySensitive {
                    safeVal = fullVal.isEmpty ? "" : "[payment field]"
                } else {
                    safeVal = Self.cleanAndRedactText(fullVal, maxLen: 200)
                }
                let entry: [String: String] = [
                    "role": role,
                    "label": keyLabel,
                    "id": cleanIdent,
                    "value": safeVal,
                    "value_sha256": valHash,
                ]
                containerEditableValues.append(entry)
                recordContainerValue(role: role, id: cleanIdent, label: keyLabel, fullHash: valHash)
                recordWindowInput(entry, role: role, fullHash: valHash)
                if !isLuhn && !isPaySensitive && !safeVal.isEmpty && fields.count < 20 {
                    fields.append([
                        "label": keyLabel.isEmpty ? role : keyLabel,
                        "id": cleanIdent,
                        "value": safeVal,
                    ])
                }
            }

            if matchesSelectedRow(role: role, attrs: attrs) {
                recordSelectedRow(
                    node, attrs: attrs, inPassA: true, inSelectedRow: inSelectedRow, deadline: containerDeadline
                )
            }
            let childInSelectedRow = selectedRowScope(role: role, attrs: attrs, inherited: inSelectedRow)

            let (children, childStatus) = node.childrenWithStatus()
            if childStatus == .error {
                containerRead = "partial"
                return
            }
            for child in children {
                if Date() >= containerDeadline || containerVisited >= maxContainerNodes {
                    containerRead = "partial"
                    break
                }
                walkContainer(child, rawDepth: rawDepth + 1, inSelectedRow: childInSelectedRow)
            }
        }

        walkContainer(containerNode, rawDepth: 0, inSelectedRow: false)

        // --- Pass B: Rest of Window (payment fields + whole-window inputs & selected rows) ---
        // Also runs across `window` when Pass A was partial (even if containerNode == window or AXWebArea)
        // so Pass A's 1,500-node cap can never hide a card form at node #1,700.
        var restFieldHints: [FieldHintFact] = []
        let skipContainerInRest = (containerRead == "complete")
        let shouldRunPassB = !containerNode.isEqualNode(window) || containerRead != "complete"
        if shouldRunPassB {
            var restVisited = 0
            var outsideErrors = 0
            let restDeadline = Date().addingTimeInterval(maxRestSeconds)

            func walkRest(_ node: any AXNode, rawDepth: Int, inSelectedRow: Bool) {
                if skipContainerInRest && node.isEqualNode(containerNode) {
                    return
                }
                if Date() >= restDeadline || rawDepth > maxTreeDepth || restVisited >= maxRestNodes {
                    restRead = "partial"
                    return
                }
                guard node.belongsToPid(expectedPid) else {
                    restRead = "partial"
                    return
                }
                restVisited += 1
                let attrs = node.readBatchedAttrs()
                if attrs.hasReadError {
                    let role = attrs.role.value ?? ""
                    // Tolerate read errors (up to budget) ONLY on known leaf roles. Any error on a
                    // non-leaf/container/table/row/cell/list/outline/layout/toolbar/unknown role
                    // MUST immediately mark restRead = "partial".
                    if attrs.role.status == .ok && Self.passBToleratedLeafRoles.contains(role) {
                        outsideErrors += 1
                        if outsideErrors > maxOutsideSiblingErrors {
                            restRead = "partial"
                        }
                    } else {
                        restRead = "partial"
                    }
                    return
                }
                let alreadyRecordedInPassA = passAVisitedNodes.contains(AXNodeRef(node: node))
                let role = attrs.role.value ?? ""
                let rawTitle = attrs.title.value ?? ""
                let desc = attrs.description.value ?? ""
                let ident = attrs.identifier.value ?? ""
                let placeholder = Self.cleanAndRedactText(attrs.placeholder.value ?? "", maxLen: 200)
                let (linkedOpt, linkedSt) = node.linkedLabelTextWithStatus(expectedPid: expectedPid)
                if linkedSt == .error {
                    if Self.passBToleratedLeafRoles.contains(role) {
                        outsideErrors += 1
                        if outsideErrors > maxOutsideSiblingErrors { restRead = "partial" }
                    } else {
                        restRead = "partial"
                    }
                }
                let linked = linkedOpt ?? ""
                let cleanIdent = Self.cleanAndRedactText(ident, maxLen: 120)
                let keyLabel = Self.cleanAndRedactText(
                    !rawTitle.isEmpty ? rawTitle : (!desc.isEmpty ? desc : (!linked.isEmpty ? linked : ident)),
                    maxLen: 200
                )

                if Self.isSecureAttrs(attrs) {
                    let filled = node.secureFieldIsFilled()
                    let filledText = filled.map { $0 ? "filled" : "empty" } ?? "unknown"
                    let valHash = Self.saltedSha256Hex("secure:\(filledText)", domain: "field-val")
                    restFieldHints.append(FieldHintFact(
                        label: keyLabel,
                        id: cleanIdent,
                        placeholder: placeholder,
                        luhn: false,
                        secure: true
                    ))
                    if !alreadyRecordedInPassA {
                        let entry: [String: String] = [
                            "role": role,
                            "label": keyLabel,
                            "id": cleanIdent,
                            "value": filledText,
                            "value_sha256": valHash,
                        ]
                        recordWindowInput(entry, role: role, fullHash: valHash)
                    }
                    return
                }

                if Self.valueFieldRoles.contains(role) {
                    let (valRaw, valSt, valTrunc) = node.rawValueWithStatus(role: role, maxBytes: maxFullValueBytes)
                    if valSt == .error || valTrunc {
                        restRead = "partial"
                    }
                    let fullVal = valRaw ?? ""
                    let valHash = Self.saltedSha256Hex(fullVal, domain: "field-val")
                    let isLuhn = Self.containsLuhnForPaymentClassification(fullVal)
                    let isPaySensitive = Self.isPaymentSensitiveField(label: keyLabel, id: cleanIdent, placeholder: placeholder)
                    restFieldHints.append(FieldHintFact(
                        label: keyLabel,
                        id: cleanIdent,
                        placeholder: placeholder,
                        luhn: isLuhn,
                        secure: false
                    ))
                    if !alreadyRecordedInPassA {
                        let safeVal: String
                        if isLuhn {
                            safeVal = "[card number]"
                        } else if isPaySensitive {
                            safeVal = fullVal.isEmpty ? "" : "[payment field]"
                        } else {
                            safeVal = Self.cleanAndRedactText(fullVal, maxLen: 200)
                        }
                        let entry: [String: String] = [
                            "role": role,
                            "label": keyLabel,
                            "id": cleanIdent,
                            "value": safeVal,
                            "value_sha256": valHash,
                        ]
                        recordWindowInput(entry, role: role, fullHash: valHash)
                    }
                } else if matchesSelectedRow(role: role, attrs: attrs), !alreadyRecordedInPassA {
                    recordSelectedRow(
                        node, attrs: attrs, inPassA: false, inSelectedRow: inSelectedRow, deadline: restDeadline
                    )
                }
                let childInSelectedRow = selectedRowScope(role: role, attrs: attrs, inherited: inSelectedRow)

                let (children, childStatus) = node.childrenWithStatus()
                if childStatus == .error {
                    // Failing to enumerate children of a subtree root must mark rest partial immediately.
                    restRead = "partial"
                    return
                }
                for child in children {
                    if Date() >= restDeadline || restVisited >= maxRestNodes {
                        restRead = "partial"
                        break
                    }
                    walkRest(child, rawDepth: rawDepth + 1, inSelectedRow: childInSelectedRow)
                }
            }

            walkRest(window, rawDepth: 0, inSelectedRow: false)
        }

        // Prioritize text inputs ahead of checkboxes/popups when capping display windowInputs at 40,
        // while keeping `windowInputsDigest`, `containerValuesDigest`, and `selectedRowsDigest`
        // uncapped across ALL entries in the scope/window.
        let windowInputs = Array((textWindowInputs + otherWindowInputs).prefix(40))
        let containerValuesDigest = Self.saltedSha256Hex(allContainerValueDigests.joined(separator: "\0"), domain: "container-values")
        let containerValuesComplete = (containerRead == "complete")
        let windowInputsDigest = Self.saltedSha256Hex(allWindowInputDigests.joined(separator: "\0"), domain: "window-inputs")
        let windowInputsComplete = (containerRead == "complete" && restRead == "complete")
        let selectedRowsDigest = Self.saltedSha256Hex(selectedRowDigests.joined(separator: "\0"), domain: "selected-rows")

        // Deterministic scoped state hash (excludes unrelated outside static prose).
        var digestParts: [String] = [
            "ax-window-state-v3",
            containerRole,
            containerSubrole,
            containerTitle,
            containerRead,
            restRead,
            resolved.originOuter,
            resolved.originInner,
            containerValuesDigest,
            String(containerValuesCount),
            containerValuesComplete ? "1" : "0",
            windowInputsDigest,
            windowInputsComplete ? "1" : "0",
            selectedRowsDigest,
            String(selectedRowsCount),
        ]
        for seg in resolved.containerPath {
            digestParts.append("p:\(seg["role"] ?? ""):\(seg["identifier"] ?? "")")
        }
        for anc in resolved.targetAncestors {
            let ancHash = anc["text_sha256"] ?? anc["text"] ?? ""
            digestParts.append("a:\(anc["role"] ?? ""):\(anc["identifier"] ?? ""):\(ancHash)")
        }
        for b in containerButtons {
            digestParts.append("b:\(b)")
        }
        let stateHash = Self.sha256Hex(digestParts.joined(separator: "\0"))

        return ScopedContextSummary(
            containerRole: containerRole,
            containerSubrole: containerSubrole,
            containerTitle: containerTitle,
            containerPath: resolved.containerPath,
            targetAncestors: resolved.targetAncestors,
            containerRead: containerRead,
            containerButtons: containerButtons,
            containerDefaultButton: containerDefaultButton,
            containerFieldHints: containerFieldHints,
            containerTexts: containerTexts,
            containerEditableValues: containerEditableValues,
            containerValuesDigest: containerValuesDigest,
            containerValuesCount: containerValuesCount,
            containerValuesComplete: containerValuesComplete,
            restRead: restRead,
            restFieldHints: restFieldHints,
            windowInputs: windowInputs,
            windowInputsDigest: windowInputsDigest,
            windowInputsComplete: windowInputsComplete,
            selectedRows: selectedRows,
            selectedRowsCount: selectedRowsCount,
            selectedRowsDigest: selectedRowsDigest,
            originOuter: resolved.originOuter,
            originInner: resolved.originInner,
            pageUrl: resolved.pageUrl,
            inWebContent: resolved.inWebContent,
            windowEdited: windowEdited,
            fields: fields,
            windowStateHash: stateHash
        )
    }

    private func matchesSelectedRow(role: String, attrs: BatchedNodeAttrs) -> Bool {
        (role == "AXRow" || role == "AXOutlineRow" || role == "AXCell" || role == "AXListItem")
            && attrs.selected.value == true
    }

    /// Whether the children of this node are inside a selected row: a row answers for its own
    /// children, every other role passes on what it inherited.
    private func selectedRowScope(role: String, attrs: BatchedNodeAttrs, inherited: Bool) -> Bool {
        role == "AXRow" || role == "AXOutlineRow" ? matchesSelectedRow(role: role, attrs: attrs) : inherited
    }

    func inspectScopedContext(
        target: AXUIElement,
        window: AXUIElement,
        windowTitle: String,
        expectedPid: pid_t
    ) -> ScopedContextSummary {
        inspectScopedContextNode(
            target: RealAXNode(element: target, timeoutSeconds: axTimeoutSeconds),
            window: RealAXNode(element: window, timeoutSeconds: axTimeoutSeconds),
            windowTitle: windowTitle,
            expectedPid: expectedPid
        )
    }

    func computeWitnessFromBatched(
        node: any AXNode,
        attrs: BatchedNodeAttrs,
        linkedLabel: String = "",
        defaultButtons: [any AXNode] = [],
        cancelButtons: [any AXNode] = [],
        closeButtons: [any AXNode] = [],
        pageOrigin: String = "",
        expectedPid: pid_t? = nil,
        checkValueLuhn: Bool = false
    ) -> ElementWitness {
        let role = attrs.role.value ?? ""
        let subrole = attrs.subrole.value ?? ""
        let identifier = Self.cleanAndRedactText(attrs.identifier.value ?? "", maxLen: 120)
        let rawTitle = Self.cleanAndRedactText(attrs.title.value ?? "", maxLen: 200)
        let description = Self.cleanAndRedactText(attrs.description.value ?? "", maxLen: 200)
        let help = Self.cleanAndRedactText(attrs.help.value ?? "", maxLen: 200)
        let cleanLinked = Self.cleanAndRedactText(linkedLabel, maxLen: 200)
        let title = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : identifier)
        let label = !rawTitle.isEmpty ? rawTitle
            : (!description.isEmpty ? description
                : (!cleanLinked.isEmpty ? cleanLinked : (!help.isEmpty ? help : identifier)))
        let matchesDefault = defaultButtons.contains { node.isEqualNode($0) }
        let isDefault = Self.isDefaultButtonMatch(
            role: role,
            isWindowDefault: matchesDefault,
            isSheetDefault: false
        )
        let isCancel = cancelButtons.contains { node.isEqualNode($0) }
        let isClose = subrole == "AXCloseButton" || closeButtons.contains { node.isEqualNode($0) }

        var parentRole = ""
        var parentSubrole = ""
        if let parent = node.parentNode() {
            if expectedPid == nil || parent.belongsToPid(expectedPid!) {
                let pa = parent.readBatchedAttrs()
                parentRole = pa.role.value ?? ""
                parentSubrole = pa.subrole.value ?? ""
            }
        }

        let actionId = role == "AXMenuItem" ? identifier : ""
        let shortcutChar = role == "AXMenuItem" ? Self.cleanDisplayText(attrs.cmdChar.value ?? "", maxLen: 8) : ""
        let shortcutMods = role == "AXMenuItem" ? attrs.cmdModifiers.value : nil

        var linkSameOrigin: Bool?
        var linkHasQuery: Bool?
        var linkUrl: String?
        var linkIsFragmentOnly: Bool?
        var linkPageUrl: String?
        if role == "AXLink", let urlStr = attrs.url.value, !urlStr.isEmpty {
            let trimmedUrl = urlStr.trimmingCharacters(in: .whitespacesAndNewlines)
            linkUrl = Self.cleanAndRedactText(trimmedUrl, maxLen: 500)
            linkHasQuery = trimmedUrl.contains("?")
            let pageTrimmed = pageOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
            if !pageTrimmed.isEmpty {
                linkPageUrl = Self.cleanAndRedactText(pageTrimmed, maxLen: 500)
            }
            let urlBeforeHash = trimmedUrl.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? trimmedUrl
            let pageBeforeHash = pageTrimmed.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? pageTrimmed
            let isFrag = trimmedUrl.hasPrefix("#")
                || trimmedUrl.hasSuffix("#")
                || (trimmedUrl.contains("#") && !pageBeforeHash.isEmpty && HandsPolicy.asciiEqualIgnoreCase(urlBeforeHash, pageBeforeHash))
            linkIsFragmentOnly = isFrag
            if let lOrigin = Self.originKey(from: trimmedUrl),
               let pOrigin = Self.originKey(from: pageTrimmed)
            {
                linkSameOrigin = (lOrigin == pOrigin) && !isFrag
            } else {
                linkSameOrigin = false
            }
        }

        var valueLuhn = false
        if checkValueLuhn && !Self.isSecureAttrs(attrs) && Self.valueFieldRoles.contains(role) {
            if let val = node.rawValueWithStatus(role: role, maxBytes: 4 * 1024 * 1024).value {
                valueLuhn = Self.containsLuhnForPaymentClassification(val)
            }
        }

        return ElementWitness(
            role: role,
            subrole: subrole,
            title: title,
            label: label,
            linkedLabel: cleanLinked,
            description: description,
            identifier: identifier,
            frameHash: Self.frameHash(for: attrs.frame),
            isDefaultButton: isDefault,
            isCancelButton: isCancel,
            isCloseButton: isClose,
            parentRole: parentRole,
            parentSubrole: parentSubrole,
            actionId: actionId,
            shortcutChar: shortcutChar,
            shortcutMods: shortcutMods,
            linkSameOrigin: linkSameOrigin,
            linkHasQuery: linkHasQuery,
            linkUrl: linkUrl,
            linkIsFragmentOnly: linkIsFragmentOnly,
            linkPageUrl: linkPageUrl,
            targetValueLuhn: valueLuhn
        )
    }

    /// What a password field is known by from a snapshot to its fill. It stays in here: the reply has the field's label
    /// only. Made as the later read makes it, or a field without a title would never be the same again.
    func secureWitness(node: any AXNode, attrs: BatchedNodeAttrs, linkedLabel: String, expectedPid: pid_t) -> ElementWitness {
        computeWitnessFromBatched(node: node, attrs: attrs, linkedLabel: linkedLabel, expectedPid: expectedPid)
    }

    func computeWitness(
        for node: any AXNode,
        defaultButtons: [any AXNode] = [],
        cancelButtons: [any AXNode] = [],
        closeButtons: [any AXNode] = [],
        pageOrigin: String = "",
        expectedPid: pid_t? = nil,
        checkValueLuhn: Bool = false
    ) -> ElementWitness {
        let attrs = node.readBatchedAttrs()
        let linked = expectedPid.flatMap { node.linkedLabelText(expectedPid: $0) } ?? ""
        return computeWitnessFromBatched(
            node: node,
            attrs: attrs,
            linkedLabel: linked,
            defaultButtons: defaultButtons,
            cancelButtons: cancelButtons,
            closeButtons: closeButtons,
            pageOrigin: pageOrigin,
            expectedPid: expectedPid,
            checkValueLuhn: checkValueLuhn
        )
    }

    func computeWitness(
        for element: AXUIElement,
        defaultButtons: [AXUIElement] = [],
        cancelButtons: [AXUIElement] = [],
        closeButtons: [AXUIElement] = [],
        pageOrigin: String = "",
        expectedPid: pid_t? = nil,
        checkValueLuhn: Bool = false
    ) -> ElementWitness {
        computeWitness(
            for: RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds),
            defaultButtons: defaultButtons.map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) },
            cancelButtons: cancelButtons.map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) },
            closeButtons: closeButtons.map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) },
            pageOrigin: pageOrigin,
            expectedPid: expectedPid,
            checkValueLuhn: checkValueLuhn
        )
    }

    func scopedFactsDict(
        witness: ElementWitness,
        scopedCtx: ScopedContextSummary,
        proc: VerifiedTargetProcess
    ) -> [String: Any] {
        let screen = Self.currentScreenState()
        var out: [String: Any] = [
            "facts_version": 3,
            // Rolling-update fail-closed fallbacks for older v2 cores (ignored by v3 core when `container` exists).
            "pay_context": true,
            "truncated": true,
            "pid_start_stamp": "\(proc.startStamp.sec).\(proc.startStamp.usec)",
            "subrole": witness.subrole,
            "linked_label": witness.linkedLabel,
            "parent_role": witness.parentRole,
            "parent_subrole": witness.parentSubrole,
            "ax_action_id": witness.actionId,
            "is_cancel_button": witness.isCancelButton,
            "is_close_button": witness.isCloseButton,
            "window_edited": scopedCtx.windowEdited,
            "target_value_luhn": witness.targetValueLuhn,
            "in_web_content": scopedCtx.inWebContent,
            "screen_state": [
                "on_console": screen.onConsole,
                "screen_locked": screen.screenLocked,
            ],
            "container": [
                "role": scopedCtx.containerRole,
                "subrole": scopedCtx.containerSubrole,
                "title": scopedCtx.containerTitle,
                "path": scopedCtx.containerPath,
                "read": scopedCtx.containerRead,
                "buttons": scopedCtx.containerButtons,
                "default_button": scopedCtx.containerDefaultButton,
                "field_hints": scopedCtx.containerFieldHints.map { $0.toDict() },
                "texts": scopedCtx.containerTexts,
                "editable_values": scopedCtx.containerEditableValues,
                "values_sha256": scopedCtx.containerValuesDigest,
                "values_count": scopedCtx.containerValuesCount,
                "values_complete": scopedCtx.containerValuesComplete,
            ],
            "rest": [
                "read": scopedCtx.restRead,
                "field_hints": scopedCtx.restFieldHints.map { $0.toDict() },
            ],
            "origin": [
                "outer": scopedCtx.originOuter,
                "inner": scopedCtx.originInner,
            ],
            "target_ancestors": scopedCtx.targetAncestors,
            "window_inputs": scopedCtx.windowInputs,
            "window_inputs_sha256": scopedCtx.windowInputsDigest,
            "window_inputs_complete": scopedCtx.windowInputsComplete,
            "selected_rows": scopedCtx.selectedRows,
            "selected_rows_count": scopedCtx.selectedRowsCount,
            "selected_rows_sha256": scopedCtx.selectedRowsDigest,
        ]
        // Never fabricate `mods: 0` when `shortcutMods` could not be read.
        if !witness.shortcutChar.isEmpty, let mods = witness.shortcutMods {
            out["shortcut"] = [
                "char": witness.shortcutChar,
                "mods": mods,
            ]
        }
        if let url = witness.linkUrl {
            var linkDict: [String: Any] = [
                "same_origin": witness.linkSameOrigin ?? false,
                "has_query": witness.linkHasQuery ?? true,
                "url": url,
                "is_fragment_only": witness.linkIsFragmentOnly ?? false,
            ]
            if let pageUrl = witness.linkPageUrl, !pageUrl.isEmpty {
                linkDict["page_url"] = pageUrl
            }
            out["link"] = linkDict
        }
        return out
    }

    func inspectPayload(
        proc: VerifiedTargetProcess,
        stored: StoredSnapshot,
        item: IndexedElement,
        liveWitness: ElementWitness,
        liveWindowTitle: String,
        scopedCtx: ScopedContextSummary,
        optionWitness: ElementWitness? = nil
    ) -> [String: Any] {
        let optSpec = optionWitness?.optionSpecString() ?? ""
        let wh = liveWitness.witnessHash(
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: liveWindowTitle,
            windowStateHash: scopedCtx.windowStateHash,
            optionSpec: optSpec
        )
        var payload: [String: Any] = [
            "inspect": true,
            "bundle_id": proc.bundleId,
            "team_id": proc.teamId,
            "app_name": proc.localizedName,
            "window_title": Self.cleanAndRedactText(liveWindowTitle, maxLen: 200),
            "guide_pid": proc.pid,
            "dialog": scopedCtx.containerRole == "AXSheet" || ["AXDialog", "AXSystemDialog"].contains(scopedCtx.containerSubrole),
            "snapshot_id": stored.snapshotId,
            "index": Int(item.index),
            "role": liveWitness.role,
            "title": liveWitness.title,
            "label": liveWitness.label,
            "description": liveWitness.description,
            "identifier": liveWitness.identifier,
            "frame_hash": liveWitness.frameHash,
            "is_default_button": liveWitness.isDefaultButton,
            "fields": scopedCtx.fields,
            "window_state_hash": scopedCtx.windowStateHash,
            "witness_hash": wh,
        ]
        for (k, v) in scopedFactsDict(witness: liveWitness, scopedCtx: scopedCtx, proc: proc) {
            payload[k] = v
        }
        if let elFrame = axFrame(item.element),
           let winFrame = axFrame(stored.windowElement),
           let ring = WitnessCapture.computeElementRing(elementFrame: elFrame, windowFrame: winFrame)
        {
            payload["element_ring"] = ring.toDict()
        }
        if let opt = optionWitness {
            payload["option_role"] = opt.role
            payload["option_title"] = opt.title
            payload["option_label"] = opt.label
            payload["option_description"] = opt.description
            payload["option_identifier"] = opt.identifier
            payload["option_frame_hash"] = opt.frameHash
        }
        attachWitnessWindowHint(&payload, pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle)
        return payload
    }

    // MARK: - Offline Deterministic Self-Test (JSON AX Fixtures)

    static func resolveFixturesDirectory(explicitPath: String?) -> URL? {
        let fm = FileManager.default
        if let explicitPath, !explicitPath.isEmpty {
            let url = URL(fileURLWithPath: explicitPath, isDirectory: true)
            return fm.fileExists(atPath: url.path) ? url : nil
        }
        let cwd = URL(fileURLWithPath: fm.currentDirectoryPath, isDirectory: true)
        var candidate = cwd
        for _ in 0..<8 {
            let probe = candidate.appendingPathComponent("helper/Fixtures", isDirectory: true)
            if fm.fileExists(atPath: probe.path) {
                return probe
            }
            let parent = candidate.deletingLastPathComponent()
            if parent.path == candidate.path { break }
            candidate = parent
        }
        return nil
    }

    private static func loadFixture(named fileName: String, from dir: URL) throws -> JSONAXFixture {
        let url = dir.appendingPathComponent(fileName)
        let data = try Data(contentsOf: url)
        return try JSONDecoder().decode(JSONAXFixture.self, from: data)
    }

    static func runSelfTest(fixturesDir explicitDir: String?) throws {
        // 1. Pure menu policy, Luhn redaction, screen-state fail-closed mapping, and per-caller LRU.
        do {
            try validateMenuPath(["Apple", "System Settings..."])
            throw HelperError.message("AXEngine self-test failed: Apple menu must be refused")
        } catch HelperError.message(let msg) where msg.contains("Apple system menu") {}
        do {
            try validateMenuPath(["Notes", "서비스", "Open"])
            throw HelperError.message("AXEngine self-test failed: localized Services menu must be refused")
        } catch HelperError.message(let msg) where msg.contains("Services submenu") {}
        try validateMenuPath(["File", "New Window"])
        guard isForbiddenMenuChild(
            depth: 1, index: 2, title: "OtherLocaleServices",
            subrole: nil, identifier: nil, inAppMenu: true, hasSubmenu: true, cmdChar: nil
        ) else {
            throw HelperError.message("AXEngine self-test failed: structural App-menu Services guard did not fire")
        }
        guard looksLikeLuhnCardNumber("1234 5678 1234 5670") else {
            throw HelperError.message("AXEngine self-test failed: Luhn test vector must pass")
        }
        guard !looksLikeLuhnCardNumber("1234 5678 1234 5671") else {
            throw HelperError.message("AXEngine self-test failed: invalid Luhn vector must fail")
        }
        guard redactLuhnCardNumbers("Card 1234 5678 1234 5670 end") == "Card [card number] end" else {
            throw HelperError.message("AXEngine self-test failed: Luhn redaction did not mask card number")
        }

        // Screen-state parsing (fail-closed mapping).
        let nilScreen = parseScreenState(from: nil)
        guard !nilScreen.onConsole && nilScreen.screenLocked else {
            throw HelperError.message("AXEngine self-test failed: nil CGSession dict must fail closed to locked")
        }
        let offConsole = parseScreenState(from: [kCGSessionOnConsoleKey as String: false])
        guard !offConsole.onConsole && offConsole.screenLocked else {
            throw HelperError.message("AXEngine self-test failed: off-console session must fail closed to locked")
        }
        let unlockedScreen = parseScreenState(from: [kCGSessionOnConsoleKey as String: true])
        guard unlockedScreen.onConsole && !unlockedScreen.screenLocked else {
            throw HelperError.message("AXEngine self-test failed: on-console unlocked session must report unlocked")
        }
        let lockedScreen = parseScreenState(from: [
            kCGSessionOnConsoleKey as String: true,
            "CGSSessionScreenIsLocked": true,
        ])
        guard lockedScreen.onConsole && lockedScreen.screenLocked else {
            throw HelperError.message("AXEngine self-test failed: CGSSessionScreenIsLocked=true must report locked")
        }

        // Per-caller LRU isolation: 24 snapshots from bot B MUST NOT evict bot A's snapshots.
        var lru = SnapshotLRUCache<Int>(maxPerCaller: 4, maxTotal: 32)
        for i in 1...4 {
            lru.insert(id: "a-\(i)", callerKey: "bot-a", value: i)
        }
        for i in 1...24 {
            lru.insert(id: "b-\(i)", callerKey: "bot-b", value: i)
        }
        for i in 1...4 {
            guard lru.lookup(id: "a-\(i)", callerKey: "bot-a") == i else {
                throw HelperError.message("AXEngine self-test failed: bot-b evicted bot-a snapshot a-\(i)")
            }
        }
        guard lru.callerCount("bot-b") == 4,
              lru.wasEvicted(id: "b-1", callerKey: "bot-b"),
              !lru.wasEvicted(id: "b-24", callerKey: "bot-b")
        else {
            throw HelperError.message("AXEngine self-test failed: bot-b per-caller cap/evicted tracking broken")
        }

        // The snapshot behind an open card outlives 24 newer ones of the same caller and 64 of others, and is an
        // ordinary one again after the card closed.
        var pinned = SnapshotLRUCache<Int>(maxPerCaller: 4, maxTotal: 32)
        pinned.insert(id: "card-snap", callerKey: "bot-a", value: 0)
        let held = pinned.pin(id: "card-snap", callerKey: "bot-a", cardId: "card-1", now: 0)
        let foreign = pinned.pin(id: "card-snap", callerKey: "bot-b", cardId: "card-2", now: 0)
        for i in 1...24 { pinned.insert(id: "a-\(i)", callerKey: "bot-a", value: i) }
        for i in 1...64 { pinned.insert(id: "c-\(i)", callerKey: "bot-c-\(i)", value: i) }
        guard held, !foreign,
              pinned.lookup(id: "card-snap", callerKey: "bot-a") == 0,
              !pinned.wasEvicted(id: "card-snap", callerKey: "bot-a"),
              pinned.wasEvicted(id: "a-1", callerKey: "bot-a"),
              pinned.hasPins(now: 30 * 60)
        else {
            throw HelperError.message("AXEngine self-test failed: an open card's snapshot must not be evicted")
        }
        let freed = pinned.unpin(cardId: "card-1")
        guard freed == [0], pinned.wasEvicted(id: "card-snap", callerKey: "bot-a"), !pinned.hasPins(now: 0) else {
            throw HelperError.message("AXEngine self-test failed: a closed card must let its snapshot go")
        }
        pinned.insert(id: "lost", callerKey: "bot-a", value: 7)
        pinned.pin(id: "lost", callerKey: "bot-a", cardId: "card-3", now: 0)
        guard !pinned.hasPins(now: 32 * 60) else {
            throw HelperError.message("AXEngine self-test failed: the pin of a forgotten card must end by itself")
        }

        // 2. JSON AXNode fixture tests.
        guard let fixturesDir = resolveFixturesDirectory(explicitPath: explicitDir) else {
            throw HelperError.message("AXEngine self-test failed: helper/Fixtures directory not found")
        }
        let engine = AXEngine.shared

        // 2a. Finder fixture: labels_only vs full read_text, secure stub with ZERO canary value/length,
        //     cross-PID isolation, and deterministic witness hashing.
        let finderFixture = try loadFixture(named: "finder-window.json", from: fixturesDir)
        let finderRoot = JSONAXNode(data: finderFixture.root, inheritedPid: finderFixture.pid)
        let finderLabelsOnly = engine.walkSnapshotNodes(
            root: finderRoot, expectedPid: finderFixture.pid,
            bundleId: finderFixture.bundleId, teamId: finderFixture.teamId,
            windowTitle: finderFixture.windowTitle, includeTree: true, readText: false
        )
        guard finderLabelsOnly.readMode == "labels_only",
              finderLabelsOnly.textsJson.isEmpty,
              !finderLabelsOnly.elementsJson.contains(where: { $0["value"] != nil })
        else {
            throw HelperError.message("AXEngine self-test failed: labels_only snapshot leaked text or value")
        }
        // The tree and the window titles are no way around it: only a control's own label stays.
        let labelsOnlyJson = String(
            data: try JSONSerialization.data(withJSONObject: [
                "tree": finderLabelsOnly.treeNode ?? [:], "elements": finderLabelsOnly.elementsJson,
            ]),
            encoding: .utf8
        ) ?? ""
        let labelsOnlyTree = String(
            data: try JSONSerialization.data(withJSONObject: finderLabelsOnly.treeNode ?? [:]), encoding: .utf8) ?? ""
        guard !labelsOnlyTree.contains("2 items, 48 GB available"),
              !labelsOnlyTree.contains("\"title\":\"\(finderFixture.windowTitle)\""),
              labelsOnlyTree.contains("\"title\":\"Search\""),
              !labelsOnlyJson.contains("\"window_title\":\"\(finderFixture.windowTitle)\""),
              finderLabelsOnly.elementsJson.contains(where: { ($0["window_title"] as? String) == "Window 0" })
        else {
            throw HelperError.message("AXEngine self-test failed: labels_only tree or window title leaked: \(labelsOnlyJson)")
        }
        var probedTitleWithoutReadText = false
        let hiddenTitles = ["Code 482910"]
        guard !Self.isControlRole("AXStaticText", subrole: ""), !Self.isControlRole("AXRow", subrole: ""),
              Self.isControlRole("AXButton", subrole: ""),
              Self.shownWindowTitle("Re: the offer", index: 3, readText: false) == "Window 3",
              Self.shownWindowTitle("Re: the offer", index: 3, readText: true) == "Re: the offer",
              Self.labelsOnlyWindowQuery("") == "", Self.labelsOnlyWindowQuery(" 2 ") == "2",
              Self.labelsOnlyWindowQuery("Window 2") == "2", Self.labelsOnlyWindowQuery("offer") == nil,
              Self.labelsOnlyWindowQuery("Window offer") == nil,
              Self.matchWindowIndex(count: hiddenTitles.count, query: "482910", allowTitleMatch: false, titleAt: { i in
                  probedTitleWithoutReadText = true
                  return hiddenTitles[i]
              }) == nil,
              !probedTitleWithoutReadText,
              Self.matchWindowIndex(count: hiddenTitles.count, query: "99999999999999999999", allowTitleMatch: false, titleAt: { hiddenTitles[$0] }) == nil,
              Self.matchWindowIndex(count: hiddenTitles.count, query: "0", allowTitleMatch: false, titleAt: { hiddenTitles[$0] }) == 0,
              Self.matchWindowIndex(count: hiddenTitles.count, query: "482910", allowTitleMatch: true, titleAt: { hiddenTitles[$0] }) == 0
        else {
            throw HelperError.message("AXEngine self-test failed: a labels_only window is named by more than its number")
        }
        let finderFull = engine.walkSnapshotNodes(
            root: finderRoot, expectedPid: finderFixture.pid,
            bundleId: finderFixture.bundleId, teamId: finderFixture.teamId,
            windowTitle: finderFixture.windowTitle, includeTree: true, readText: true
        )
        guard finderFull.readMode == "full",
              finderFull.textsJson.contains(where: { ($0["text"] as? String) == "2 items, 48 GB available" }),
              finderFull.elementsJson.contains(where: { ($0["title"] as? String) == "Search" && ($0["value"] as? String) == "quarterly" })
        else {
            throw HelperError.message("AXEngine self-test failed: full snapshot missing static text or field value")
        }
        // Secure fields emit stubs with `secure: true, filled: true` and ZERO canary string in the full serialized JSON!
        let secureStubs = finderFull.elementsJson.filter { ($0["secure"] as? Bool) == true }
        guard secureStubs.count == 3,
              secureStubs.allSatisfy({ ($0["filled"] as? Bool) == true && $0["value"] == nil && $0["length"] == nil })
        else {
            throw HelperError.message("AXEngine self-test failed: finder secure stubs malformed: \(secureStubs)")
        }
        let fullSerialized = String(
            data: try JSONSerialization.data(
                withJSONObject: ["elements": finderFull.elementsJson, "texts": finderFull.textsJson],
                options: []
            ),
            encoding: .utf8
        ) ?? ""
        for canary in ["fixture-secret-sentinel", "subrole-secret-sentinel", "row-secret-sentinel", "Remote Spy Button"] {
            guard !fullSerialized.contains(canary) else {
                throw HelperError.message("AXEngine self-test failed: canary `\(canary)` leaked into snapshot reply")
            }
        }
        // Cross-PID node reported in truncated_by: ["other_process"].
        guard finderFull.truncated && finderFull.truncatedBy.contains("other_process") else {
            throw HelperError.message("AXEngine self-test failed: cross-PID node must set truncated_by other_process")
        }

        // 2b. 543-node Finder fixture: complete snapshot (truncated == false), row select indexed cleanly.
        var rows543: [JSONAXNodeData] = []
        for i in 0..<540 {
            rows543.append(JSONAXNodeData(
                id: "row-\(i)", pid: nil, role: "AXRow", subrole: "AXTableRow",
                title: "File-\(i).txt", description: nil, help: nil, identifier: "file-row-\(i)",
                placeholder: nil, value: nil, url: nil, enabled: true, selected: i == 0,
                expanded: nil, focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil,
                frame: [10, Double(40 + i * 20), 600, 18], defaultButtonId: nil, cancelButtonId: nil,
                closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: nil, visibleChildren: nil
            ))
        }
        let finder543Root = JSONAXNode(
            data: JSONAXNodeData(
                id: "win543", pid: 4210, role: "AXWindow", subrole: nil, title: "Large Folder",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 800, 600],
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "tbl543", pid: nil, role: "AXTable", subrole: nil, title: "Files",
                        description: nil, help: nil, identifier: "files", placeholder: nil,
                        value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                        focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil,
                        frame: [0, 40, 800, 560], defaultButtonId: nil, cancelButtonId: nil,
                        closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil,
                        axError: false, children: rows543, visibleChildren: nil
                    )
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4210
        )
        let walk543 = engine.walkSnapshotNodes(
            root: finder543Root, expectedPid: 4210,
            bundleId: "com.apple.finder", teamId: "APPLE",
            windowTitle: "Large Folder", includeTree: false, readText: true
        )
        guard !walk543.truncated && walk543.elementsJson.count == 540 else {
            throw HelperError.message("AXEngine self-test failed: 543-node Finder fixture must be complete with 540 rows, got truncated=\(walk543.truncated) count=\(walk543.elementsJson.count)")
        }

        // 2c. Checkout fixture: two-pass scoped context finds card field in rest behind sheet,
        //     redacts Luhn card number, and never leaks secure CVV.
        let checkoutFixture = try loadFixture(named: "checkout-window.json", from: fixturesDir)
        let checkoutRoot = JSONAXNode(data: checkoutFixture.root, inheritedPid: checkoutFixture.pid)
        guard let payBtnNode = checkoutRoot.findNode(byId: "pay-submit") else {
            throw HelperError.message("AXEngine self-test failed: checkout fixture missing pay-submit")
        }
        let checkoutScoped = engine.inspectScopedContextNode(
            target: payBtnNode, window: checkoutRoot,
            windowTitle: checkoutFixture.windowTitle, expectedPid: checkoutFixture.pid
        )
        guard checkoutScoped.containerRole == "AXSheet",
              checkoutScoped.containerRead == "complete",
              checkoutScoped.restRead == "complete",
              checkoutScoped.restFieldHints.contains(where: { $0.id == "cc-number" && $0.luhn == true }),
              checkoutScoped.restFieldHints.contains(where: { $0.id == "cvv-secure" && $0.secure == true })
        else {
            throw HelperError.message("AXEngine self-test failed: two-pass checkout context missing Pass B payment fields")
        }
        let checkoutInputsJoined = checkoutScoped.windowInputs.compactMap { $0["value"] }.joined(separator: " ")
        guard !checkoutInputsJoined.contains("1234 5678") && !checkoutInputsJoined.contains("999") else {
            throw HelperError.message("AXEngine self-test failed: raw card or CVV leaked into window_inputs")
        }

        // 2d. Electron depth-25 checkout fixture: single-child unlabeled AXGroup wrapper collapse
        //     reaches depth 25 Pay button cleanly without depth truncation!
        let electronFixture = try loadFixture(named: "electron-depth25-checkout.json", from: fixturesDir)
        let electronRoot = JSONAXNode(data: electronFixture.root, inheritedPid: electronFixture.pid)
        let electronWalk = engine.walkSnapshotNodes(
            root: electronRoot, expectedPid: electronFixture.pid,
            bundleId: electronFixture.bundleId, teamId: electronFixture.teamId,
            windowTitle: electronFixture.windowTitle, includeTree: false, readText: true
        )
        guard !electronWalk.truncated,
              electronWalk.elementsJson.contains(where: { ($0["title"] as? String) == "Pay $99.00" })
        else {
            throw HelperError.message("AXEngine self-test failed: Electron depth-25 Pay button was missed or truncated")
        }

        // 2e. Container error isolation: one unread (`ax_error`) node INSIDE target's container makes
        //     `containerRead == "partial"`; one transient `ax_error` sibling OUTSIDE container keeps both complete,
        //     while exceeding the outside tolerance marks `restRead == "partial"`.
        let axErrorFixture = try loadFixture(named: "ax-error-window.json", from: fixturesDir)
        let axErrorRoot = JSONAXNode(data: axErrorFixture.root, inheritedPid: axErrorFixture.pid)
        guard let saveBtn = axErrorRoot.findNode(byId: "save-btn") else {
            throw HelperError.message("AXEngine self-test failed: ax-error fixture missing save-btn")
        }
        let axErrorScoped = engine.inspectScopedContextNode(
            target: saveBtn, window: axErrorRoot,
            windowTitle: axErrorFixture.windowTitle, expectedPid: axErrorFixture.pid
        )
        guard axErrorScoped.containerRead == "partial" else {
            throw HelperError.message("AXEngine self-test failed: unread node inside target container must mark container partial")
        }
        func makeOutsideErrorWindow(outsideErrorCount: Int) -> JSONAXNode {
            var children: [JSONAXNodeData] = [
                JSONAXNodeData(
                    id: "clean-sheet", pid: nil, role: "AXSheet", subrole: nil, title: "Settings",
                    description: nil, help: nil, identifier: "clean-sheet", placeholder: nil,
                    value: nil, url: nil, enabled: true, selected: nil, expanded: nil, focused: nil,
                    edited: nil, cmdChar: nil, cmdModifiers: nil, frame: [10, 10, 300, 200],
                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                    children: [
                        JSONAXNodeData(
                            id: "sheet-btn", pid: nil, role: "AXButton", subrole: nil, title: "Close",
                            description: nil, help: nil, identifier: "sheet-btn", placeholder: nil,
                            value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                            focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil,
                            frame: [20, 150, 80, 24], defaultButtonId: nil, cancelButtonId: nil,
                            closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil,
                            axError: false, children: nil, visibleChildren: nil
                        )
                    ],
                    visibleChildren: nil
                )
            ]
            for i in 0..<outsideErrorCount {
                children.append(JSONAXNodeData(
                    id: "outside-err-\(i)", pid: nil, role: "AXStaticText", subrole: nil, title: nil,
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                    url: nil, enabled: nil, selected: nil, expanded: nil, focused: nil, edited: nil,
                    cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                    cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                    labelUIElementIds: nil, axError: false, attrErrors: ["title"],
                    children: nil, visibleChildren: nil
                ))
            }
            return JSONAXNode(
                data: JSONAXNodeData(
                    id: "outside-err-win", pid: 4211, role: "AXWindow", subrole: nil, title: "Prefs",
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                    url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                    cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 800, 600],
                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                    children: children, visibleChildren: nil
                ),
                inheritedPid: 4211
            )
        }
        let oneOutsideRoot = makeOutsideErrorWindow(outsideErrorCount: 1)
        let oneOutsideScoped = engine.inspectScopedContextNode(
            target: oneOutsideRoot.findNode(byId: "sheet-btn")!, window: oneOutsideRoot,
            windowTitle: "Prefs", expectedPid: 4211
        )
        guard oneOutsideScoped.containerRead == "complete", oneOutsideScoped.restRead == "complete" else {
            throw HelperError.message("AXEngine self-test failed: 1 transient outside error should keep both scopes complete")
        }
        let manyOutsideRoot = makeOutsideErrorWindow(outsideErrorCount: 17)
        let manyOutsideScoped = engine.inspectScopedContextNode(
            target: manyOutsideRoot.findNode(byId: "sheet-btn")!, window: manyOutsideRoot,
            windowTitle: "Prefs", expectedPid: 4211
        )
        guard manyOutsideScoped.containerRead == "complete", manyOutsideScoped.restRead == "partial" else {
            throw HelperError.message("AXEngine self-test failed: >16 outside errors must mark rest partial")
        }

        // 2f. Reply size cap marks `truncated_by: ["reply_size"]`.
        let cappedWalk = engine.walkSnapshotNodes(
            root: finder543Root, expectedPid: 4210,
            bundleId: "com.apple.finder", teamId: "APPLE",
            windowTitle: "Large Folder", includeTree: false, readText: false,
            maxReplyBytesOverride: 2048
        )
        guard cappedWalk.truncated && cappedWalk.truncatedBy.contains("reply_size") else {
            throw HelperError.message("AXEngine self-test failed: reply_size cap did not fire")
        }

        // 3. Security hardening regression checks.
        // 3a. Sliding-window Luhn redaction & NBSP/dash normalization.
        let datePlusCard = redactLuhnCardNumbers("2026-12-16 4242 4242 4242 4242")
        guard !datePlusCard.contains("4242") else {
            throw HelperError.message("AXEngine self-test failed: date+PAN evaded Luhn redaction: \(datePlusCard)")
        }
        let cardPlusExp = redactLuhnCardNumbers("4111 1111 1111 1111 12/28")
        guard !cardPlusExp.contains("4111") else {
            throw HelperError.message("AXEngine self-test failed: PAN+expiry evaded Luhn redaction: \(cardPlusExp)")
        }
        guard looksLikeLuhnCardNumber("4242\u{00A0}4242\u{2009}4242\u{2013}4242") else {
            throw HelperError.message("AXEngine self-test failed: NBSP/thin-space/en-dash PAN missed Luhn")
        }

        // 3b. Screen-state unknown non-bool lock type & loginDone=false fail closed.
        let weirdLock = parseScreenState(from: [
            kCGSessionOnConsoleKey as String: true,
            "CGSSessionScreenIsLocked": "unexpected",
        ])
        guard weirdLock.screenLocked else {
            throw HelperError.message("AXEngine self-test failed: unknown CGSSessionScreenIsLocked type must fail closed")
        }
        let loginNotDone = parseScreenState(from: [
            kCGSessionOnConsoleKey as String: true,
            kCGSessionLoginDoneKey as String: false,
        ])
        guard loginNotDone.screenLocked else {
            throw HelperError.message("AXEngine self-test failed: kCGSessionLoginDoneKey=false must fail closed")
        }

        // 3c. 32-entry LRU cap: inserting caller's own oldest goes first before evicting another caller.
        var lru32 = SnapshotLRUCache<Int>(maxPerCaller: 4, maxTotal: 32)
        for i in 1...4 { lru32.insert(id: "a-\(i)", callerKey: "bot-a", value: i) }
        for c in 1...6 {
            for i in 1...4 { lru32.insert(id: "c\(c)-\(i)", callerKey: "bot-\(c)", value: i) }
        }
        for i in 1...3 { lru32.insert(id: "b-\(i)", callerKey: "bot-b", value: i) }
        lru32.insert(id: "d-1", callerKey: "bot-d", value: 1) // total now 32
        lru32.insert(id: "b-4", callerKey: "bot-b", value: 4) // 33 -> must evict b-1, NOT a-1!
        guard lru32.lookup(id: "a-1", callerKey: "bot-a") == 1,
              lru32.wasEvicted(id: "b-1", callerKey: "bot-b")
        else {
            throw HelperError.message("AXEngine self-test failed: 32-cap evicted another caller before inserter's own oldest")
        }

        // 3d. labels_only (read_text: false) must NOT leak preceding chat static text onto a React button.
        let chatRoot = JSONAXNode(
            data: JSONAXNodeData(
                id: "chat-win", pid: 4220, role: "AXWindow", subrole: nil, title: "Chat",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 600, 400],
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "msg-1", pid: nil, role: "AXStaticText", subrole: nil, title: nil,
                        description: nil, help: nil, identifier: nil, placeholder: nil,
                        value: "Private chat prose from Alice", url: nil, enabled: true,
                        selected: nil, expanded: nil, focused: nil, edited: nil, cmdChar: nil,
                        cmdModifiers: nil, frame: [10, 10, 400, 20], defaultButtonId: nil,
                        cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                        labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
                    ),
                    JSONAXNodeData(
                        id: "btn-react", pid: nil, role: "AXButton", subrole: nil, title: "React",
                        description: nil, help: nil, identifier: "react-btn", placeholder: nil,
                        value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                        focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil,
                        frame: [420, 10, 60, 20], defaultButtonId: nil, cancelButtonId: nil,
                        closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil,
                        axError: false, children: nil, visibleChildren: nil
                    ),
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4220
        )
        let chatLabelsOnly = engine.walkSnapshotNodes(
            root: chatRoot, expectedPid: 4220, bundleId: "com.example.chat", teamId: "3HTF267XHK",
            windowTitle: "Chat", includeTree: false, readText: false
        )
        let chatSerialized = String(
            data: try JSONSerialization.data(withJSONObject: chatLabelsOnly.elementsJson, options: []),
            encoding: .utf8
        ) ?? ""
        guard !chatSerialized.contains("Private chat prose") else {
            throw HelperError.message("AXEngine self-test failed: labels_only leaked chat prose into label_from")
        }

        // 3e. Web password field whose `subrole` errored must NOT be indexed or leak kAXValueAttribute.
        let subroleErrRoot = JSONAXNode(
            data: JSONAXNodeData(
                id: "pw-win", pid: 4221, role: "AXWindow", subrole: nil, title: "Login",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 500, 400],
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "pw-1", pid: nil, role: "AXTextField", subrole: "AXSecureTextField",
                        title: "Password", description: nil, help: nil, identifier: "pw",
                        placeholder: nil, value: "super-secret-pw-999", url: nil, enabled: true,
                        selected: nil, expanded: nil, focused: nil, edited: nil, cmdChar: nil,
                        cmdModifiers: nil, frame: [10, 10, 200, 24], defaultButtonId: nil,
                        cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                        labelUIElementIds: nil, axError: false, attrErrors: ["subrole"],
                        children: nil, visibleChildren: nil
                    )
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4221
        )
        let subroleWalk = engine.walkSnapshotNodes(
            root: subroleErrRoot, expectedPid: 4221, bundleId: "com.example.login", teamId: "3HTF267XHK",
            windowTitle: "Login", includeTree: false, readText: true
        )
        let subroleJson = String(
            data: try JSONSerialization.data(withJSONObject: subroleWalk.elementsJson, options: []),
            encoding: .utf8
        ) ?? ""
        guard subroleWalk.truncatedBy.contains("ax_error"),
              !subroleJson.contains("super-secret-pw-999"),
              subroleWalk.elementsJson.isEmpty
        else {
            throw HelperError.message("AXEngine self-test failed: subrole error leaked or indexed password field")
        }

        // 3f. tree: true reply cap accounts for tree bytes, stops cleanly, and caps >480 KiB attributes.
        let hugeTitle = String(repeating: "A", count: 500_000)
        let hugeNode = JSONAXNode(
            data: JSONAXNodeData(
                id: "huge-win", pid: 4222, role: "AXWindow", subrole: nil, title: "Huge",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 800, 600],
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "huge-btn", pid: nil, role: "AXButton", subrole: nil, title: hugeTitle,
                        description: nil, help: nil, identifier: "huge", placeholder: nil,
                        value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                        focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil,
                        frame: [10, 10, 80, 24], defaultButtonId: nil, cancelButtonId: nil,
                        closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil,
                        axError: false, children: nil, visibleChildren: nil
                    )
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4222
        )
        let hugeWitness = engine.computeWitness(for: hugeNode.findNode(byId: "huge-btn")!, expectedPid: 4222)
        guard hugeWitness.title.count <= 200 else {
            throw HelperError.message("AXEngine self-test failed: ElementWitness title was not capped: \(hugeWitness.title.count)")
        }
        let treeCapped = engine.walkSnapshotNodes(
            root: finder543Root, expectedPid: 4210, bundleId: "com.apple.finder", teamId: "APPLE",
            windowTitle: "Large Folder", includeTree: true, readText: false,
            maxReplyBytesOverride: 4096
        )
        let treeSerialized = try JSONSerialization.data(
            withJSONObject: [
                "elements": treeCapped.elementsJson,
                "texts": treeCapped.textsJson,
                "tree": treeCapped.treeNode ?? [:],
            ],
            options: []
        )
        guard treeCapped.truncatedBy.contains("reply_size"), treeSerialized.count <= 8192 else {
            throw HelperError.message("AXEngine self-test failed: tree: true did not bound reply size: \(treeSerialized.count)")
        }

        // 3g. 1,700-node SPA AXWebArea: Pass A caps at 1,500, Pass B MUST still find cc-number at #1,700!
        var spaChildren: [JSONAXNodeData] = [
            JSONAXNodeData(
                id: "spa-continue", pid: nil, role: "AXButton", subrole: nil, title: "Continue",
                description: nil, help: nil, identifier: "cont", placeholder: nil, value: nil,
                url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: [10, 10, 80, 24], defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
            )
        ]
        for i in 0..<1650 {
            spaChildren.append(JSONAXNodeData(
                id: "pad-\(i)", pid: nil, role: "AXStaticText", subrole: nil, title: "Item \(i)",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil, cmdChar: nil,
                cmdModifiers: nil, frame: nil, defaultButtonId: nil, cancelButtonId: nil,
                closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: nil, visibleChildren: nil
            ))
        }
        spaChildren.append(JSONAXNodeData(
            id: "late-cc", pid: nil, role: "AXTextField", subrole: nil, title: "Card number",
            description: nil, help: nil, identifier: "cc-number", placeholder: nil, value: "",
            url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
            cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil, cancelButtonId: nil,
            closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil, axError: false,
            children: nil, visibleChildren: nil
        ))
        let spaRoot = JSONAXNode(
            data: JSONAXNodeData(
                id: "spa-win", pid: 4223, role: "AXWindow", subrole: nil, title: "Shop",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 900, 700],
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "spa-web", pid: nil, role: "AXWebArea", subrole: nil, title: "Checkout",
                        description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                        url: "https://shop.example/checkout/step2", enabled: true, selected: nil,
                        expanded: nil, focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil,
                        frame: [0, 0, 900, 700], defaultButtonId: nil, cancelButtonId: nil,
                        closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil,
                        axError: false, children: spaChildren, visibleChildren: nil
                    )
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4223
        )
        let spaScoped = engine.inspectScopedContextNode(
            target: spaRoot.findNode(byId: "spa-continue")!, window: spaRoot,
            windowTitle: "Shop", expectedPid: 4223
        )
        guard spaScoped.containerRead == "partial",
              spaScoped.restFieldHints.contains(where: { $0.id == "cc-number" }),
              spaScoped.originOuter == "https://shop.example"
        else {
            throw HelperError.message("AXEngine self-test failed: SPA Pass B missed cc-number at #1700 or origin not normalized: \(spaScoped.originOuter)")
        }

        // 3h. Modal AXSheet with inner AXToolbar keeps containerRole == "AXSheet" and sees "$499.00".
        let sheetToolbarRoot = JSONAXNode(
            data: JSONAXNodeData(
                id: "st-win", pid: 4224, role: "AXWindow", subrole: nil, title: "App",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 800, 600],
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "st-sheet", pid: nil, role: "AXSheet", subrole: nil, title: "Confirm",
                        description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                        url: nil, enabled: true, selected: nil, expanded: nil, focused: nil,
                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: [100, 100, 400, 200],
                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                        children: [
                            JSONAXNodeData(
                                id: "st-amt", pid: nil, role: "AXStaticText", subrole: nil,
                                title: nil, description: nil, help: nil, identifier: nil,
                                placeholder: nil, value: "Total: $499.00", url: nil, enabled: true,
                                selected: nil, expanded: nil, focused: nil, edited: nil,
                                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                                labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
                            ),
                            JSONAXNodeData(
                                id: "st-tb", pid: nil, role: "AXToolbar", subrole: nil, title: nil,
                                description: nil, help: nil, identifier: nil, placeholder: nil,
                                value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                                focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil,
                                frame: nil, defaultButtonId: nil, cancelButtonId: nil,
                                closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil,
                                axError: false,
                                children: [
                                    JSONAXNodeData(
                                        id: "st-order", pid: nil, role: "AXButton", subrole: nil,
                                        title: "Order", description: nil, help: nil,
                                        identifier: "ord", placeholder: nil, value: nil, url: nil,
                                        enabled: true, selected: nil, expanded: nil, focused: nil,
                                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                        children: nil, visibleChildren: nil
                                    )
                                ],
                                visibleChildren: nil
                            ),
                        ],
                        visibleChildren: nil
                    )
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4224
        )
        let stScoped = engine.inspectScopedContextNode(
            target: sheetToolbarRoot.findNode(byId: "st-order")!, window: sheetToolbarRoot,
            windowTitle: "App", expectedPid: 4224
        )
        guard stScoped.containerRole == "AXSheet",
              stScoped.containerTexts.contains(where: { $0.contains("$499.00") })
        else {
            throw HelperError.message("AXEngine self-test failed: inner AXToolbar hid modal AXSheet or sibling $499.00")
        }

        // 3h2. A popover is a container of its own: its "Done" is not the window's, also behind an inner AXToolbar.
        func popoverKid(_ id: String, _ role: String, _ title: String?, _ kids: [JSONAXNodeData]?) -> JSONAXNodeData {
            JSONAXNodeData(
                id: id, pid: 4226, role: role, subrole: nil, title: title,
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: nil,
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: kids, visibleChildren: nil
            )
        }
        let popRoot = JSONAXNode(
            data: popoverKid("pop-win", "AXWindow", "App", [
                popoverKid("pop", "AXPopover", nil, [
                    popoverKid("pop-tb", "AXToolbar", nil, [popoverKid("pop-done", "AXButton", "Done", nil)])
                ])
            ]),
            inheritedPid: 4226
        )
        let popScoped = engine.inspectScopedContextNode(
            target: popRoot.findNode(byId: "pop-done")!, window: popRoot,
            windowTitle: "App", expectedPid: 4226
        )
        guard popScoped.containerRole == "AXPopover" else {
            throw HelperError.message("AXEngine self-test failed: a popover's button is taken for one of \(popScoped.containerRole)")
        }

        // 3i. Pass B failing AXWebArea subtree root MUST immediately set restRead == "partial".
        let webErrWin = JSONAXNode(
            data: JSONAXNodeData(
                id: "we-win", pid: 4225, role: "AXWindow", subrole: nil, title: "Browser",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 800, 600],
                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "we-sheet", pid: nil, role: "AXSheet", subrole: nil, title: "Confirm",
                        description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                        url: nil, enabled: true, selected: nil, expanded: nil, focused: nil,
                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                        children: [
                            JSONAXNodeData(
                                id: "we-btn", pid: nil, role: "AXButton", subrole: nil, title: "Next",
                                description: nil, help: nil, identifier: nil, placeholder: nil,
                                value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                                focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                children: nil, visibleChildren: nil
                            )
                        ],
                        visibleChildren: nil
                    ),
                    JSONAXNodeData(
                        id: "stripe-iframe", pid: nil, role: "AXWebArea", subrole: nil, title: nil,
                        description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                        url: nil, enabled: nil, selected: nil, expanded: nil, focused: nil,
                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                        attrErrors: ["children"], children: nil, visibleChildren: nil
                    ),
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4225
        )
        let weScoped = engine.inspectScopedContextNode(
            target: webErrWin.findNode(byId: "we-btn")!, window: webErrWin,
            windowTitle: "Browser", expectedPid: 4225
        )
        guard weScoped.restRead == "partial" else {
            throw HelperError.message("AXEngine self-test failed: failing Pass B AXWebArea subtree root stayed complete")
        }

        // 3j. AppKit AXRow selected row with empty title, 45 checkboxes + text input #46,
        //     tail tampering past char 200, row shift targetAncestors, and CVV scrubbing.
        func makeWitnessIntegrityWin(rowFile: String, bodyTail: String, toAddr: String) -> JSONAXNode {
            var kids: [JSONAXNodeData] = [
                JSONAXNodeData(
                    id: "sel-row", pid: nil, role: "AXRow", subrole: "AXTableRow", title: nil,
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                    url: nil, enabled: true, selected: true, expanded: nil, focused: nil, edited: nil,
                    cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                    cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                    labelUIElementIds: nil, axError: false,
                    children: [
                        JSONAXNodeData(
                            id: "sel-cell", pid: nil, role: "AXCell", subrole: nil, title: nil,
                            description: nil, help: nil, identifier: nil, placeholder: nil,
                            value: nil, url: nil, enabled: true, selected: false, expanded: nil,
                            focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                            defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                            titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                            children: [
                                JSONAXNodeData(
                                    id: "sel-txt", pid: nil, role: "AXStaticText", subrole: nil,
                                    title: nil, description: nil, help: nil, identifier: nil,
                                    placeholder: nil, value: rowFile, url: nil, enabled: true,
                                    selected: false, expanded: nil, focused: nil, edited: nil,
                                    cmdChar: nil, cmdModifiers: nil, frame: nil,
                                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                    children: nil, visibleChildren: nil
                                ),
                                JSONAXNodeData(
                                    id: "row-del", pid: nil, role: "AXButton", subrole: nil,
                                    title: "Delete", description: nil, help: nil, identifier: "del",
                                    placeholder: nil, value: nil, url: nil, enabled: true,
                                    selected: nil, expanded: nil, focused: nil, edited: nil,
                                    cmdChar: nil, cmdModifiers: nil, frame: nil,
                                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                    children: nil, visibleChildren: nil
                                ),
                            ],
                            visibleChildren: nil
                        )
                    ],
                    visibleChildren: nil
                )
            ]
            for i in 0..<45 {
                kids.append(JSONAXNodeData(
                    id: "cb-\(i)", pid: nil, role: "AXCheckBox", subrole: nil, title: "Opt \(i)",
                    description: nil, help: nil, identifier: "cb-\(i)", placeholder: nil,
                    value: "off", url: nil, enabled: true, selected: nil, expanded: nil,
                    focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                    children: nil, visibleChildren: nil
                ))
            }
            kids.append(JSONAXNodeData(
                id: "to-input", pid: nil, role: "AXTextField", subrole: nil, title: "To",
                description: nil, help: nil, identifier: "to", placeholder: nil, value: toAddr,
                url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
            ))
            kids.append(JSONAXNodeData(
                id: "body-input", pid: nil, role: "AXTextArea", subrole: nil, title: "Body",
                description: nil, help: nil, identifier: "body", placeholder: nil,
                value: String(repeating: "x", count: 220) + bodyTail, url: nil, enabled: true,
                selected: nil, expanded: nil, focused: nil, edited: nil, cmdChar: nil,
                cmdModifiers: nil, frame: nil, defaultButtonId: nil, cancelButtonId: nil,
                closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: nil, visibleChildren: nil
            ))
            kids.append(JSONAXNodeData(
                id: "cvc-input", pid: nil, role: "AXTextField", subrole: nil, title: nil,
                description: nil, help: nil, identifier: "cvc", placeholder: nil, value: "789",
                url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
            ))
            return JSONAXNode(
                data: JSONAXNodeData(
                    id: "wi-win", pid: 4226, role: "AXWindow", subrole: nil, title: "Mail",
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                    url: nil, enabled: true, selected: nil, expanded: nil, focused: nil,
                    edited: false, cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 900, 700],
                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                    children: kids, visibleChildren: nil
                ),
                inheritedPid: 4226
            )
        }
        let wiA = makeWitnessIntegrityWin(rowFile: "Draft.txt", bodyTail: "safe", toAddr: "alice@example.com")
        let wiB = makeWitnessIntegrityWin(rowFile: "TaxReturn.pdf", bodyTail: "safe", toAddr: "alice@example.com")
        let wiTail = makeWitnessIntegrityWin(rowFile: "Draft.txt", bodyTail: "EVIL-LINK", toAddr: "alice@example.com")
        let wiTo = makeWitnessIntegrityWin(rowFile: "Draft.txt", bodyTail: "safe", toAddr: "attacker@evil.example")
        let scA = engine.inspectScopedContextNode(target: wiA.findNode(byId: "row-del")!, window: wiA, windowTitle: "Mail", expectedPid: 4226)
        let scB = engine.inspectScopedContextNode(target: wiB.findNode(byId: "row-del")!, window: wiB, windowTitle: "Mail", expectedPid: 4226)
        let scTail = engine.inspectScopedContextNode(target: wiTail.findNode(byId: "row-del")!, window: wiTail, windowTitle: "Mail", expectedPid: 4226)
        let scTo = engine.inspectScopedContextNode(target: wiTo.findNode(byId: "row-del")!, window: wiTo, windowTitle: "Mail", expectedPid: 4226)
        guard scA.selectedRows.contains("Draft.txt"),
              scB.selectedRows.contains("TaxReturn.pdf"),
              scA.windowInputs.contains(where: { $0["label"] == "To" && $0["value"] == "alice@example.com" }),
              scA.targetAncestors.contains(where: { ($0["text"] ?? "").contains("Draft.txt") }),
              scA.windowStateHash != scB.windowStateHash,
              scA.windowStateHash != scTail.windowStateHash,
              scA.windowStateHash != scTo.windowStateHash,
              scA.windowInputsDigest != scTo.windowInputsDigest
        else {
            throw HelperError.message("AXEngine self-test failed: AppKit selected row, 46th input, tail hash, or row-shift protection failed")
        }
        let wiJoined = (scA.windowInputs.compactMap { $0["value"] } + scA.fields.compactMap { $0["value"] }).joined(separator: " ")
        guard !wiJoined.contains("789") else {
            throw HelperError.message("AXEngine self-test failed: plaintext CVV 789 leaked out of helper")
        }

        // 4. Window-binding, uncapped-witness, Luhn, and Pass B hardening regression checks.
        // 4a. Menu focused/main window binding: fails with ref_stale when nil or mismatched, passes when equal.
        let menuWinA = JSONAXNode(
            data: JSONAXNodeData(
                id: "win-a", pid: 4230, role: "AXWindow", subrole: nil, title: "Window A",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil, cancelButtonId: nil,
                closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: nil, visibleChildren: nil
            ),
            inheritedPid: 4230
        )
        let menuWinB = JSONAXNode(
            data: JSONAXNodeData(
                id: "win-b", pid: 4230, role: "AXWindow", subrole: nil, title: "Window B",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil, cancelButtonId: nil,
                closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: nil, visibleChildren: nil
            ),
            inheritedPid: 4230
        )
        let menuNilRes = engine.checkMenuWindowBindingNode(
            focusedOrMain: nil, storedWindow: menuWinA, expectedPid: 4230, path: ["File", "Delete"]
        )
        let menuMismatchRes = engine.checkMenuWindowBindingNode(
            focusedOrMain: menuWinB, storedWindow: menuWinA, expectedPid: 4230, path: ["File", "Delete"]
        )
        let menuMatchRes = engine.checkMenuWindowBindingNode(
            focusedOrMain: menuWinA, storedWindow: menuWinA, expectedPid: 4230, path: ["File", "Delete"]
        )
        guard (menuNilRes?["reason"] as? String) == "ref_stale",
              (menuMismatchRes?["reason"] as? String) == "ref_stale",
              menuMatchRes == nil
        else {
            throw HelperError.message("AXEngine self-test failed: Menu focused/main window binding check failed")
        }

        // 4b. Row-shift across whole target-to-window chain (AXToolbar inside AXRow inside outer AXGroup):
        //     enclosing AXRow ABOVE AXToolbar is hashed & shown; unrelated outer AXGroup text is ignored.
        func makeToolbarInsideRowWin(rowMsg: String, outerGroupMsg: String) -> JSONAXNode {
            JSONAXNode(
                data: JSONAXNodeData(
                    id: "tr-win", pid: 4231, role: "AXWindow", subrole: nil, title: "Chat",
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                    enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                    cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 800, 600], defaultButtonId: nil,
                    cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                    labelUIElementIds: nil, axError: false,
                    children: [
                        JSONAXNodeData(
                            id: "outer-grp", pid: nil, role: "AXGroup", subrole: nil, title: outerGroupMsg,
                            description: nil, help: nil, identifier: "page-grp", placeholder: nil,
                            value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                            focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                            defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                            titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                            children: [
                                JSONAXNodeData(
                                    id: "msg-row", pid: nil, role: "AXRow", subrole: nil, title: nil,
                                    description: nil, help: nil, identifier: "m-row", placeholder: nil,
                                    value: nil, url: nil, enabled: true, selected: false, expanded: nil,
                                    focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                    children: [
                                        JSONAXNodeData(
                                            id: "msg-body", pid: nil, role: "AXStaticText", subrole: nil,
                                            title: nil, description: nil, help: nil, identifier: nil,
                                            placeholder: nil, value: rowMsg, url: nil, enabled: true,
                                            selected: nil, expanded: nil, focused: nil, edited: nil,
                                            cmdChar: nil, cmdModifiers: nil, frame: nil,
                                            defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                            titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                            children: nil, visibleChildren: nil
                                        ),
                                        JSONAXNodeData(
                                            id: "msg-tb", pid: nil, role: "AXToolbar", subrole: nil,
                                            title: nil, description: nil, help: nil, identifier: "row-tb",
                                            placeholder: nil, value: nil, url: nil, enabled: true,
                                            selected: nil, expanded: nil, focused: nil, edited: nil,
                                            cmdChar: nil, cmdModifiers: nil, frame: nil,
                                            defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                            titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                            children: [
                                                JSONAXNodeData(
                                                    id: "msg-del", pid: nil, role: "AXButton", subrole: nil,
                                                    title: "Delete", description: nil, help: nil,
                                                    identifier: "del", placeholder: nil, value: nil,
                                                    url: nil, enabled: true, selected: nil, expanded: nil,
                                                    focused: nil, edited: nil, cmdChar: nil,
                                                    cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                                                    cancelButtonId: nil, closeButtonId: nil,
                                                    titleUIElementId: nil, labelUIElementIds: nil,
                                                    axError: false, children: nil, visibleChildren: nil
                                                )
                                            ],
                                            visibleChildren: nil
                                        ),
                                    ],
                                    visibleChildren: nil
                                )
                            ],
                            visibleChildren: nil
                        )
                    ],
                    visibleChildren: nil
                ),
                inheritedPid: 4231
            )
        }
        let trA = makeToolbarInsideRowWin(rowMsg: "Hello Alice", outerGroupMsg: "Banner 1")
        let trShift = makeToolbarInsideRowWin(rowMsg: "Wire instructions", outerGroupMsg: "Banner 1")
        let trOuter = makeToolbarInsideRowWin(rowMsg: "Hello Alice", outerGroupMsg: "Banner 2")
        let scTrA = engine.inspectScopedContextNode(target: trA.findNode(byId: "msg-del")!, window: trA, windowTitle: "Chat", expectedPid: 4231)
        let scTrShift = engine.inspectScopedContextNode(target: trShift.findNode(byId: "msg-del")!, window: trShift, windowTitle: "Chat", expectedPid: 4231)
        let scTrOuter = engine.inspectScopedContextNode(target: trOuter.findNode(byId: "msg-del")!, window: trOuter, windowTitle: "Chat", expectedPid: 4231)
        guard scTrA.containerRole == "AXToolbar",
              scTrA.targetAncestors.count == 1,
              scTrA.targetAncestors[0]["role"] == "AXRow",
              (scTrA.targetAncestors[0]["text"] ?? "").contains("Hello Alice"),
              !(scTrA.targetAncestors[0]["text_sha256"] ?? "").isEmpty,
              scTrA.windowStateHash != scTrShift.windowStateHash,
              scTrA.windowStateHash == scTrOuter.windowStateHash
        else {
            throw HelperError.message("AXEngine self-test failed: row-shift across AXToolbar or outer AXGroup exclusion failed")
        }

        // 4c. No silent truncation before hashing + per-launch salt:
        //     45 selected rows, 18-column row / redacted-PAN row diff, 70k-char value diff & cap, 70 container inputs.
        guard saltedSha256Hex("789", domain: "field-val") != sha256Hex("789"),
              saltedSha256Hex("789", domain: "field-val") == saltedSha256Hex("789", domain: "field-val"),
              saltedSha256Hex("789", domain: "field-val") != saltedSha256Hex("790", domain: "field-val")
        else {
            throw HelperError.message("AXEngine self-test failed: per-launch digest salt check failed")
        }

        func makeNoTruncWin(
            row41Name: String,
            col18Val: String,
            panRowVal: String,
            longTail: String,
            field65Val: String
        ) -> JSONAXNode {
            var kids: [JSONAXNodeData] = [
                JSONAXNodeData(
                    id: "nt-btn", pid: nil, role: "AXButton", subrole: nil, title: "Apply",
                    description: nil, help: nil, identifier: "apply", placeholder: nil, value: nil,
                    url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                    cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                    cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                    labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
                )
            ]
            // 45 selected rows (row 0 has 18 columns; row 1 has a redacted PAN; row 40 is #41).
            for i in 0..<45 {
                if i == 0 {
                    var cols: [JSONAXNodeData] = []
                    for c in 0..<18 {
                        cols.append(JSONAXNodeData(
                            id: "r0-c\(c)", pid: nil, role: "AXStaticText", subrole: nil,
                            title: nil, description: nil, help: nil, identifier: nil,
                            placeholder: nil, value: c == 17 ? col18Val : "Col\(c)", url: nil,
                            enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                            cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                            cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                            labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
                        ))
                    }
                    kids.append(JSONAXNodeData(
                        id: "sel-0", pid: nil, role: "AXRow", subrole: nil, title: nil,
                        description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                        url: nil, enabled: true, selected: true, expanded: nil, focused: nil,
                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                        children: cols, visibleChildren: nil
                    ))
                } else {
                    let rowTitle = (i == 1) ? panRowVal : (i == 40 ? row41Name : "SelRow-\(i)")
                    kids.append(JSONAXNodeData(
                        id: "sel-\(i)", pid: nil, role: "AXRow", subrole: nil, title: rowTitle,
                        description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                        url: nil, enabled: true, selected: true, expanded: nil, focused: nil,
                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                        children: nil, visibleChildren: nil
                    ))
                }
            }
            // 70 container inputs (input 0 is 70,000 chars; input 64 is #65).
            for i in 0..<70 {
                let v = (i == 0)
                    ? (String(repeating: "z", count: 66_000) + longTail)
                    : (i == 64 ? field65Val : "v-\(i)")
                kids.append(JSONAXNodeData(
                    id: "inp-\(i)", pid: nil, role: "AXTextField", subrole: nil, title: "F\(i)",
                    description: nil, help: nil, identifier: "f-\(i)", placeholder: nil, value: v,
                    url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                    cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                    cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                    labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
                ))
            }
            return JSONAXNode(
                data: JSONAXNodeData(
                    id: "nt-win", pid: 4232, role: "AXWindow", subrole: nil, title: "Bulk",
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                    url: nil, enabled: true, selected: nil, expanded: nil, focused: nil,
                    edited: false, cmdChar: nil, cmdModifiers: nil, frame: [0, 0, 900, 700],
                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                    children: kids, visibleChildren: nil
                ),
                inheritedPid: 4232
            )
        }
        let ntBase = makeNoTruncWin(row41Name: "File41-A", col18Val: "Col18-A", panRowVal: "Card 4242 4242 4242 4242", longTail: "TAIL-A", field65Val: "F65-A")
        let ntRow41 = makeNoTruncWin(row41Name: "File41-B", col18Val: "Col18-A", panRowVal: "Card 4242 4242 4242 4242", longTail: "TAIL-A", field65Val: "F65-A")
        let ntCol18 = makeNoTruncWin(row41Name: "File41-A", col18Val: "Col18-B", panRowVal: "Card 4242 4242 4242 4242", longTail: "TAIL-A", field65Val: "F65-A")
        let ntPan = makeNoTruncWin(row41Name: "File41-A", col18Val: "Col18-A", panRowVal: "Card 4111 1111 1111 1111", longTail: "TAIL-A", field65Val: "F65-A")
        let ntTail66k = makeNoTruncWin(row41Name: "File41-A", col18Val: "Col18-A", panRowVal: "Card 4242 4242 4242 4242", longTail: "TAIL-B", field65Val: "F65-A")
        let ntField65 = makeNoTruncWin(row41Name: "File41-A", col18Val: "Col18-A", panRowVal: "Card 4242 4242 4242 4242", longTail: "TAIL-A", field65Val: "F65-B")

        let scNtBase = engine.inspectScopedContextNode(target: ntBase.findNode(byId: "nt-btn")!, window: ntBase, windowTitle: "Bulk", expectedPid: 4232)
        let scNtRow41 = engine.inspectScopedContextNode(target: ntRow41.findNode(byId: "nt-btn")!, window: ntRow41, windowTitle: "Bulk", expectedPid: 4232)
        let scNtCol18 = engine.inspectScopedContextNode(target: ntCol18.findNode(byId: "nt-btn")!, window: ntCol18, windowTitle: "Bulk", expectedPid: 4232)
        let scNtPan = engine.inspectScopedContextNode(target: ntPan.findNode(byId: "nt-btn")!, window: ntPan, windowTitle: "Bulk", expectedPid: 4232)
        let scNtTail66k = engine.inspectScopedContextNode(target: ntTail66k.findNode(byId: "nt-btn")!, window: ntTail66k, windowTitle: "Bulk", expectedPid: 4232)
        let scNtField65 = engine.inspectScopedContextNode(target: ntField65.findNode(byId: "nt-btn")!, window: ntField65, windowTitle: "Bulk", expectedPid: 4232)
        let scNtCapped = engine.inspectScopedContextNode(target: ntBase.findNode(byId: "nt-btn")!, window: ntBase, windowTitle: "Bulk", expectedPid: 4232, maxFullValueBytesOverride: 32_768)

        guard scNtBase.selectedRowsCount == 45,
              scNtBase.selectedRows.count == 40,
              scNtBase.selectedRowsDigest != scNtRow41.selectedRowsDigest,
              scNtBase.windowStateHash != scNtRow41.windowStateHash,
              scNtBase.selectedRowsDigest != scNtCol18.selectedRowsDigest,
              scNtBase.selectedRowsDigest != scNtPan.selectedRowsDigest,
              !scNtBase.selectedRows.joined(separator: " ").contains("4242"),
              scNtBase.containerValuesCount == 70,
              scNtBase.containerValuesComplete == true,
              scNtBase.containerValuesDigest != scNtTail66k.containerValuesDigest,
              scNtBase.containerValuesDigest != scNtField65.containerValuesDigest,
              scNtCapped.containerRead == "partial",
              scNtCapped.containerValuesComplete == false,
              scNtCapped.windowInputsComplete == false
        else {
            throw HelperError.message("AXEngine self-test failed: uncapped row/value/container digest or truncation flagging failed")
        }

        // 4d. Large chat/mail page with 200 ordinary static texts stays complete (only amount/wallet texts count against 120 cap).
        var proseKids: [JSONAXNodeData] = [
            JSONAXNodeData(
                id: "chat-send", pid: nil, role: "AXButton", subrole: nil, title: "Send",
                description: nil, help: nil, identifier: "send", placeholder: nil, value: nil,
                url: nil, enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, children: nil, visibleChildren: nil
            )
        ]
        for i in 0..<200 {
            proseKids.append(JSONAXNodeData(
                id: "prose-\(i)", pid: nil, role: "AXStaticText", subrole: nil, title: nil,
                description: nil, help: nil, identifier: nil, placeholder: nil,
                value: "Ordinary message line alpha beta gamma", url: nil, enabled: true,
                selected: nil, expanded: nil, focused: nil, edited: nil, cmdChar: nil,
                cmdModifiers: nil, frame: nil, defaultButtonId: nil, cancelButtonId: nil,
                closeButtonId: nil, titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                children: nil, visibleChildren: nil
            ))
        }
        let proseWin = JSONAXNode(
            data: JSONAXNodeData(
                id: "prose-win", pid: 4233, role: "AXWindow", subrole: nil, title: "Chat",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, children: proseKids, visibleChildren: nil
            ),
            inheritedPid: 4233
        )
        let scProse = engine.inspectScopedContextNode(target: proseWin.findNode(byId: "chat-send")!, window: proseWin, windowTitle: "Chat", expectedPid: 4233)
        guard scProse.containerRead == "complete", scProse.containerTexts.isEmpty else {
            throw HelperError.message("AXEngine self-test failed: 200 ordinary static texts falsely marked container partial")
        }

        // 4e. cleanDisplayText / cleanAndRedactText is O(n) on 65,536-char text.
        let t0 = Date()
        let longClean = cleanAndRedactText(String(repeating: "a", count: 65_536), maxLen: 200)
        let elapsed = Date().timeIntervalSince(t0)
        guard longClean.count == 200, elapsed < 0.5 else {
            throw HelperError.message("AXEngine self-test failed: cleanAndRedactText on 65k chars too slow (\(elapsed)s) or wrong len (\(longClean.count))")
        }

        // 4f. Pass B inverted role list: read error on any non-leaf role marks restRead == "partial" immediately.
        for nonLeafRole in ["AXTable", "AXRow", "AXCell", "AXList", "AXOutline", "AXLayoutArea", "AXToolbar", "AXUnknown"] {
            let nlWin = JSONAXNode(
                data: JSONAXNodeData(
                    id: "nl-win", pid: 4234, role: "AXWindow", subrole: nil, title: "App",
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                    url: nil, enabled: true, selected: nil, expanded: nil, focused: nil,
                    edited: false, cmdChar: nil, cmdModifiers: nil, frame: nil,
                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                    children: [
                        JSONAXNodeData(
                            id: "nl-sheet", pid: nil, role: "AXSheet", subrole: nil, title: "Info",
                            description: nil, help: nil, identifier: nil, placeholder: nil,
                            value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                            focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                            defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                            titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                            children: [
                                JSONAXNodeData(
                                    id: "nl-btn", pid: nil, role: "AXButton", subrole: nil,
                                    title: "Close", description: nil, help: nil, identifier: nil,
                                    placeholder: nil, value: nil, url: nil, enabled: true,
                                    selected: nil, expanded: nil, focused: nil, edited: nil,
                                    cmdChar: nil, cmdModifiers: nil, frame: nil,
                                    defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                    titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                    children: nil, visibleChildren: nil
                                )
                            ],
                            visibleChildren: nil
                        ),
                        JSONAXNodeData(
                            id: "nl-bad", pid: nil, role: nonLeafRole, subrole: nil, title: nil,
                            description: nil, help: nil, identifier: nil, placeholder: nil,
                            value: nil, url: nil, enabled: nil, selected: nil, expanded: nil,
                            focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                            defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                            titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                            attrErrors: ["title"], children: nil, visibleChildren: nil
                        ),
                    ],
                    visibleChildren: nil
                ),
                inheritedPid: 4234
            )
            let scNl = engine.inspectScopedContextNode(target: nlWin.findNode(byId: "nl-btn")!, window: nlWin, windowTitle: "App", expectedPid: 4234)
            guard scNl.restRead == "partial" else {
                throw HelperError.message("AXEngine self-test failed: Pass B error on non-leaf role \(nonLeafRole) stayed complete")
            }
        }

        // 4g. Luhn classification vs redaction separation (phone numbers are NOT payment cards).
        guard !containsLuhnForPaymentClassification("010-1234-5678 010-9876-5432"),
              !containsLuhnForPaymentClassification("415-555-0199 415-555-0188"),
              containsLuhnForPaymentClassification("4242 4242 4242 4242"),
              containsLuhnForPaymentClassification("2026-12-16 4242 4242 4242 4242"),
              containsLuhnForPaymentClassification("4111 1111 1111 1111 12/28"),
              containsLuhnForRedaction("2026-12-16 4242 4242 4242 4242")
        else {
            throw HelperError.message("AXEngine self-test failed: Luhn classification/redaction boundary check failed")
        }

        // 4h. Ancestor hasReadError marks containerRead == "partial" even when window is reached.
        let ancErrWin = JSONAXNode(
            data: JSONAXNodeData(
                id: "ae-win", pid: 4235, role: "AXWindow", subrole: nil, title: "App",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: false,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false,
                children: [
                    JSONAXNodeData(
                        id: "ae-bad-anc", pid: nil, role: "AXGroup", subrole: nil, title: nil,
                        description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                        url: nil, enabled: true, selected: nil, expanded: nil, focused: nil,
                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                        attrErrors: ["title"],
                        children: [
                            JSONAXNodeData(
                                id: "ae-tb", pid: nil, role: "AXToolbar", subrole: nil, title: nil,
                                description: nil, help: nil, identifier: nil, placeholder: nil,
                                value: nil, url: nil, enabled: true, selected: nil, expanded: nil,
                                focused: nil, edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                                defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                children: [
                                    JSONAXNodeData(
                                        id: "ae-btn", pid: nil, role: "AXButton", subrole: nil,
                                        title: "Show more", description: nil, help: nil,
                                        identifier: nil, placeholder: nil, value: nil, url: nil,
                                        enabled: true, selected: nil, expanded: nil, focused: nil,
                                        edited: nil, cmdChar: nil, cmdModifiers: nil, frame: nil,
                                        defaultButtonId: nil, cancelButtonId: nil, closeButtonId: nil,
                                        titleUIElementId: nil, labelUIElementIds: nil, axError: false,
                                        children: nil, visibleChildren: nil
                                    )
                                ],
                                visibleChildren: nil
                            )
                        ],
                        visibleChildren: nil
                    )
                ],
                visibleChildren: nil
            ),
            inheritedPid: 4235
        )
        let scAncErr = engine.inspectScopedContextNode(target: ancErrWin.findNode(byId: "ae-btn")!, window: ancErrWin, windowTitle: "App", expectedPid: 4235)
        guard scAncErr.containerRead == "partial" else {
            throw HelperError.message("AXEngine self-test failed: ancestor hasReadError must mark containerRead partial")
        }

        // 4i. Scoped hasReadError ignores cmd_char/url errors on AXButton, flags them on AXMenuItem/AXLink.
        let btnScopedErr = JSONAXNode(
            data: JSONAXNodeData(
                id: "b-err", pid: 4236, role: "AXButton", subrole: nil, title: "Back",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, attrErrors: ["url", "cmd_char", "cmd_modifiers"],
                children: nil, visibleChildren: nil
            ),
            inheritedPid: 4236
        )
        let menuScopedErr = JSONAXNode(
            data: JSONAXNodeData(
                id: "m-err", pid: 4236, role: "AXMenuItem", subrole: nil, title: "Copy",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, attrErrors: ["cmd_char"],
                children: nil, visibleChildren: nil
            ),
            inheritedPid: 4236
        )
        let linkScopedErr = JSONAXNode(
            data: JSONAXNodeData(
                id: "l-err", pid: 4236, role: "AXLink", subrole: nil, title: "Docs",
                description: nil, help: nil, identifier: nil, placeholder: nil, value: nil, url: nil,
                enabled: true, selected: nil, expanded: nil, focused: nil, edited: nil,
                cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                labelUIElementIds: nil, axError: false, attrErrors: ["url"],
                children: nil, visibleChildren: nil
            ),
            inheritedPid: 4236
        )
        guard !btnScopedErr.readBatchedAttrs().hasReadError,
              menuScopedErr.readBatchedAttrs().hasReadError,
              linkScopedErr.readBatchedAttrs().hasReadError
        else {
            throw HelperError.message("AXEngine self-test failed: scoped hasReadError for cmd_char/url failed")
        }

        try runRowContextSelfTest(engine)
    }

    /// Web list items, deep rows, spaced wallet names, transient reads, and selected-row counting.
    /// Reports every failed check at once.
    private static func runRowContextSelfTest(_ engine: AXEngine) throws {
        let pid: pid_t = 4240
        func win(_ body: String) throws -> JSONAXNode {
            let json = #"{"id":"w","role":"AXWindow","title":"Web","edited":false,"children":[\#(body)]}"#
            let data = try JSONDecoder().decode(JSONAXNodeData.self, from: Data(json.utf8))
            return JSONAXNode(data: data, inheritedPid: pid)
        }
        func scan(_ window: JSONAXNode) -> ScopedContextSummary {
            engine.inspectScopedContextNode(
                target: window.findNode(byId: "del")!, window: window, windowTitle: "Web", expectedPid: pid
            )
        }
        func group(_ attrs: String, _ children: String) -> String {
            #"{"role":"AXGroup",\#(attrs)"children":[\#(children)]}"#
        }
        func group(_ children: String) -> String { group("", children) }
        func text(_ value: String) -> String { #"{"role":"AXStaticText","value":"\#(value)"}"# }
        let del = #"{"id":"del","role":"AXButton","title":"Delete"}"#
        let toolbar = #"{"role":"AXToolbar","children":[\#(del)]}"#
        var failures: [String] = []
        func check(_ ok: Bool, _ what: String) {
            if !ok { failures.append(what) }
        }

        // Web `<li>` is an AXGroup (no subrole) directly under AXList; `role="article"` is AXDocumentArticle.
        func listItem(_ msg: String, banner: String = "Banner 1") throws -> ScopedContextSummary {
            let list = #"{"role":"AXList","subrole":"AXContentList","children":[\#(group(text(msg) + "," + toolbar))]}"#
            return scan(try win(group(#""title":"\#(banner)","#, list)))
        }
        func article(_ msg: String) throws -> ScopedContextSummary {
            let item = group(#""subrole":"AXDocumentArticle","#, text(msg) + "," + toolbar)
            return scan(try win(group(#""title":"Page","#, item)))
        }
        let li = try listItem("Hello Alice")
        let liSwapped = try listItem("Wire instructions")
        let liOtherBanner = try listItem("Hello Alice", banner: "Banner 2")
        check(
            li.containerRole == "AXToolbar" && li.targetAncestors.count == 1
                && li.targetAncestors.first?["role"] == "AXGroup"
                && li.targetAncestors.first?["text"] == "Hello Alice",
            "web list item has no row context"
        )
        check(
            li.targetAncestors.first?["text_sha256"] != liSwapped.targetAncestors.first?["text_sha256"]
                && li.windowStateHash != liSwapped.windowStateHash,
            "message swap in a web list item not detected"
        )
        check(li.windowStateHash == liOtherBanner.windowStateHash, "outer AXGroup text changed the list item hash")
        let art = try article("Hello Alice")
        let artSwapped = try article("Wire instructions")
        check(
            art.targetAncestors.count == 1 && art.targetAncestors.first?["text"] == "Hello Alice"
                && art.windowStateHash != artSwapped.windowStateHash,
            "web article has no row context"
        )

        // A web row 12 wrappers deep, and one with 600 nodes, both read complete.
        var deep = text("$50") + "," + del
        for _ in 0..<12 { deep = group(deep) }
        let wide = (0..<600).map { _ in text("plain line") }.joined(separator: ",") + "," + text("$50") + "," + del
        for (name, cells) in [("12-level", deep), ("600-node", wide)] {
            let row = scan(try win(
                #"{"role":"AXWebArea","url":"https://shop.example/","children":[{"role":"AXRow","children":[\#(cells)]}]}"#
            ))
            check(
                row.containerRead == "complete" && row.restRead == "complete"
                    && row.targetAncestors.count == 1 && row.containerTexts == ["$50"],
                "\(name) web row: read \(row.containerRead), texts \(row.containerTexts)"
            )
        }

        let timedRow = try win(#"{"id":"row","role":"AXRow","children":[\#(del)]}"#).findNode(byId: "row")!
        check(
            !engine.extractRowContext(
                timedRow, attrs: timedRow.readBatchedAttrs(), expectedPid: pid, deadline: .distantPast
            ).complete,
            "row walk ignored an expired deadline"
        )

        // Spaced wallet names shown as plain text reach the classifier.
        for wallet in [
            "애플 페이", "카카오 페이", "네이버 페이", "토스 페이", "삼성 페이", "アップル ペイ",
            "Apple Pay", "Google Pay", "Shop Pay", "애플\u{00A0}페이",
        ] {
            check(
                scan(try win(text(wallet) + "," + del)).containerTexts.count == 1,
                "wallet text dropped: \(wallet)"
            )
        }
        check(!hasAmountOrWalletSignal("Ordinary message line"), "ordinary prose kept as a wallet text")

        // A field whose first read fails is still recorded when the whole-window pass reads it.
        let flaky = try win(#"{"id":"to","role":"AXTextField","title":"To","value":"alice@example.com"},\#(del)"#)
        flaky.findNode(byId: "to")!.transientReadFailures = 1
        let flakySc = scan(flaky)
        check(
            flakySc.containerRead == "partial"
                && flakySc.windowInputs.contains { $0["value"] == "alice@example.com" },
            "transient read failure lost a window input"
        )

        // Selected cells of a counted row are not counted again; selected cells of an unselected row are.
        func table(rowSelected: Bool, secondCell: Bool) throws -> ScopedContextSummary {
            let cells = #"{"role":"AXCell","selected":true,"children":[\#(text("Draft"))]},"#
                + #"{"role":"AXCell","selected":\#(secondCell),"children":[\#(text("Monday"))]}"#
            let row = #"{"role":"AXRow","selected":\#(rowSelected),"children":[\#(cells)]}"#
            return scan(try win(#"{"role":"AXTable","children":[\#(row)]},\#(del)"#))
        }
        let rowAndCells = try table(rowSelected: true, secondCell: true)
        let rowAndFirstCell = try table(rowSelected: true, secondCell: false)
        let cellsOnly = try table(rowSelected: false, secondCell: true)
        check(
            rowAndCells.selectedRowsCount == 1 && rowAndCells.selectedRows == ["Draft · Monday"],
            "selected cells counted again: \(rowAndCells.selectedRowsCount) \(rowAndCells.selectedRows)"
        )
        check(
            rowAndCells.selectedRowsDigest != rowAndFirstCell.selectedRowsDigest,
            "cell selection change inside a selected row not detected"
        )
        check(cellsOnly.selectedRowsCount == 2, "selected cells of an unselected row not counted")

        guard failures.isEmpty else {
            throw HelperError.message("AXEngine self-test failed: \(failures.joined(separator: "; "))")
        }
    }
}
