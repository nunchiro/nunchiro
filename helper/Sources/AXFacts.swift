import AppKit
import ApplicationServices
import CryptoKit
import Foundation

extension AXEngine {
    // MARK: - Witness Hashing, Window Context Summarization & Menu Policy

    /// Deterministic SHA-256 witness digest binding element metadata to its app, live window title,
    /// enclosing window/sheet field state hash, and optional resolved `Select` child witness.
    static func computeElementWitnessHash(
        bundleId: String,
        teamId: String,
        windowTitle: String,
        role: String,
        title: String,
        label: String,
        description: String,
        identifier: String,
        frameHash: String,
        isDefaultButton: Bool,
        windowStateHash: String = "",
        optionSpec: String = ""
    ) -> String {
        let spec = [
            "ax-witness-v2",
            HandsPolicy.asciiLower(bundleId),
            teamId,
            windowTitle,
            role,
            title,
            label,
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

    static func cleanDisplayText(_ raw: String, maxLen: Int = 200) -> String {
        var cleaned = ""
        cleaned.reserveCapacity(min(raw.count, maxLen))
        var lastWasSpace = true
        for scalar in raw.unicodeScalars {
            let v = scalar.value
            if v == 0x00AD || v == 0x034F || v == 0x061C || v == 0x180E
                || (0x200B...0x200F).contains(v)
                || (0x2028...0x202E).contains(v)
                || (0x2060...0x206F).contains(v)
                || (0xFE00...0xFE0F).contains(v)
                || v == 0xFEFF
                || (0xE0000...0xE007F).contains(v)
            {
                continue
            }
            if CharacterSet.controlCharacters.contains(scalar) || CharacterSet.whitespacesAndNewlines.contains(scalar) {
                if !lastWasSpace {
                    cleaned.append(" ")
                    lastWasSpace = true
                }
            } else {
                cleaned.unicodeScalars.append(scalar)
                lastWasSpace = false
            }
            if cleaned.count >= maxLen {
                break
            }
        }
        return cleaned.trimmingCharacters(in: .whitespaces)
    }

    static func normalizeForScan(_ raw: String) -> String {
        var stripped = ""
        stripped.reserveCapacity(raw.count)
        for scalar in raw.unicodeScalars {
            let v = scalar.value
            if v == 0x00AD || v == 0x034F || v == 0x061C || v == 0x180E
                || (0x200B...0x200F).contains(v)
                || (0x2028...0x202E).contains(v)
                || (0x2060...0x206F).contains(v)
                || (0xFE00...0xFE0F).contains(v)
                || v == 0xFEFF
                || (0xE0000...0xE007F).contains(v)
                || (0x0300...0x036F).contains(v)
            {
                continue
            }
            if (0xFF01...0xFF5E).contains(v), let ascii = UnicodeScalar(v - 0xFEE0) {
                stripped.unicodeScalars.append(ascii)
            } else if v == 0x3000 {
                stripped.append(" ")
            } else if v == 0xFFE5 {
                stripped.append("¥")
            } else if v == 0xFFE6 {
                stripped.append("₩")
            } else if v == 0xFFE1 {
                stripped.append("£")
            } else if v == 0xFFE0 {
                stripped.append("¢")
            } else {
                stripped.unicodeScalars.append(scalar)
            }
        }
        return stripped
            .lowercased()
            .folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
    }

    static func looksLikeLuhnCardNumber(_ raw: String) -> Bool {
        let digits = raw.filter { $0.isASCII && $0.isNumber }
        guard digits.count >= 13 && digits.count <= 19 else { return false }
        // Only treat values that are predominantly card-number formatting (digits, spaces, dashes).
        let allowed = raw.allSatisfy { ($0.isASCII && $0.isNumber) || $0 == " " || $0 == "-" }
        guard allowed else { return false }
        var sum = 0
        for (i, ch) in digits.reversed().enumerated() {
            guard var n = ch.wholeNumberValue else { return false }
            if i % 2 == 1 {
                n *= 2
                if n > 9 { n -= 9 }
            }
            sum += n
        }
        return sum % 10 == 0
    }

    static func hasPaymentFieldHint(_ raw: String) -> Bool {
        let norm = normalizeForScan(raw)
        if norm.isEmpty { return false }
        let tokens = [
            "cc-number", "cc-exp", "cc-csc", "cardnumber", "card_number",
            "card number", "securitycode", "security_code", "security code",
            "cvv", "cvc", "iban", "credit card", "debit card", "routing number",
            "bank account", "카드번호", "카드 번호", "カード番号",
        ]
        return tokens.contains { norm.contains($0) }
    }

    static func hasMoneyAmount(_ raw: String) -> Bool {
        let norm = normalizeForScan(raw)
        if norm.isEmpty { return false }
        let chars = Array(norm)
        let currencySymbols: Set<Character> = ["$", "€", "£", "¥", "₩", "₹", "¢"]
        for (i, ch) in chars.enumerated() {
            if currencySymbols.contains(ch) {
                let next = i + 1 < chars.count ? chars[i + 1] : nil
                let next2 = i + 2 < chars.count ? chars[i + 2] : nil
                let prev = i > 0 ? chars[i - 1] : nil
                let prev2 = i > 1 ? chars[i - 2] : nil
                let digitAfter = (next?.isASCII == true && next?.isNumber == true)
                    || (next?.isWhitespace == true && next2?.isASCII == true && next2?.isNumber == true)
                let digitBefore = (prev?.isASCII == true && prev?.isNumber == true)
                    || (prev?.isWhitespace == true && prev2?.isASCII == true && prev2?.isNumber == true)
                if digitAfter || digitBefore {
                    return true
                }
            }
            if ch == "원" || ch == "円" || ch == "元" {
                let backStart = max(0, i - 3)
                if i > 0 && chars[backStart..<i].contains(where: { $0.isASCII && $0.isNumber }) {
                    return true
                }
            }
        }
        if raw.lowercased().contains("zł") && norm.contains(where: { $0.isASCII && $0.isNumber }) {
            return true
        }
        let codes: Set<String> = [
            "usd", "eur", "gbp", "jpy", "krw", "cad", "aud", "chf", "cny", "inr",
            "pln", "sek", "nok", "dkk", "czk", "huf", "brl", "mxn", "hkd", "sgd",
            "nzd", "zar", "zl",
        ]
        var words: [String] = []
        var cur = ""
        for ch in chars {
            if ch.isASCII && (ch.isLetter || ch.isNumber) {
                cur.append(ch)
            } else if !cur.isEmpty {
                words.append(cur)
                cur = ""
            }
        }
        if !cur.isEmpty { words.append(cur) }
        if words.count >= 2 {
            for i in 0..<(words.count - 1) {
                let a = words[i]
                let b = words[i + 1]
                let aDigit = a.contains(where: { $0.isASCII && $0.isNumber })
                let bDigit = b.contains(where: { $0.isASCII && $0.isNumber })
                if (codes.contains(a) && bDigit) || (aDigit && codes.contains(b)) {
                    return true
                }
            }
        }
        return false
    }

    static func hasPayContextSignal(_ raw: String) -> Bool {
        if raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return false
        }
        if hasMoneyAmount(raw) || hasPaymentFieldHint(raw) {
            return true
        }
        let norm = normalizeForScan(raw)
        let cjkPay = [
            "결제", "구매", "주문", "송금", "이체", "후원", "총액", "합계", "청구", "충전", "구독",
            "支払い", "支払う", "購入", "注文", "送金", "振込", "決済", "合計", "課金", "購読", "チェックアウト",
            "结账", "結帳", "付款", "支付", "购买", "購買", "下单", "下單", "转账", "轉帳", "订阅", "訂閱",
        ]
        if cjkPay.contains(where: { norm.contains($0) }) {
            return true
        }
        var words: [String] = []
        var cur = ""
        for ch in norm {
            if ch.isASCII && (ch.isLetter || ch.isNumber) {
                cur.append(ch)
            } else if !cur.isEmpty {
                words.append(cur)
                cur = ""
            }
        }
        if !cur.isEmpty { words.append(cur) }
        let singleKeywords: Set<String> = [
            "total", "subtotal", "tax", "checkout", "pay", "paid", "payment", "payments", "billing",
            "buy", "buys", "buying", "bought",
            "purchase", "purchases", "purchased", "purchasing",
            "order", "orders", "ordered", "ordering",
            "subscribe", "subscribes", "subscribed", "subscribing", "subscription", "subscriptions",
            "donate", "donates", "donated", "donating", "donation", "donations",
            "transfer", "transfers", "transferred", "transferring",
            "charge", "charges", "book", "booking", "bookings", "wallet", "remit", "remittance",
            "cvv", "cvc", "iban", "kasse", "zahlung", "paiement", "facturation",
            "pago", "pagamento", "cobranca", "assinatura", "suscripcion",
        ]
        if words.contains(where: { singleKeywords.contains($0) }) {
            return true
        }
        if words.count >= 2 {
            for i in 0..<(words.count - 1) {
                let pair = (words[i], words[i + 1])
                if pair == ("check", "out")
                    || pair == ("apple", "pay")
                    || pair == ("google", "pay")
                    || pair == ("place", "order")
                    || pair == ("card", "number")
                    || pair == ("credit", "card")
                    || pair == ("debit", "card")
                {
                    return true
                }
            }
        }
        return false
    }

    /// Pure summarization of enclosing window/sheet nodes into bounded non-secure/non-payment
    /// `fields`, deterministic `windowStateHash`, `payContext`, and `truncated`.
    static func summarizeWindowContext(
        windowTitle: String,
        nodes: [WindowContextNode],
        maxFields: Int = 20,
        truncated: Bool = false
    ) -> WindowContextSummary {
        var payContext = hasPayContextSignal(windowTitle)
        var fields: [[String: String]] = []
        var digestEntries: [String] = []
        var staticCount = 0

        for node in nodes {
            let lowRole = HandsPolicy.asciiLower(node.role)
            let lowSub = HandsPolicy.asciiLower(node.subrole)
            if node.isSecure
                || Self.secureRoleTokens.contains(lowRole)
                || Self.secureRoleTokens.contains(lowSub)
            {
                continue
            }

            let keyLabel = cleanDisplayText(
                !node.label.isEmpty ? node.label
                    : (!node.title.isEmpty ? node.title
                        : (!node.description.isEmpty ? node.description : node.identifier)),
                maxLen: 200
            )
            let metaPayHint = [node.title, node.label, node.description, node.identifier]
                .contains(where: { hasPaymentFieldHint($0) })
            let valueLuhn = node.value.map { looksLikeLuhnCardNumber($0) } ?? false
            let isPaymentField = metaPayHint || valueLuhn

            if isPaymentField {
                payContext = true
                // Never include payment field values in fields or plaintext state.
                continue
            }

            if !payContext {
                if [node.title, node.label, node.description, node.identifier]
                    .contains(where: { hasPayContextSignal($0) })
                {
                    payContext = true
                } else if let v = node.value, hasPayContextSignal(v) {
                    payContext = true
                }
            }

            if Self.valueFieldRoles.contains(node.role) {
                let cleanVal = cleanDisplayText(node.value ?? "", maxLen: 200)
                let key = !node.identifier.isEmpty ? node.identifier : keyLabel
                let valDigest = sha256Hex(node.value ?? "")
                digestEntries.append("\(node.role)\u{1f}\(key)\u{1f}\(valDigest)")
                if fields.count < maxFields && (!cleanVal.isEmpty || !keyLabel.isEmpty) {
                    if !cleanVal.isEmpty {
                        fields.append([
                            "label": keyLabel.isEmpty ? node.role : keyLabel,
                            "value": cleanVal,
                        ])
                    }
                }
            } else if Self.staticTextRoles.contains(node.role), staticCount < 100 {
                staticCount += 1
                let text = node.value ?? (!node.title.isEmpty ? node.title : node.description)
                let key = !node.identifier.isEmpty ? node.identifier : keyLabel
                let valDigest = sha256Hex(text)
                digestEntries.append("\(node.role)\u{1f}\(key)\u{1f}\(valDigest)")
            }
        }

        let stateSpec = (["ax-window-state-v1", windowTitle, truncated ? "1" : "0"] + digestEntries)
            .joined(separator: "\0")
        return WindowContextSummary(
            fields: fields,
            windowStateHash: sha256Hex(stateSpec),
            payContext: payContext,
            truncated: truncated
        )
    }

    /// Merges an `AXSheet` context with its parent window behind it so `payContext` and `truncated`
    /// from the parent window are never hidden behind a confirmation sheet.
    static func mergeSheetAndParentContext(
        sheet: WindowContextSummary,
        parent: WindowContextSummary
    ) -> WindowContextSummary {
        let combinedPay = sheet.payContext || parent.payContext
        let combinedTrunc = sheet.truncated || parent.truncated
        let combinedSpec = [
            "ax-sheet-parent-v1",
            sheet.windowStateHash,
            parent.windowStateHash,
            combinedPay ? "1" : "0",
            combinedTrunc ? "1" : "0",
        ].joined(separator: "\0")
        let mergedFields = Array((sheet.fields + parent.fields).prefix(20))
        return WindowContextSummary(
            fields: mergedFields,
            windowStateHash: sha256Hex(combinedSpec),
            payContext: combinedPay,
            truncated: combinedTrunc
        )
    }

    private static let localizedServicesTitles: Set<String> = [
        "services",
        "서비스",
        "サービス",
        "服务",
        "服務",
        "servicios",
        "serviços",
        "servicos",
        "dienste",
        "servizi",
        "voorzieningen",
        "службы",
        "usługi",
        "uslugi",
        "servisler",
        "tjänster",
        "tjanster",
        "tjenester",
        "palvelut",
        "služby",
        "sluzby",
        "szolgáltatások",
        "الخدمات",
        "שירותים",
        "บริการ",
        "dịch vụ",
        "сервіси",
        "послуги",
        "serveis",
        "υπηρεσίες",
        "servicii",
        "usluge",
        "layanan",
        "perkhidmatan",
        "सेवाएँ",
        "सेवाएं",
    ]

    static func isLocalizedServicesTitle(_ raw: String) -> Bool {
        let normalized = raw
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
        guard !normalized.isEmpty else { return false }
        if localizedServicesTitles.contains(normalized) {
            return true
        }
        let folded = normalized.folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
        return localizedServicesTitles.contains(folded)
    }

    /// Validates a menu path against forbidden system menus (Apple menu at depth 0, Services at any depth
    /// across macOS locales).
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
        if depth == 0 && index == 0 {
            return true
        }
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let lowered = HandsPolicy.asciiLower(trimmed)
        if depth == 0 && (lowered.isEmpty || lowered == "apple" || trimmed == "\u{f8ff}") {
            return true
        }
        if isLocalizedServicesTitle(trimmed) {
            return true
        }
        if let st = submenuTitle, isLocalizedServicesTitle(st) {
            return true
        }
        for token in [subrole, identifier, submenuIdentifier].compactMap({ $0 }) {
            let low = HandsPolicy.asciiLower(token)
            if low.contains("services") || low.contains("_nsservices") {
                return true
            }
        }
        // Structural fail-closed guard: inside macOS's standard App menu (menu bar index 1),
        // the Services submenu has a submenu child and no command-key shortcut in every locale.
        if depth == 1 && inAppMenu && hasSubmenu {
            let cmd = (cmdChar ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if cmd.isEmpty {
                return true
            }
        }
        return false
    }

    // MARK: - Window Context Inspection & Witness Construction

    /// Bounded read-only walk of an enclosing window or sheet `AXNode` subtree (strictly matching
    /// PID and skipping `AXSecureTextField` / password / payment fields) to gather `fields`,
    /// `window_state_hash`, and `pay_context`.
    func inspectWindowContextNode(
        root: any AXNode,
        windowTitle: String,
        expectedPid: pid_t
    ) -> WindowContextSummary {
        var nodes: [WindowContextNode] = []
        var visited = 0
        var truncated = false
        let maxNodes = 400
        let maxChildrenPerNode = 128

        func readStringTracked(_ node: any AXNode, _ attr: String) -> String {
            let (raw, status) = node.stringAttributeWithStatus(attr)
            if status == .error {
                truncated = true
            }
            return raw ?? ""
        }

        func walk(_ node: any AXNode, depth: Int) {
            if depth > maxTreeDepth {
                truncated = true
                return
            }
            if visited >= maxNodes {
                truncated = true
                return
            }
            guard node.belongsToPid(expectedPid) else {
                truncated = true
                return
            }
            visited += 1
            if isSingleSecureNode(node) {
                return
            }
            let role = readStringTracked(node, kAXRoleAttribute)
            let subrole = readStringTracked(node, kAXSubroleAttribute)
            let rawTitle = readStringTracked(node, kAXTitleAttribute)
            let description = readStringTracked(node, kAXDescriptionAttribute)
            let help = readStringTracked(node, kAXHelpAttribute)
            let identifier = readStringTracked(node, kAXIdentifierAttribute)
            let title = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : identifier)
            let label = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : (!help.isEmpty ? help : identifier))

            let metaPaymentHint = [title, label, description, identifier]
                .contains(where: { Self.hasPaymentFieldHint($0) })
            let shouldReadValue = !metaPaymentHint
                && (Self.valueFieldRoles.contains(role) || Self.staticTextRoles.contains(role))
            let val: String?
            if shouldReadValue {
                let (displayVal, valStatus) = node.displayValueWithStatus(role: role)
                if valStatus == .error {
                    truncated = true
                }
                val = displayVal
            } else {
                val = nil
            }

            nodes.append(WindowContextNode(
                role: role,
                subrole: subrole,
                title: title,
                label: label,
                description: description,
                identifier: identifier,
                value: val,
                isSecure: false
            ))

            let (children, childStatus) = node.childrenWithStatus()
            if childStatus == .error {
                truncated = true
            }
            if children.count > maxChildrenPerNode {
                truncated = true
            }
            for child in children.prefix(maxChildrenPerNode) {
                if visited >= maxNodes {
                    truncated = true
                    break
                }
                walk(child, depth: depth + 1)
            }
        }

        walk(root, depth: 0)
        return Self.summarizeWindowContext(
            windowTitle: windowTitle,
            nodes: nodes,
            truncated: truncated
        )
    }

    func inspectWindowContext(
        root: AXUIElement,
        windowTitle: String,
        expectedPid: pid_t
    ) -> WindowContextSummary {
        inspectWindowContextNode(
            root: RealAXNode(element: root, timeoutSeconds: axTimeoutSeconds),
            windowTitle: windowTitle,
            expectedPid: expectedPid
        )
    }

    func computeWitness(
        for node: any AXNode,
        defaultButtons: [any AXNode] = []
    ) -> ElementWitness {
        let role = node.stringAttribute(kAXRoleAttribute) ?? ""
        let identifier = node.stringAttribute(kAXIdentifierAttribute) ?? ""
        let rawTitle = node.stringAttribute(kAXTitleAttribute) ?? ""
        let description = node.stringAttribute(kAXDescriptionAttribute) ?? ""
        let help = node.stringAttribute(kAXHelpAttribute) ?? ""
        let title = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : identifier)
        let label = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : (!help.isEmpty ? help : identifier))
        let matchesDefault = defaultButtons.contains { node.isEqualNode($0) }
        let isDefault = Self.isDefaultButtonMatch(
            role: role,
            isWindowDefault: matchesDefault,
            isSheetDefault: false
        )
        return ElementWitness(
            role: role,
            title: title,
            label: label,
            description: description,
            identifier: identifier,
            frameHash: Self.frameHash(for: node.frame()),
            isDefaultButton: isDefault
        )
    }

    func computeWitness(
        for element: AXUIElement,
        defaultButtons: [AXUIElement] = []
    ) -> ElementWitness {
        computeWitness(
            for: RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds),
            defaultButtons: defaultButtons.map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) }
        )
    }

    func inspectPayload(
        proc: VerifiedTargetProcess,
        stored: StoredSnapshot,
        item: IndexedElement,
        liveWindowTitle: String,
        windowCtx: WindowContextSummary,
        optionWitness: ElementWitness? = nil
    ) -> [String: Any] {
        let optSpec = optionWitness?.optionSpecString() ?? ""
        let wh = item.witness.witnessHash(
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: liveWindowTitle,
            windowStateHash: windowCtx.windowStateHash,
            optionSpec: optSpec
        )
        var payload: [String: Any] = [
            "inspect": true,
            "bundle_id": proc.bundleId,
            "team_id": proc.teamId,
            "app_name": proc.localizedName,
            "window_title": liveWindowTitle,
            "snapshot_id": stored.snapshotId,
            "index": Int(item.index),
            "role": item.witness.role,
            "title": item.witness.title,
            "label": item.witness.label,
            "description": item.witness.description,
            "identifier": item.witness.identifier,
            "frame_hash": item.witness.frameHash,
            "is_default_button": item.witness.isDefaultButton,
            "fields": windowCtx.fields,
            "window_state_hash": windowCtx.windowStateHash,
            "pay_context": windowCtx.payContext,
            "truncated": windowCtx.truncated,
            "witness_hash": wh,
        ]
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
        // 1. Pure menu policy and Luhn checks (always deterministic, zero Accessibility calls).
        do {
            try validateMenuPath(["Apple", "System Settings..."])
            throw HelperError.message("AXEngine self-test failed: Apple menu must be refused")
        } catch HelperError.message(let msg) where msg.contains("Apple system menu") {
            // expected
        }
        do {
            try validateMenuPath(["Notes", "서비스", "Open"])
            throw HelperError.message("AXEngine self-test failed: localized Services menu must be refused")
        } catch HelperError.message(let msg) where msg.contains("Services submenu") {
            // expected
        }
        try validateMenuPath(["File", "New Window"])
        guard isForbiddenMenuChild(
            depth: 1,
            index: 2,
            title: "OtherLocaleServices",
            subrole: nil,
            identifier: nil,
            inAppMenu: true,
            hasSubmenu: true,
            cmdChar: nil
        ) else {
            throw HelperError.message("AXEngine self-test failed: structural App-menu Services guard did not fire")
        }
        guard looksLikeLuhnCardNumber("1234 5678 1234 5670") else {
            throw HelperError.message("AXEngine self-test failed: Luhn test vector must pass")
        }
        guard !looksLikeLuhnCardNumber("1234 5678 1234 5671") else {
            throw HelperError.message("AXEngine self-test failed: invalid Luhn vector must fail")
        }

        // 2. JSON AXNode fixture tests.
        guard let fixturesDir = resolveFixturesDirectory(explicitPath: explicitDir) else {
            throw HelperError.message(
                "AXEngine self-test failed: helper/Fixtures directory not found (pass --fixtures <dir> or run from repo root)"
            )
        }

        let engine = AXEngine.shared

        // 2a. Finder-like multi-node fixture: interactive indexing, secure-field exclusion,
        //     cross-PID isolation, and deterministic witness hashing.
        let finderFixture = try loadFixture(named: "finder-window.json", from: fixturesDir)
        let finderRoot = JSONAXNode(data: finderFixture.root, inheritedPid: finderFixture.pid)
        let finderWalk = engine.walkSnapshotNodes(
            root: finderRoot,
            expectedPid: finderFixture.pid,
            bundleId: finderFixture.bundleId,
            teamId: finderFixture.teamId,
            windowTitle: finderFixture.windowTitle,
            includeTree: true
        )
        let finderTitles = finderWalk.elementsJson.compactMap { $0["title"] as? String }
        guard finderWalk.elementsJson.count == 7 else {
            throw HelperError.message(
                "AXEngine self-test failed: finder fixture expected 7 indexed elements, got \(finderWalk.elementsJson.count): \(finderTitles)"
            )
        }
        guard finderTitles.contains("Compress"),
              finderTitles.contains("Report.pdf"),
              finderTitles.contains("Search") else {
            throw HelperError.message("AXEngine self-test failed: finder fixture missing expected interactive controls")
        }
        guard !finderTitles.contains("Remote Spy Button"),
              !finderTitles.contains("Vault Passcode"),
              !finderTitles.contains("Subrole Passcode"),
              !finderTitles.contains("Secret Row"),
              !finderTitles.contains("Row Password") else {
            throw HelperError.message("AXEngine self-test failed: finder fixture indexed forbidden cross-PID, secure, or secure-container node")
        }
        guard finderWalk.treeNode != nil else {
            throw HelperError.message("AXEngine self-test failed: finder fixture did not produce tree output")
        }
        // Determinism check: identical walk yields identical witness hashes.
        let finderWalk2 = engine.walkSnapshotNodes(
            root: finderRoot,
            expectedPid: finderFixture.pid,
            bundleId: finderFixture.bundleId,
            teamId: finderFixture.teamId,
            windowTitle: finderFixture.windowTitle,
            includeTree: false
        )
        let hashes1 = finderWalk.elementsJson.compactMap { $0["witness_hash"] as? String }
        let hashes2 = finderWalk2.elementsJson.compactMap { $0["witness_hash"] as? String }
        guard hashes1.count == 7 && hashes1 == hashes2 else {
            throw HelperError.message("AXEngine self-test failed: finder fixture witness hashes are not deterministic")
        }
        // Cross-PID node in the window causes `inspectWindowContextNode` to mark `truncated = true`,
        // while keeping `payContext = false` and never exposing secure field values.
        let finderCtx = engine.inspectWindowContextNode(
            root: finderRoot,
            windowTitle: finderFixture.windowTitle,
            expectedPid: finderFixture.pid
        )
        guard !finderCtx.payContext else {
            throw HelperError.message("AXEngine self-test failed: finder fixture must not set payContext")
        }
        guard finderCtx.truncated else {
            throw HelperError.message("AXEngine self-test failed: finder fixture cross-PID node must mark truncated")
        }
        let finderFieldValues = finderCtx.fields.compactMap { $0["value"] }
        guard !finderFieldValues.contains(where: {
            $0.contains("fixture-secret-sentinel")
                || $0.contains("subrole-secret-sentinel")
                || $0.contains("row-secret-sentinel")
        }) else {
            throw HelperError.message("AXEngine self-test failed: secure field value leaked into finder fields")
        }

        // 2b. Checkout-like fixture with AXSheet, payment field redaction, and default-button tracking.
        let checkoutFixture = try loadFixture(named: "checkout-window.json", from: fixturesDir)
        let checkoutRoot = JSONAXNode(data: checkoutFixture.root, inheritedPid: checkoutFixture.pid)
        let checkoutWalk = engine.walkSnapshotNodes(
            root: checkoutRoot,
            expectedPid: checkoutFixture.pid,
            bundleId: checkoutFixture.bundleId,
            teamId: checkoutFixture.teamId,
            windowTitle: checkoutFixture.windowTitle,
            includeTree: false
        )
        guard let payBtn = checkoutWalk.elementsJson.first(where: { ($0["title"] as? String) == "Pay $49.99" }),
              payBtn["is_default_button"] as? Bool == true else {
            throw HelperError.message("AXEngine self-test failed: checkout fixture Pay button must be marked is_default_button")
        }
        guard !checkoutWalk.elementsJson.contains(where: { ($0["identifier"] as? String) == "cvv-secure" }) else {
            throw HelperError.message("AXEngine self-test failed: checkout secure CVV field must not be indexed")
        }
        guard let sheetNode = checkoutRoot.findNode(byId: "confirm-sheet") else {
            throw HelperError.message("AXEngine self-test failed: checkout fixture missing confirm-sheet node")
        }
        let sheetCtx = engine.inspectWindowContextNode(
            root: sheetNode,
            windowTitle: checkoutFixture.windowTitle,
            expectedPid: checkoutFixture.pid
        )
        let parentCtx = engine.inspectWindowContextNode(
            root: checkoutRoot,
            windowTitle: checkoutFixture.windowTitle,
            expectedPid: checkoutFixture.pid
        )
        let mergedCtx = mergeSheetAndParentContext(sheet: sheetCtx, parent: parentCtx)
        guard mergedCtx.payContext else {
            throw HelperError.message("AXEngine self-test failed: checkout fixture must detect payContext")
        }
        guard !mergedCtx.truncated else {
            throw HelperError.message("AXEngine self-test failed: clean checkout fixture must not be truncated")
        }
        let checkoutValues = mergedCtx.fields.compactMap { $0["value"] }
        guard checkoutValues.contains("Standard Shipping") else {
            throw HelperError.message("AXEngine self-test failed: checkout non-payment field missing from summary")
        }
        guard !checkoutValues.contains(where: { $0.contains("1234 5678") || $0.contains("999") }) else {
            throw HelperError.message("AXEngine self-test failed: payment card or CVV value leaked into checkout fields")
        }
        let hashA = computeElementWitnessHash(
            bundleId: checkoutFixture.bundleId,
            teamId: checkoutFixture.teamId,
            windowTitle: checkoutFixture.windowTitle,
            role: "AXButton",
            title: "Pay $49.99",
            label: "Pay $49.99",
            description: "",
            identifier: "pay-submit",
            frameHash: payBtn["frame_hash"] as? String ?? "none",
            isDefaultButton: true,
            windowStateHash: mergedCtx.windowStateHash
        )
        let hashB = computeElementWitnessHash(
            bundleId: checkoutFixture.bundleId,
            teamId: checkoutFixture.teamId,
            windowTitle: checkoutFixture.windowTitle + " (changed)",
            role: "AXButton",
            title: "Pay $49.99",
            label: "Pay $49.99",
            description: "",
            identifier: "pay-submit",
            frameHash: payBtn["frame_hash"] as? String ?? "none",
            isDefaultButton: true,
            windowStateHash: mergedCtx.windowStateHash
        )
        guard hashA != hashB else {
            throw HelperError.message("AXEngine self-test failed: witness hash must bind window title")
        }

        // 2c. Clean window with a single `ax_error` child: must mark `truncated = true` solely due to AX read error.
        let axErrorFixture = try loadFixture(named: "ax-error-window.json", from: fixturesDir)
        let axErrorRoot = JSONAXNode(data: axErrorFixture.root, inheritedPid: axErrorFixture.pid)
        let axErrorCtx = engine.inspectWindowContextNode(
            root: axErrorRoot,
            windowTitle: axErrorFixture.windowTitle,
            expectedPid: axErrorFixture.pid
        )
        guard axErrorCtx.truncated else {
            throw HelperError.message("AXEngine self-test failed: ax_error fixture node must mark truncated = true")
        }
    }
}
