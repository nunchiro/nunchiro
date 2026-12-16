import AppKit
import ApplicationServices
import CoreGraphics
import CryptoKit
import Foundation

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

    /// Kept in Swift so raw payment card numbers NEVER leave the helper process.
    static func looksLikeLuhnCardNumber(_ raw: String) -> Bool {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let digits = trimmed.filter { $0.isASCII && $0.isNumber }
        guard digits.count >= 13 && digits.count <= 19 else { return false }
        let allowed = trimmed.allSatisfy { ($0.isASCII && $0.isNumber) || $0 == " " || $0 == "-" }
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

    /// Replaces standalone or embedded Luhn-valid 13-19 digit card numbers with `[card number]`.
    static func redactLuhnCardNumbers(_ raw: String) -> String {
        if looksLikeLuhnCardNumber(raw) {
            return "[card number]"
        }
        let chars = Array(raw)
        var out = ""
        out.reserveCapacity(raw.count)
        var i = 0
        while i < chars.count {
            if chars[i].isASCII && chars[i].isNumber {
                var j = i
                var digitCount = 0
                while j < chars.count {
                    let c = chars[j]
                    if c.isASCII && c.isNumber {
                        digitCount += 1
                        j += 1
                    } else if (c == " " || c == "-") && j + 1 < chars.count && chars[j + 1].isASCII && chars[j + 1].isNumber {
                        j += 1
                    } else {
                        break
                    }
                }
                let candidate = String(chars[i..<j])
                if digitCount >= 13 && digitCount <= 19 && looksLikeLuhnCardNumber(candidate) {
                    out.append("[card number]")
                } else {
                    out.append(candidate)
                }
                i = j
            } else {
                out.append(chars[i])
                i += 1
            }
        }
        return out
    }

    /// Screen-lock and console-session facts from `CGSessionCopyCurrentDictionary()` (fail-closed on nil/off-console).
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
        let rawLocked = dict["CGSSessionScreenIsLocked"]
        let locked: Bool
        if let b = rawLocked as? Bool {
            locked = b
        } else if let n = rawLocked as? NSNumber {
            locked = n.boolValue
        } else {
            locked = false
        }
        return (onConsole: true, screenLocked: locked)
    }

    static func originKey(from urlString: String) -> String? {
        guard let url = URL(string: urlString),
              let scheme = url.scheme?.lowercased(),
              scheme == "https" || scheme == "http",
              let host = url.host?.lowercased(), !host.isEmpty else {
            return nil
        }
        if let port = url.port {
            return "\(scheme)://\(host):\(port)"
        }
        return "\(scheme)://\(host)"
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

    private func resolveContainerAndOrigins(
        target: any AXNode,
        window: any AXNode,
        expectedPid: pid_t
    ) -> (
        container: any AXNode,
        containerPath: [[String: String]],
        originOuter: String,
        originInner: String,
        inWebContent: Bool
    ) {
        // Walk upward from target to window collecting ancestry (max 48 raw hops).
        var chainFromTarget: [(node: any AXNode, attrs: BatchedNodeAttrs)] = []
        var cur: (any AXNode)? = target
        for _ in 0..<maxTreeDepth {
            guard let n = cur, n.belongsToPid(expectedPid) else { break }
            let attrs = n.readBatchedAttrs()
            chainFromTarget.append((n, attrs))
            if n.isEqualNode(window) { break }
            cur = n.parentNode()
        }
        if chainFromTarget.last.map({ !$0.node.isEqualNode(window) }) ?? true {
            chainFromTarget.append((window, window.readBatchedAttrs()))
        }

        // Collect inner (nearest) and outer (outermost) AXWebArea URLs.
        var originInner = ""
        var originOuter = ""
        var inWebContent = false
        for item in chainFromTarget {
            if item.attrs.role.value == "AXWebArea" {
                inWebContent = true
                let urlStr = item.attrs.url.value ?? ""
                if !urlStr.isEmpty {
                    if originInner.isEmpty { originInner = urlStr }
                    originOuter = urlStr
                }
            }
        }

        // Choose nearest semantic container (skipping the target itself if it is a control).
        var chosenIdx = chainFromTarget.count - 1
        var outermostWebIdx: Int?
        for (idx, item) in chainFromTarget.enumerated() {
            let role = item.attrs.role.value ?? ""
            let subrole = item.attrs.subrole.value ?? ""
            if role == "AXWebArea" {
                outermostWebIdx = idx
            }
            if idx == 0 && !item.node.isEqualNode(window) { continue }
            if role == "AXSheet" {
                chosenIdx = idx
                break
            }
            if role == "AXWindow" && (subrole == "AXDialog" || subrole == "AXSystemDialog") {
                chosenIdx = idx
                break
            }
            if subrole == "AXApplicationDialog"
                || subrole == "AXApplicationAlertDialog"
                || subrole == "AXLandmarkForm"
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
        if chosenIdx == chainFromTarget.count - 1, let webIdx = outermostWebIdx {
            chosenIdx = webIdx
        }

        // Build path from window down to chosen container.
        var path: [[String: String]] = []
        for idx in stride(from: chainFromTarget.count - 1, through: chosenIdx, by: -1) {
            let a = chainFromTarget[idx].attrs
            path.append([
                "role": a.role.value ?? "",
                "identifier": Self.cleanDisplayText(a.identifier.value ?? "", maxLen: 120),
            ])
        }
        return (
            container: chainFromTarget[chosenIdx].node,
            containerPath: path,
            originOuter: originOuter,
            originInner: originInner,
            inWebContent: inWebContent
        )
    }

    /// Two-pass scoped context scan producing pure v3 facts (no word-list decisions in Swift).
    /// - Pass A walks the target's semantic container (1,500 nodes, depth 48, 400 ms); ANY unread
    ///   node inside the container marks `containerRead = "partial"`.
    /// - Pass B walks the rest of the window for payment fields (including nested `AXWebArea`s)
    ///   plus whole-window inputs & selected rows (4,000 nodes, depth 48, 400 ms); outside sibling
    ///   errors are tolerated up to `maxOutsideSiblingErrors` (16).
    func inspectScopedContextNode(
        target: any AXNode,
        window: any AXNode,
        windowTitle: String,
        expectedPid: pid_t
    ) -> ScopedContextSummary {
        let resolved = resolveContainerAndOrigins(target: target, window: window, expectedPid: expectedPid)
        let containerNode = resolved.container
        let containerAttrs = containerNode.readBatchedAttrs()
        let containerRole = containerAttrs.role.value ?? ""
        let containerSubrole = containerAttrs.subrole.value ?? ""
        let containerTitle = Self.cleanDisplayText(
            containerAttrs.title.value ?? containerAttrs.description.value ?? "",
            maxLen: 200
        )
        let windowEdited = window.isEdited()

        // Resolve default button label inside container (if any).
        var containerDefaultButton = ""
        if let defBtn = containerNode.defaultButton(), defBtn.belongsToPid(expectedPid) {
            let da = defBtn.readBatchedAttrs()
            let lbl = da.title.value ?? da.description.value ?? da.identifier.value ?? ""
            containerDefaultButton = Self.cleanDisplayText(lbl, maxLen: 200)
        }

        // --- Pass A: Container ---
        var containerRead = containerAttrs.hasReadError ? "partial" : "complete"
        var containerVisited = 0
        let containerDeadline = Date().addingTimeInterval(maxContainerSeconds)
        var containerButtons: [String] = []
        var containerFieldHints: [FieldHintFact] = []
        var containerTexts: [String] = []
        var containerEditableValues: [[String: String]] = []
        var fields: [[String: String]] = []
        var windowInputs: [[String: String]] = []
        var selectedRows: [String] = []

        func walkContainer(_ node: any AXNode, rawDepth: Int) {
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
            let role = attrs.role.value ?? ""
            let rawTitle = attrs.title.value ?? ""
            let desc = attrs.description.value ?? ""
            let help = attrs.help.value ?? ""
            let ident = attrs.identifier.value ?? ""
            let placeholder = Self.cleanDisplayText(attrs.placeholder.value ?? "", maxLen: 200)
            let linked = node.linkedLabelText(expectedPid: expectedPid) ?? ""
            let keyLabel = Self.cleanDisplayText(
                !rawTitle.isEmpty ? rawTitle
                    : (!desc.isEmpty ? desc
                        : (!linked.isEmpty ? linked : (!help.isEmpty ? help : ident))),
                maxLen: 200
            )

            if Self.isSecureAttrs(attrs) {
                let filled = node.secureFieldIsFilled()
                containerFieldHints.append(FieldHintFact(
                    label: keyLabel,
                    id: Self.cleanDisplayText(ident, maxLen: 120),
                    placeholder: placeholder,
                    luhn: false,
                    secure: true
                ))
                let entry: [String: String] = [
                    "role": role,
                    "label": keyLabel,
                    "id": Self.cleanDisplayText(ident, maxLen: 120),
                    "value": filled ? "filled" : "empty",
                ]
                containerEditableValues.append(entry)
                if windowInputs.count < 40 { windowInputs.append(entry) }
                return
            }

            if role == "AXButton" || role == "AXDefaultButton" || role == "AXMenuButton" {
                if !keyLabel.isEmpty && containerButtons.count < 80 {
                    containerButtons.append(keyLabel)
                }
                if !keyLabel.isEmpty && containerTexts.count < 120 {
                    containerTexts.append(Self.redactLuhnCardNumbers(keyLabel))
                }
            } else if Self.staticTextRoles.contains(role) {
                let (valRaw, valSt) = node.displayValueWithStatus(role: role, maxLen: 200)
                if valSt == .error { containerRead = "partial" }
                let text = Self.cleanDisplayText((valRaw?.isEmpty == false) ? valRaw! : rawTitle, maxLen: 200)
                if !text.isEmpty && containerTexts.count < 120 {
                    containerTexts.append(Self.redactLuhnCardNumbers(text))
                }
            } else if Self.valueFieldRoles.contains(role) {
                let (valRaw, valSt) = node.displayValueWithStatus(role: role, maxLen: 500)
                if valSt == .error { containerRead = "partial" }
                let isLuhn = valRaw.map { Self.looksLikeLuhnCardNumber($0) } ?? false
                containerFieldHints.append(FieldHintFact(
                    label: keyLabel,
                    id: Self.cleanDisplayText(ident, maxLen: 120),
                    placeholder: placeholder,
                    luhn: isLuhn,
                    secure: false
                ))
                let safeVal = isLuhn ? "[card number]" : Self.redactLuhnCardNumbers(Self.cleanDisplayText(valRaw ?? "", maxLen: 200))
                let entry: [String: String] = [
                    "role": role,
                    "label": keyLabel,
                    "id": Self.cleanDisplayText(ident, maxLen: 120),
                    "value": safeVal,
                ]
                containerEditableValues.append(entry)
                if windowInputs.count < 40 { windowInputs.append(entry) }
                if !isLuhn && !safeVal.isEmpty && fields.count < 20 {
                    fields.append(["label": keyLabel.isEmpty ? role : keyLabel, "value": safeVal])
                }
            }

            if matchesSelectedRow(role: role, attrs: attrs), !keyLabel.isEmpty, selectedRows.count < 40 {
                selectedRows.append(keyLabel)
            }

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
                walkContainer(child, rawDepth: rawDepth + 1)
            }
        }

        walkContainer(containerNode, rawDepth: 0)

        // --- Pass B: Rest of Window (payment fields + whole-window inputs & selected rows) ---
        var restRead = "complete"
        var restFieldHints: [FieldHintFact] = []
        if !containerNode.isEqualNode(window) {
            var restVisited = 0
            var outsideErrors = 0
            let restDeadline = Date().addingTimeInterval(maxRestSeconds)

            func walkRest(_ node: any AXNode, rawDepth: Int) {
                if node.isEqualNode(containerNode) {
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
                    outsideErrors += 1
                    if outsideErrors > maxOutsideSiblingErrors {
                        restRead = "partial"
                    }
                    return
                }
                let role = attrs.role.value ?? ""
                let rawTitle = attrs.title.value ?? ""
                let desc = attrs.description.value ?? ""
                let ident = attrs.identifier.value ?? ""
                let placeholder = Self.cleanDisplayText(attrs.placeholder.value ?? "", maxLen: 200)
                let linked = node.linkedLabelText(expectedPid: expectedPid) ?? ""
                let keyLabel = Self.cleanDisplayText(
                    !rawTitle.isEmpty ? rawTitle : (!desc.isEmpty ? desc : (!linked.isEmpty ? linked : ident)),
                    maxLen: 200
                )

                if Self.isSecureAttrs(attrs) {
                    let filled = node.secureFieldIsFilled()
                    restFieldHints.append(FieldHintFact(
                        label: keyLabel,
                        id: Self.cleanDisplayText(ident, maxLen: 120),
                        placeholder: placeholder,
                        luhn: false,
                        secure: true
                    ))
                    if windowInputs.count < 40 {
                        windowInputs.append([
                            "role": role,
                            "label": keyLabel,
                            "id": Self.cleanDisplayText(ident, maxLen: 120),
                            "value": filled ? "filled" : "empty",
                        ])
                    }
                    return
                }

                if Self.valueFieldRoles.contains(role) {
                    let (valRaw, valSt) = node.displayValueWithStatus(role: role, maxLen: 500)
                    if valSt == .error {
                        outsideErrors += 1
                        if outsideErrors > maxOutsideSiblingErrors { restRead = "partial" }
                    }
                    let isLuhn = valRaw.map { Self.looksLikeLuhnCardNumber($0) } ?? false
                    restFieldHints.append(FieldHintFact(
                        label: keyLabel,
                        id: Self.cleanDisplayText(ident, maxLen: 120),
                        placeholder: placeholder,
                        luhn: isLuhn,
                        secure: false
                    ))
                    if windowInputs.count < 40 {
                        let safeVal = isLuhn ? "[card number]" : Self.redactLuhnCardNumbers(Self.cleanDisplayText(valRaw ?? "", maxLen: 200))
                        windowInputs.append([
                            "role": role,
                            "label": keyLabel,
                            "id": Self.cleanDisplayText(ident, maxLen: 120),
                            "value": safeVal,
                        ])
                    }
                } else if matchesSelectedRow(role: role, attrs: attrs), !keyLabel.isEmpty, selectedRows.count < 40 {
                    selectedRows.append(keyLabel)
                }

                let (children, childStatus) = node.childrenWithStatus()
                if childStatus == .error {
                    outsideErrors += 1
                    if outsideErrors > maxOutsideSiblingErrors {
                        restRead = "partial"
                    }
                    return
                }
                for child in children {
                    if Date() >= restDeadline || restVisited >= maxRestNodes {
                        restRead = "partial"
                        break
                    }
                    walkRest(child, rawDepth: rawDepth + 1)
                }
            }

            walkRest(window, rawDepth: 0)
        }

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
        ]
        for seg in resolved.containerPath {
            digestParts.append("p:\(seg["role"] ?? ""):\(seg["identifier"] ?? "")")
        }
        for ev in containerEditableValues {
            digestParts.append("v:\(ev["role"] ?? ""):\(ev["id"] ?? ""):\(ev["label"] ?? ""):\(Self.sha256Hex(ev["value"] ?? ""))")
        }
        for b in containerButtons {
            digestParts.append("b:\(b)")
        }
        for wi in windowInputs {
            digestParts.append("w:\(wi["id"] ?? ""):\(wi["label"] ?? ""):\(Self.sha256Hex(wi["value"] ?? ""))")
        }
        for sr in selectedRows {
            digestParts.append("s:\(sr)")
        }
        let stateHash = Self.sha256Hex(digestParts.joined(separator: "\0"))

        return ScopedContextSummary(
            containerRole: containerRole,
            containerSubrole: containerSubrole,
            containerTitle: containerTitle,
            containerPath: resolved.containerPath,
            containerRead: containerRead,
            containerButtons: containerButtons,
            containerDefaultButton: containerDefaultButton,
            containerFieldHints: containerFieldHints,
            containerTexts: containerTexts,
            containerEditableValues: containerEditableValues,
            restRead: restRead,
            restFieldHints: restFieldHints,
            windowInputs: windowInputs,
            selectedRows: selectedRows,
            originOuter: resolved.originOuter,
            originInner: resolved.originInner,
            inWebContent: resolved.inWebContent,
            windowEdited: windowEdited,
            fields: fields,
            windowStateHash: stateHash
        )
    }

    private func matchesSelectedRow(role: String, attrs: BatchedNodeAttrs) -> Bool {
        (role == "AXRow" || role == "AXOutlineRow" || role == "AXCell") && attrs.selected.value == true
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
        let identifier = attrs.identifier.value ?? ""
        let rawTitle = attrs.title.value ?? ""
        let description = attrs.description.value ?? ""
        let help = attrs.help.value ?? ""
        let title = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : identifier)
        let label = !rawTitle.isEmpty ? rawTitle
            : (!description.isEmpty ? description
                : (!linkedLabel.isEmpty ? linkedLabel : (!help.isEmpty ? help : identifier)))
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
        let shortcutChar = role == "AXMenuItem" ? (attrs.cmdChar.value ?? "") : ""
        let shortcutMods = role == "AXMenuItem" ? attrs.cmdModifiers.value : nil

        var linkSameOrigin: Bool?
        var linkHasQuery: Bool?
        var linkUrl: String?
        if role == "AXLink", let urlStr = attrs.url.value, !urlStr.isEmpty {
            linkUrl = urlStr
            linkHasQuery = urlStr.contains("?")
            if let lOrigin = Self.originKey(from: urlStr),
               let pOrigin = Self.originKey(from: pageOrigin)
            {
                linkSameOrigin = (lOrigin == pOrigin)
            } else {
                linkSameOrigin = false
            }
        }

        var valueLuhn = false
        if checkValueLuhn && !Self.isSecureAttrs(attrs) && Self.valueFieldRoles.contains(role) {
            if let val = node.displayValueWithStatus(role: role, maxLen: 200).0 {
                valueLuhn = Self.looksLikeLuhnCardNumber(val)
            }
        }

        return ElementWitness(
            role: role,
            subrole: subrole,
            title: title,
            label: label,
            linkedLabel: linkedLabel,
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
            targetValueLuhn: valueLuhn
        )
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
            ],
            "rest": [
                "read": scopedCtx.restRead,
                "field_hints": scopedCtx.restFieldHints.map { $0.toDict() },
            ],
            "origin": [
                "outer": scopedCtx.originOuter,
                "inner": scopedCtx.originInner,
            ],
            "window_inputs": scopedCtx.windowInputs,
            "selected_rows": scopedCtx.selectedRows,
        ]
        if !witness.shortcutChar.isEmpty {
            out["shortcut"] = [
                "char": witness.shortcutChar,
                "mods": witness.shortcutMods ?? 0,
            ]
        }
        if let url = witness.linkUrl {
            out["link"] = [
                "same_origin": witness.linkSameOrigin ?? false,
                "has_query": witness.linkHasQuery ?? true,
                "url": url,
            ]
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
            "window_title": liveWindowTitle,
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
                    id: "outside-err-\(i)", pid: nil, role: "AXGroup", subrole: nil, title: nil,
                    description: nil, help: nil, identifier: nil, placeholder: nil, value: nil,
                    url: nil, enabled: nil, selected: nil, expanded: nil, focused: nil, edited: nil,
                    cmdChar: nil, cmdModifiers: nil, frame: nil, defaultButtonId: nil,
                    cancelButtonId: nil, closeButtonId: nil, titleUIElementId: nil,
                    labelUIElementIds: nil, axError: true, children: nil, visibleChildren: nil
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
    }
}
