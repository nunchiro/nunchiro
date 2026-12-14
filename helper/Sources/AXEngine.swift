import AppKit
import ApplicationServices
import Carbon
import CryptoKit
import Foundation

/// Immutable witness captured at `Snapshot` time and re-verified before `Press` / `SetValue` / `Select`.
private struct ElementWitness: Equatable {
    let role: String
    let title: String
    let label: String
    let description: String
    let identifier: String
    let frameHash: String
    let isDefaultButton: Bool

    func witnessHash(bundleId: String, teamId: String, windowTitle: String) -> String {
        AXEngine.computeElementWitnessHash(
            bundleId: bundleId,
            teamId: teamId,
            windowTitle: windowTitle,
            role: role,
            title: title,
            label: label,
            description: description,
            identifier: identifier,
            frameHash: frameHash,
            isDefaultButton: isDefaultButton
        )
    }
}

private struct IndexedElement {
    let index: UInt32
    let witness: ElementWitness
    let element: AXUIElement
}

private struct ProcessKey: Hashable {
    let pid: pid_t
    let startStamp: ProcStartStamp
}

private struct StoredSnapshot {
    let snapshotId: String
    let callerKey: String
    let pid: pid_t
    let startStamp: ProcStartStamp
    let bundleId: String
    let teamId: String
    let electron: Bool
    let allowBrowser: Bool
    let windowTitle: String
    let windowElement: AXUIElement
    let elements: [UInt32: IndexedElement]
}

/// Closed `AXUIElement` verb engine running on a dedicated background worker queue so the helper's
/// main RunLoop stays completely free and responsive for instant kill-switch exit.
final class AXEngine: @unchecked Sendable {
    static let shared = AXEngine()

    private let workerQueue = DispatchQueue(
        label: "dev.nunchiro.hands.ax-worker",
        qos: .userInitiated
    )
    private let axTimeoutSeconds: Float = 3.0
    private let maxSnapshots = 16
    private let maxTreeDepth = 12
    private let maxIndexedElements = 400
    private let ownerIdleThresholdSeconds: Double = 2.0
    private let ownerYieldMaxWaitSeconds: Double = 2.4
    private let ownerYieldPollInterval: TimeInterval = 0.2
    private let electronPopulateMaxAttempts = 10
    private let electronPopulatePollInterval: TimeInterval = 0.04

    // Accessed exclusively on `workerQueue`.
    private var snapshotOrder: [String] = []
    private var snapshots: [String: StoredSnapshot] = [:]
    private var enabledManualAX: Set<ProcessKey> = []

    private static let interactiveRoles: Set<String> = [
        "AXButton",
        "AXTextField",
        "AXTextArea",
        "AXPopUpButton",
        "AXComboBox",
        "AXCheckBox",
        "AXRadioButton",
        "AXMenuButton",
        "AXSlider",
        "AXTab",
        "AXTabGroup",
        "AXLink",
        "AXRow",
        "AXCell",
        "AXOutlineRow",
        "AXDisclosureTriangle",
        "AXIncrementor",
        "AXSegmentedControl",
        "AXMenuItem",
    ]

    static let selectableRoles: Set<String> = [
        "AXPopUpButton",
        "AXComboBox",
        "AXMenuButton",
        "AXRadioButton",
        "AXTab",
        "AXTabGroup",
        "AXSegmentedControl",
        "AXRow",
        "AXOutlineRow",
        "AXCell",
    ]

    private static let secureRoleTokens: Set<String> = [
        "axsecuretextfield",
        "axpasswordfield",
    ]

    private static let secureContainerRoles: Set<String> = [
        "AXRow",
        "AXCell",
        "AXOutlineRow",
        "AXComboBox",
    ]

    private init() {
        // Set a global messaging timeout so ancestor/system-wide AX queries can never hang.
        AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), axTimeoutSeconds)
    }

    /// Executes one closed `hands_verb` job asynchronously on the dedicated AX worker queue.
    func execute(args: [String: Any]) async throws -> [String: Any] {
        try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                do {
                    let result = try self.executeOnWorker(args: args)
                    cont.resume(returning: result)
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
    }

    /// Restores `AXManualAccessibility = false` for any Electron targets we transitioned
    /// `false -> true`, and clears cached snapshots. Called before helper idle exit/termination.
    func shutdownCleanup() {
        workerQueue.sync {
            snapshots.removeAll()
            snapshotOrder.removeAll()
            let tracked = enabledManualAX
            enabledManualAX.removeAll()
            for key in tracked {
                restoreManualAXIfAlive(for: key)
            }
        }
    }

    // MARK: - Witness Hashing & Menu Policy (also directly exercised by live Swift self-test)

    /// Deterministic SHA-256 witness digest binding element metadata to its app and window.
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
        isDefaultButton: Bool
    ) -> String {
        let spec = [
            "ax-witness-v1",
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
        ].joined(separator: "\0")
        let digest = SHA256.hash(data: Data(spec.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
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

    // MARK: - Worker Dispatch

    private func executeOnWorker(args: [String: Any]) throws -> [String: Any] {
        guard let verbObj = args["verb"] as? [String: Any],
              let verbName = verbObj["verb"] as? String else {
            throw HelperError.message("hands_unsupported_op: missing verb payload")
        }
        let callerKey = (args["caller_key"] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let precheck = args["precheck"] as? Bool ?? false
        let expectedWitnessHash = (args["expected_witness_hash"] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .nilIfEmpty

        do {
            switch verbName {
            case "handoff":
                let reason = verbObj["reason"] as? String ?? "handoff_requested"
                return ["handoff": true, "reason": reason]

            case "screenshot":
                let window = verbObj["window"] as? String ?? ""
                return [
                    "handoff": true,
                    "reason": "pixel_witness_unavailable",
                    "window": window,
                    "detail": "Streamless screenshot witness is not enabled yet; hand off to owner.",
                ]

            case "apps":
                return try runApps(args: args)

            case "windows":
                let spec = try parseTargetSpec(args: args)
                return try runWindows(spec: spec)

            case "snapshot":
                let spec = try parseTargetSpec(args: args)
                guard !callerKey.isEmpty else {
                    throw HelperError.message("hands_permission_denied: missing caller_key for snapshot")
                }
                let windowName = verbObj["window"] as? String ?? ""
                let includeTree = verbObj["tree"] as? Bool ?? false
                return try runSnapshot(
                    spec: spec,
                    callerKey: callerKey,
                    windowQuery: windowName,
                    includeTree: includeTree
                )

            case "press":
                let spec = try parseTargetSpec(args: args)
                let index = try requireUInt32(verbObj["index"], field: "index")
                let snapshotId = args["snapshot_id"] as? String
                return try runPress(
                    spec: spec,
                    callerKey: callerKey,
                    snapshotId: snapshotId,
                    index: index,
                    precheck: precheck,
                    expectedWitnessHash: expectedWitnessHash
                )

            case "set_value":
                let spec = try parseTargetSpec(args: args)
                let index = try requireUInt32(verbObj["index"], field: "index")
                guard let text = verbObj["text"] as? String else {
                    throw HelperError.message("hands_unsupported_op: set_value requires `text`")
                }
                let snapshotId = args["snapshot_id"] as? String
                return try runSetValue(
                    spec: spec,
                    callerKey: callerKey,
                    snapshotId: snapshotId,
                    index: index,
                    text: text,
                    precheck: precheck,
                    expectedWitnessHash: expectedWitnessHash
                )

            case "select":
                let spec = try parseTargetSpec(args: args)
                let index = try requireUInt32(verbObj["index"], field: "index")
                guard let option = verbObj["option"] as? String else {
                    throw HelperError.message("hands_unsupported_op: select requires `option`")
                }
                let snapshotId = args["snapshot_id"] as? String
                return try runSelect(
                    spec: spec,
                    callerKey: callerKey,
                    snapshotId: snapshotId,
                    index: index,
                    option: option,
                    precheck: precheck,
                    expectedWitnessHash: expectedWitnessHash
                )

            case "menu":
                let spec = try parseTargetSpec(args: args)
                guard let path = verbObj["path"] as? [String], !path.isEmpty else {
                    throw HelperError.message("hands_unsupported_op: menu requires non-empty `path`")
                }
                return try runMenu(
                    spec: spec,
                    path: path,
                    precheck: precheck,
                    expectedWitnessHash: expectedWitnessHash
                )

            case "scroll":
                let spec = try parseTargetSpec(args: args)
                guard let down = verbObj["down"] as? Bool else {
                    throw HelperError.message("hands_unsupported_op: scroll requires boolean `down`")
                }
                let snapshotId = args["snapshot_id"] as? String
                return try runScroll(
                    spec: spec,
                    callerKey: callerKey,
                    snapshotId: snapshotId,
                    down: down
                )

            default:
                throw HelperError.message("hands_unsupported_op: unknown closed HandVerb `\(verbName)`")
            }
        } catch let HelperError.message(msg) where msg.hasPrefix("hands_handoff: ref_stale:") {
            let detail = String(msg.dropFirst("hands_handoff: ref_stale:".count))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            return [
                "handoff": true,
                "reason": "ref_stale",
                "detail": detail,
            ]
        }
    }

    private func parseTargetSpec(args: [String: Any]) throws -> AllowlistSpec {
        guard let bundleId = args["expected_bundle_id"] as? String, !bundleId.isEmpty else {
            throw HelperError.message("hands_app_not_allowed: missing expected_bundle_id")
        }
        guard let teamId = args["expected_team_id"] as? String, !teamId.isEmpty else {
            throw HelperError.message("hands_app_not_allowed: missing expected_team_id")
        }
        let electron = args["electron"] as? Bool ?? false
        let allowBrowser = args["allow_browser"] as? Bool ?? false
        return AllowlistSpec(
            bundleId: bundleId,
            teamId: teamId,
            electron: electron,
            allowBrowser: allowBrowser
        )
    }

    private func requireUInt32(_ raw: Any?, field: String) throws -> UInt32 {
        if let u = raw as? UInt32 { return u }
        if let i = raw as? Int, i >= 0, i <= Int(UInt32.max) { return UInt32(i) }
        if let n = raw as? NSNumber {
            let v = n.int64Value
            if v >= 0 && v <= Int64(UInt32.max) { return UInt32(v) }
        }
        throw HelperError.message("hands_unsupported_op: invalid unsigned integer for `\(field)`")
    }

    // MARK: - Safety Guards

    /// Headless Mac Mini preflight: refuses AX verbs cleanly when 0 displays are active.
    private func preflightActiveDisplay() -> [String: Any]? {
        var displayCount: UInt32 = 0
        let err = CGGetActiveDisplayList(0, nil, &displayCount)
        if err != .success || displayCount == 0 {
            return [
                "handoff": true,
                "reason": "no_active_display",
                "detail": "No active display detected (headless Mac). Use Layer 1 structured bridges (Calendar, Reminders, Notes, Shortcuts) instead of AXUIElement verbs.",
            ]
        }
        return nil
    }

    /// Zero-TCC owner-activity yield using `CGEventSourceSecondsSinceLastEventType`.
    /// Only yields when the target app is currently frontmost and the owner acted within 2.0 s.
    private func checkOwnerActivityYield(targetPid: pid_t) -> [String: Any]? {
        let anyInput = CGEventType(rawValue: UInt32.max)!
        let deadline = Date().addingTimeInterval(ownerYieldMaxWaitSeconds)
        while true {
            let frontPid = NSWorkspace.shared.frontmostApplication?.processIdentifier
            if frontPid != targetPid {
                return nil
            }
            let idle = CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: anyInput)
            if idle >= ownerIdleThresholdSeconds {
                return nil
            }
            if Date() >= deadline {
                return [
                    "handoff": true,
                    "reason": "owner_active",
                    "idle_seconds": idle,
                    "detail": "Owner is actively using the frontmost target app; yielding control.",
                ]
            }
            Thread.sleep(forTimeInterval: ownerYieldPollInterval)
        }
    }

    private func requireAccessibilityTrust() throws {
        guard AXIsProcessTrusted() else {
            throw HelperError.message("hands_permission_denied: Nunchiro Hands does not hold macOS Accessibility permission")
        }
    }

    private func setAXTimeout(_ element: AXUIElement) {
        AXUIElementSetMessagingTimeout(element, axTimeoutSeconds)
    }

    /// Guards against out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) crossings.
    private func elementBelongsToPid(_ el: AXUIElement, _ expectedPid: pid_t) -> Bool {
        var pid: pid_t = 0
        return AXUIElementGetPid(el, &pid) == .success && pid == expectedPid
    }

    private func hasPopulatedElectronTree(_ appElement: AXUIElement, expectedPid: pid_t) -> Bool {
        let windows = axWindows(of: appElement, expectedPid: expectedPid)
        for win in windows {
            setAXTimeout(win)
            if let children = axAttribute(win, kAXChildrenAttribute) as? [AXUIElement], !children.isEmpty {
                for child in children.prefix(32) where elementBelongsToPid(child, expectedPid) {
                    setAXTimeout(child)
                    let role = axString(child, kAXRoleAttribute) ?? ""
                    if role == "AXWebArea" {
                        return true
                    }
                    if let grand = axAttribute(child, kAXChildrenAttribute) as? [AXUIElement], !grand.isEmpty {
                        return true
                    }
                }
            }
        }
        return false
    }

    /// Enables `AXManualAccessibility` on an Electron app ONLY if it was previously `false`,
    /// recording `(pid, startStamp)` so it stays enabled while snapshots are cached and is
    /// restored to `false` on eviction/shutdown (NEVER disabling if it was already `true`).
    private func ensureElectronManualAX(
        proc: VerifiedTargetProcess,
        appElement: AXUIElement,
        waitForTree: Bool
    ) -> [String: Any]? {
        guard proc.isElectron else { return nil }
        let key = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if enabledManualAX.contains(key) {
            return nil
        }
        let wasEnabled = axBool(appElement, "AXManualAccessibility") ?? false
        if wasEnabled {
            // Already enabled by VoiceOver / another assistive tool: never track or turn off.
            return nil
        }
        if let yield = checkOwnerActivityYield(targetPid: proc.pid) {
            return yield
        }
        let err = AXUIElementSetAttributeValue(
            appElement,
            "AXManualAccessibility" as CFString,
            kCFBooleanTrue
        )
        if err == .success {
            enabledManualAX.insert(key)
            if waitForTree {
                for _ in 0..<electronPopulateMaxAttempts {
                    if hasPopulatedElectronTree(appElement, expectedPid: proc.pid) {
                        break
                    }
                    Thread.sleep(forTimeInterval: electronPopulatePollInterval)
                }
            }
        }
        return nil
    }

    private func restoreManualAXIfAlive(for key: ProcessKey) {
        guard HandsPolicy.processStartStamp(pid: key.pid) == key.startStamp else {
            return
        }
        let appEl = AXUIElementCreateApplication(key.pid)
        setAXTimeout(appEl)
        _ = AXUIElementSetAttributeValue(
            appEl,
            "AXManualAccessibility" as CFString,
            kCFBooleanFalse
        )
    }

    private func releaseManualAXIfUnused(for key: ProcessKey) {
        guard enabledManualAX.contains(key) else { return }
        let stillReferenced = snapshots.values.contains {
            $0.pid == key.pid && $0.startStamp == key.startStamp
        }
        guard !stillReferenced else { return }
        enabledManualAX.remove(key)
        restoreManualAXIfAlive(for: key)
    }

    private func axAttribute(_ element: AXUIElement, _ attr: String) -> CFTypeRef? {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        guard err == .success else { return nil }
        return value
    }

    private func axString(_ element: AXUIElement, _ attr: String) -> String? {
        axAttribute(element, attr) as? String
    }

    /// Returns `nil` when the boolean attribute cannot be read so security checks can fail closed.
    private func axBool(_ element: AXUIElement, _ attr: String) -> Bool? {
        guard let raw = axAttribute(element, attr) else { return nil }
        if let b = raw as? Bool { return b }
        if let n = raw as? NSNumber { return n.boolValue }
        return nil
    }

    private func axFrame(_ element: AXUIElement) -> CGRect? {
        guard let posVal = axAttribute(element, kAXPositionAttribute),
              let sizeVal = axAttribute(element, kAXSizeAttribute),
              CFGetTypeID(posVal) == AXValueGetTypeID(),
              CFGetTypeID(sizeVal) == AXValueGetTypeID() else {
            return nil
        }
        var pt = CGPoint.zero
        var sz = CGSize.zero
        let gotPos = AXValueGetValue(posVal as! AXValue, .cgPoint, &pt)
        let gotSize = AXValueGetValue(sizeVal as! AXValue, .cgSize, &sz)
        guard gotPos && gotSize else { return nil }
        return CGRect(origin: pt, size: sz)
    }

    private func frameHash(for element: AXUIElement) -> String {
        guard let rect = axFrame(element) else { return "none" }
        let spec = "\(Int(rect.origin.x.rounded())),\(Int(rect.origin.y.rounded())),\(Int(rect.size.width.rounded())),\(Int(rect.size.height.rounded()))"
        let digest = SHA256.hash(data: Data(spec.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    private func isSingleSecureElement(_ element: AXUIElement) -> Bool {
        let role = HandsPolicy.asciiLower(axString(element, kAXRoleAttribute) ?? "")
        if Self.secureRoleTokens.contains(role) { return true }
        let subrole = HandsPolicy.asciiLower(axString(element, kAXSubroleAttribute) ?? "")
        if Self.secureRoleTokens.contains(subrole) { return true }
        return false
    }

    private func containsSecureChild(_ element: AXUIElement, remainingDepth: Int) -> Bool {
        guard remainingDepth > 0 else { return false }
        guard let children = axAttribute(element, kAXChildrenAttribute) as? [AXUIElement] else {
            return false
        }
        for child in children.prefix(64) {
            setAXTimeout(child)
            if isSingleSecureElement(child) {
                return true
            }
            if remainingDepth > 1 && containsSecureChild(child, remainingDepth: remainingDepth - 1) {
                return true
            }
        }
        return false
    }

    /// Returns `true` if `element` itself, any ancestor up to `maxTreeDepth + 4` levels, or
    /// (for container roles) any direct child/grandchild is an `AXSecureTextField` / password input.
    /// Such elements are NEVER listed, snapshotted, or mutated.
    private func isSecureElementOrDescendant(_ element: AXUIElement) -> Bool {
        var current: AXUIElement? = element
        for _ in 0..<(maxTreeDepth + 4) {
            guard let el = current else { break }
            setAXTimeout(el)
            if isSingleSecureElement(el) {
                return true
            }
            guard let parent = axAttribute(el, kAXParentAttribute),
                  CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                break
            }
            current = (parent as! AXUIElement)
        }
        let role = axString(element, kAXRoleAttribute) ?? ""
        if Self.secureContainerRoles.contains(role) && containsSecureChild(element, remainingDepth: 2) {
            return true
        }
        return false
    }

    private func defaultButton(of window: AXUIElement) -> AXUIElement? {
        guard let raw = axAttribute(window, kAXDefaultButtonAttribute),
              CFGetTypeID(raw) == AXUIElementGetTypeID() else {
            return nil
        }
        return (raw as! AXUIElement)
    }

    private func computeWitness(for element: AXUIElement, defaultButton: AXUIElement? = nil) -> ElementWitness {
        let role = axString(element, kAXRoleAttribute) ?? ""
        let identifier = axString(element, kAXIdentifierAttribute) ?? ""
        let rawTitle = axString(element, kAXTitleAttribute) ?? ""
        let description = axString(element, kAXDescriptionAttribute) ?? ""
        let help = axString(element, kAXHelpAttribute) ?? ""
        let title = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : identifier)
        let label = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : (!help.isEmpty ? help : identifier))
        let isDefault = role == "AXDefaultButton" || (defaultButton.map { CFEqual(element, $0) } ?? false)
        return ElementWitness(
            role: role,
            title: title,
            label: label,
            description: description,
            identifier: identifier,
            frameHash: frameHash(for: element),
            isDefaultButton: isDefault
        )
    }

    private func inspectPayload(
        proc: VerifiedTargetProcess,
        stored: StoredSnapshot,
        item: IndexedElement
    ) -> [String: Any] {
        let wh = item.witness.witnessHash(
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: stored.windowTitle
        )
        return [
            "inspect": true,
            "bundle_id": proc.bundleId,
            "team_id": proc.teamId,
            "app_name": proc.localizedName,
            "window_title": stored.windowTitle,
            "snapshot_id": stored.snapshotId,
            "index": Int(item.index),
            "role": item.witness.role,
            "title": item.witness.title,
            "label": item.witness.label,
            "description": item.witness.description,
            "identifier": item.witness.identifier,
            "frame_hash": item.witness.frameHash,
            "is_default_button": item.witness.isDefaultButton,
            "witness_hash": wh,
        ]
    }

    /// Fail-closed minimized check: returns `true` when minimized OR when `AXMinimized` cannot be read.
    private func isWindowMinimizedFailClosed(_ window: AXUIElement) -> Bool {
        axBool(window, kAXMinimizedAttribute) != false
    }

    private func axWindows(of appElement: AXUIElement, expectedPid: pid_t) -> [AXUIElement] {
        guard let raw = axAttribute(appElement, kAXWindowsAttribute) as? [AXUIElement] else {
            return []
        }
        return raw.filter { elementBelongsToPid($0, expectedPid) }
    }

    private func findWindow(appElement: AXUIElement, expectedPid: pid_t, query: String) -> (AXUIElement, String)? {
        let windows = axWindows(of: appElement, expectedPid: expectedPid)
        if windows.isEmpty { return nil }
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            let first = windows[0]
            setAXTimeout(first)
            return (first, axString(first, kAXTitleAttribute) ?? "")
        }
        if let idx = Int(trimmed), idx >= 0, idx < windows.count {
            let w = windows[idx]
            setAXTimeout(w)
            return (w, axString(w, kAXTitleAttribute) ?? "")
        }
        for w in windows {
            setAXTimeout(w)
            let title = axString(w, kAXTitleAttribute) ?? ""
            if title == trimmed || title.localizedCaseInsensitiveContains(trimmed) {
                return (w, title)
            }
        }
        return nil
    }

    // MARK: - Closed Verbs

    private func runApps(args: [String: Any]) throws -> [String: Any] {
        let rawList = args["allowlist"] as? [[String: Any]] ?? []
        var specs: [AllowlistSpec] = []
        for row in rawList {
            guard let b = row["bundle_id"] as? String,
                  let t = row["team_id"] as? String else { continue }
            specs.append(AllowlistSpec(
                bundleId: b,
                teamId: t,
                electron: row["electron"] as? Bool ?? false,
                allowBrowser: row["allow_browser"] as? Bool ?? false
            ))
        }

        var verifiedApps: [[String: Any]] = []
        for running in NSWorkspace.shared.runningApplications {
            guard !running.isTerminated, running.activationPolicy == .regular else { continue }
            guard let bid = running.bundleIdentifier, !bid.isEmpty else { continue }
            guard let spec = specs.first(where: { HandsPolicy.asciiEqualIgnoreCase($0.bundleId, bid) }) else {
                continue
            }
            if let verified = try? HandsPolicy.verifyLiveProcess(
                pid: running.processIdentifier,
                expectedBundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: spec.electron,
                allowBrowser: spec.allowBrowser
            ) {
                verifiedApps.append([
                    "bundle_id": verified.bundleId,
                    "team_id": verified.teamId,
                    "is_apple_platform": verified.isApplePlatform,
                    "name": verified.localizedName,
                    "executable": verified.executableName,
                    "pid": Int(verified.pid),
                    "electron": verified.isElectron,
                    "frontmost": running.isActive,
                ])
            }
        }
        return ["apps": verifiedApps]
    }

    private func runWindows(spec: AllowlistSpec) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: true) {
            return yield
        }
        defer { releaseManualAXIfUnused(for: procKey) }

        let windows = axWindows(of: appEl, expectedPid: proc.pid)
        var out: [[String: Any]] = []
        for (idx, w) in windows.enumerated() {
            setAXTimeout(w)
            var row: [String: Any] = [
                "index": idx,
                "title": axString(w, kAXTitleAttribute) ?? "",
                "minimized": isWindowMinimizedFailClosed(w),
                "main": axBool(w, kAXMainAttribute) ?? false,
            ]
            if let frame = axFrame(w) {
                row["frame"] = [
                    "x": Int(frame.origin.x.rounded()),
                    "y": Int(frame.origin.y.rounded()),
                    "w": Int(frame.size.width.rounded()),
                    "h": Int(frame.size.height.rounded()),
                ]
            }
            out.append(row)
        }
        return [
            "bundle_id": proc.bundleId,
            "windows": out,
        ]
    }

    private func runSnapshot(
        spec: AllowlistSpec,
        callerKey: String,
        windowQuery: String,
        includeTree: Bool
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: true) {
            return yield
        }
        var keptSnapshot = false
        defer {
            if !keptSnapshot {
                releaseManualAXIfUnused(for: procKey)
            }
        }

        guard let (windowEl, windowTitle) = findWindow(
            appElement: appEl,
            expectedPid: proc.pid,
            query: windowQuery
        ) else {
            return [
                "handoff": true,
                "reason": "window_not_found",
                "window": windowQuery,
            ]
        }
        guard axString(windowEl, kAXRoleAttribute) != nil else {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "window": windowTitle,
            ]
        }
        if isWindowMinimizedFailClosed(windowEl) {
            return [
                "handoff": true,
                "reason": "window_minimized",
                "window": windowTitle,
            ]
        }

        var nextIdx: UInt32 = 0
        var indexedMap: [UInt32: IndexedElement] = [:]
        var elementsJson: [[String: Any]] = []
        let winDefaultButton = defaultButton(of: windowEl)

        func walk(_ el: AXUIElement, depth: Int) -> [String: Any]? {
            if depth > maxTreeDepth { return nil }
            // Refuse out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) nodes.
            guard elementBelongsToPid(el, proc.pid) else { return nil }
            setAXTimeout(el)
            // NEVER list, read, or descend into AXSecureTextField!
            if isSingleSecureElement(el) {
                return nil
            }
            let witness = computeWitness(for: el, defaultButton: winDefaultButton)
            var assignedIndex: UInt32?
            if Self.interactiveRoles.contains(witness.role),
               nextIdx < UInt32(maxIndexedElements),
               !(Self.secureContainerRoles.contains(witness.role) && containsSecureChild(el, remainingDepth: 2)) {
                let idx = nextIdx
                nextIdx += 1
                assignedIndex = idx
                indexedMap[idx] = IndexedElement(index: idx, witness: witness, element: el)
                let wh = witness.witnessHash(
                    bundleId: proc.bundleId,
                    teamId: proc.teamId,
                    windowTitle: windowTitle
                )
                elementsJson.append([
                    "index": Int(idx),
                    "role": witness.role,
                    "title": witness.title,
                    "label": witness.label,
                    "description": witness.description,
                    "identifier": witness.identifier,
                    "frame_hash": witness.frameHash,
                    "is_default_button": witness.isDefaultButton,
                    "window_title": windowTitle,
                    "witness_hash": wh,
                ])
            }

            var childNodes: [[String: Any]] = []
            if let children = axAttribute(el, kAXChildrenAttribute) as? [AXUIElement] {
                for child in children.prefix(128) {
                    if let node = walk(child, depth: depth + 1), includeTree {
                        childNodes.append(node)
                    }
                }
            }
            guard includeTree else { return nil }
            var node: [String: Any] = [
                "role": witness.role,
                "title": witness.title,
            ]
            if let idx = assignedIndex {
                node["index"] = Int(idx)
            }
            if !childNodes.isEmpty {
                node["children"] = childNodes
            }
            return node
        }

        let treeNode = walk(windowEl, depth: 0)
        let snapId = UUID().uuidString.lowercased()
        let stored = StoredSnapshot(
            snapshotId: snapId,
            callerKey: callerKey,
            pid: proc.pid,
            startStamp: proc.startStamp,
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            electron: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            windowTitle: windowTitle,
            windowElement: windowEl,
            elements: indexedMap
        )
        storeSnapshot(stored)
        keptSnapshot = true

        var out: [String: Any] = [
            "snapshot_id": snapId,
            "bundle_id": proc.bundleId,
            "app_name": proc.localizedName,
            "window": windowTitle,
            "window_title": windowTitle,
            "elements": elementsJson,
        ]
        if let t = treeNode {
            out["tree"] = t
        }
        return out
    }

    private func storeSnapshot(_ snap: StoredSnapshot) {
        snapshots[snap.snapshotId] = snap
        snapshotOrder.removeAll(where: { $0 == snap.snapshotId })
        snapshotOrder.append(snap.snapshotId)
        while snapshotOrder.count > maxSnapshots {
            let evictedId = snapshotOrder.removeFirst()
            if let evicted = snapshots.removeValue(forKey: evictedId) {
                releaseManualAXIfUnused(for: ProcessKey(pid: evicted.pid, startStamp: evicted.startStamp))
            }
        }
    }

    private func resolveVerifiedElement(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        index: UInt32
    ) throws -> (StoredSnapshot, IndexedElement, VerifiedTargetProcess)? {
        guard !callerKey.isEmpty,
              let sid = snapshotId,
              !sid.isEmpty,
              let stored = snapshots[sid],
              stored.callerKey == callerKey else {
            return nil
        }
        guard HandsPolicy.asciiEqualIgnoreCase(stored.bundleId, spec.bundleId),
              stored.teamId == spec.teamId else {
            throw HelperError.message("hands_app_not_allowed: snapshot belongs to a different app identity")
        }
        guard let item = stored.elements[index] else {
            return nil
        }
        // Re-verify live process signature AND PID start timestamp immediately before action (TOCTOU defense).
        let proc = try HandsPolicy.verifyLiveProcess(
            pid: stored.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron || stored.electron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: stored.startStamp
        )
        return (stored, item, proc)
    }

    private func checkElementPreconditions(
        stored: StoredSnapshot,
        item: IndexedElement,
        expectedWitnessHash: String? = nil
    ) -> [String: Any]? {
        if !elementBelongsToPid(item.element, stored.pid)
            || !elementBelongsToPid(stored.windowElement, stored.pid) {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
            ]
        }
        setAXTimeout(stored.windowElement)
        // Verify stored window is still alive before checking minimized state.
        guard axString(stored.windowElement, kAXRoleAttribute) != nil else {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
            ]
        }
        if isWindowMinimizedFailClosed(stored.windowElement) {
            return [
                "handoff": true,
                "reason": "window_minimized",
                "window": stored.windowTitle,
            ]
        }
        setAXTimeout(item.element)
        // Verify element still belongs to the snapshotted window.
        guard let curWin = axAttribute(item.element, kAXWindowAttribute),
              CFGetTypeID(curWin) == AXUIElementGetTypeID(),
              CFEqual(curWin, stored.windowElement) else {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
            ]
        }
        if isSecureElementOrDescendant(item.element) {
            return [
                "handoff": true,
                "reason": "secure_text_field_blocked",
                "index": Int(item.index),
            ]
        }
        let winDefaultButton = defaultButton(of: stored.windowElement)
        let liveWitness = computeWitness(for: item.element, defaultButton: winDefaultButton)
        if liveWitness.frameHash == "none" || liveWitness != item.witness {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
                "expected_frame_hash": item.witness.frameHash,
                "actual_frame_hash": liveWitness.frameHash,
            ]
        }
        if let expected = expectedWitnessHash {
            let liveHash = liveWitness.witnessHash(
                bundleId: stored.bundleId,
                teamId: stored.teamId,
                windowTitle: stored.windowTitle
            )
            if liveHash != expected {
                return [
                    "handoff": true,
                    "reason": "ref_stale",
                    "index": Int(item.index),
                    "expected_witness_hash": expected,
                    "actual_witness_hash": liveHash,
                ]
            }
        }
        return nil
    }

    private func runPress(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        index: UInt32,
        precheck: Bool,
        expectedWitnessHash: String?
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        guard let (stored, item, proc) = try resolveVerifiedElement(
            spec: spec,
            callerKey: callerKey,
            snapshotId: snapshotId,
            index: index
        ) else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if !precheck, let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: false) {
            return yield
        }

        // Tight check ordering: verifyLiveProcess FIRST, then preconditions + startStamp right before action.
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )
        if let refusal = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash
        ) {
            return refusal
        }
        guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if precheck {
            return inspectPayload(proc: proc, stored: stored, item: item)
        }
        let err = AXUIElementPerformAction(item.element, kAXPressAction as CFString)
        if err != .success {
            return [
                "handoff": true,
                "reason": "needs_front",
                "ax_error": Int(err.rawValue),
                "index": Int(index),
            ]
        }
        return ["ok": true, "index": Int(index), "action": "AXPress"]
    }

    private func runSetValue(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        index: UInt32,
        text: String,
        precheck: Bool,
        expectedWitnessHash: String?
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        if IsSecureEventInputEnabled() {
            return ["handoff": true, "reason": "secure_input_enabled"]
        }
        try requireAccessibilityTrust()
        guard let (stored, item, proc) = try resolveVerifiedElement(
            spec: spec,
            callerKey: callerKey,
            snapshotId: snapshotId,
            index: index
        ) else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if !precheck, let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: false) {
            return yield
        }

        // Tight check ordering: verifyLiveProcess FIRST, then preconditions + secure input + startStamp right before write.
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )
        if let refusal = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash
        ) {
            return refusal
        }
        if IsSecureEventInputEnabled() {
            return ["handoff": true, "reason": "secure_input_enabled"]
        }
        guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if precheck {
            return inspectPayload(proc: proc, stored: stored, item: item)
        }
        let err = AXUIElementSetAttributeValue(
            item.element,
            kAXValueAttribute as CFString,
            text as CFString
        )
        if err != .success {
            return [
                "handoff": true,
                "reason": "needs_front",
                "ax_error": Int(err.rawValue),
                "index": Int(index),
            ]
        }
        return ["ok": true, "index": Int(index)]
    }

    private func runSelect(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        index: UInt32,
        option: String,
        precheck: Bool,
        expectedWitnessHash: String?
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        guard let (stored, item, proc) = try resolveVerifiedElement(
            spec: spec,
            callerKey: callerKey,
            snapshotId: snapshotId,
            index: index
        ) else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        guard Self.selectableRoles.contains(item.witness.role) else {
            throw HelperError.message(
                "hands_unsupported_op: select is only allowed on selection controls (got `\(item.witness.role)`)"
            )
        }
        if item.witness.role == "AXComboBox" && IsSecureEventInputEnabled() {
            return ["handoff": true, "reason": "secure_input_enabled"]
        }
        if !precheck, let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: false) {
            return yield
        }

        // Tight check ordering: verifyLiveProcess FIRST, then preconditions + startStamp right before action.
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )
        if let refusal = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash
        ) {
            return refusal
        }
        if precheck {
            return inspectPayload(proc: proc, stored: stored, item: item)
        }
        if let children = axAttribute(item.element, kAXChildrenAttribute) as? [AXUIElement] {
            for child in children {
                guard elementBelongsToPid(child, proc.pid) else { continue }
                setAXTimeout(child)
                guard !isSecureElementOrDescendant(child) else { continue }
                let title = axString(child, kAXTitleAttribute) ?? ""
                if title == option {
                    guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
                        return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
                    }
                    let pressErr = AXUIElementPerformAction(child, kAXPressAction as CFString)
                    if pressErr == .success {
                        return ["ok": true, "index": Int(index), "option": option]
                    }
                }
            }
        }
        // Only AXComboBox permits a direct value set (guarded by secure-input check); never fall back on arbitrary roles.
        if item.witness.role == "AXComboBox" {
            if IsSecureEventInputEnabled() {
                return ["handoff": true, "reason": "secure_input_enabled"]
            }
            guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
                return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
            }
            let setErr = AXUIElementSetAttributeValue(
                item.element,
                kAXValueAttribute as CFString,
                option as CFString
            )
            if setErr == .success {
                return ["ok": true, "index": Int(index), "option": option]
            }
            return [
                "handoff": true,
                "reason": "needs_front",
                "ax_error": Int(setErr.rawValue),
                "index": Int(index),
                "option": option,
            ]
        }
        return [
            "handoff": true,
            "reason": "needs_front",
            "index": Int(index),
            "option": option,
        ]
    }

    private func runMenu(
        spec: AllowlistSpec,
        path: [String],
        precheck: Bool,
        expectedWitnessHash: String?
    ) throws -> [String: Any] {
        // Refuse Apple menu & localized Services menu immediately before touching Accessibility.
        try Self.validateMenuPath(path)
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        if !precheck, let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: false) {
            return yield
        }
        defer { releaseManualAXIfUnused(for: procKey) }

        let windows = axWindows(of: appEl, expectedPid: proc.pid)
        if !windows.isEmpty && windows.allSatisfy({ isWindowMinimizedFailClosed($0) }) {
            return ["handoff": true, "reason": "window_minimized", "path": path]
        }
        let mainWindowTitle = windows.first.flatMap { axString($0, kAXTitleAttribute) } ?? ""
        guard let menuBarRaw = axAttribute(appEl, kAXMenuBarAttribute),
              CFGetTypeID(menuBarRaw) == AXUIElementGetTypeID() else {
            return ["handoff": true, "reason": "menu_unavailable", "path": path]
        }
        var container = menuBarRaw as! AXUIElement
        guard elementBelongsToPid(container, proc.pid) else {
            return ["handoff": true, "reason": "menu_unavailable", "path": path]
        }
        var leafItem: AXUIElement?
        var inAppMenu = false
        for (depth, component) in path.enumerated() {
            guard elementBelongsToPid(container, proc.pid) else {
                return ["handoff": true, "reason": "menu_item_not_found", "missing": component, "path": path]
            }
            setAXTimeout(container)
            let children = (axAttribute(container, kAXChildrenAttribute) as? [AXUIElement]) ?? []
            var matched: AXUIElement?
            var matchedIdx = -1
            for (idx, el) in children.enumerated() {
                // Depth 0 index 0 is ALWAYS the system Apple menu — never inspect or match it.
                if depth == 0 && idx == 0 { continue }
                guard elementBelongsToPid(el, proc.pid) else { continue }
                setAXTimeout(el)
                let title = axString(el, kAXTitleAttribute) ?? ""
                if title == component {
                    let subrole = axString(el, kAXSubroleAttribute)
                    let identifier = axString(el, kAXIdentifierAttribute)
                    let cmdChar = axString(el, kAXMenuItemCmdCharAttribute)
                    let elChildren = (axAttribute(el, kAXChildrenAttribute) as? [AXUIElement]) ?? []
                    let submenuEl = elChildren.first(where: {
                        elementBelongsToPid($0, proc.pid) && (axString($0, kAXRoleAttribute) ?? "") == "AXMenu"
                    })
                    let submenuTitle = submenuEl.flatMap { axString($0, kAXTitleAttribute) }
                    let submenuIdentifier = submenuEl.flatMap { axString($0, kAXIdentifierAttribute) }
                    if Self.isForbiddenMenuChild(
                        depth: depth,
                        index: idx,
                        title: title,
                        subrole: subrole,
                        identifier: identifier,
                        inAppMenu: inAppMenu,
                        hasSubmenu: submenuEl != nil,
                        cmdChar: cmdChar,
                        submenuTitle: submenuTitle,
                        submenuIdentifier: submenuIdentifier
                    ) {
                        throw HelperError.message("hands_app_denied: forbidden system or Services menu item")
                    }
                    matched = el
                    matchedIdx = idx
                    break
                }
            }
            guard let matchedEl = matched else {
                return [
                    "handoff": true,
                    "reason": "menu_item_not_found",
                    "missing": component,
                    "path": path,
                ]
            }
            if depth == 0 {
                inAppMenu = (matchedIdx == 1)
            }
            if depth == path.count - 1 {
                leafItem = matchedEl
            } else {
                let subChildren = (axAttribute(matchedEl, kAXChildrenAttribute) as? [AXUIElement]) ?? []
                guard let submenu = subChildren.first(where: {
                    elementBelongsToPid($0, proc.pid) && (axString($0, kAXRoleAttribute) ?? "") == "AXMenu"
                }) else {
                    return [
                        "handoff": true,
                        "reason": "menu_item_not_found",
                        "missing": component,
                        "path": path,
                    ]
                }
                container = submenu
            }
        }
        guard let targetItem = leafItem, elementBelongsToPid(targetItem, proc.pid) else {
            return ["handoff": true, "reason": "menu_item_not_found", "path": path]
        }
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )
        guard elementBelongsToPid(targetItem, proc.pid),
              HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
            return ["handoff": true, "reason": "ref_stale", "path": path]
        }
        let witness = computeWitness(for: targetItem)
        let menuHash = witness.witnessHash(
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: mainWindowTitle
        )
        if let expected = expectedWitnessHash, menuHash != expected {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "path": path,
                "expected_witness_hash": expected,
                "actual_witness_hash": menuHash,
            ]
        }
        if precheck {
            return [
                "inspect": true,
                "bundle_id": proc.bundleId,
                "team_id": proc.teamId,
                "app_name": proc.localizedName,
                "window_title": mainWindowTitle,
                "path": path,
                "role": witness.role,
                "title": witness.title,
                "label": witness.label,
                "description": witness.description,
                "identifier": witness.identifier,
                "frame_hash": witness.frameHash,
                "is_default_button": false,
                "witness_hash": menuHash,
            ]
        }
        let err = AXUIElementPerformAction(targetItem, kAXPressAction as CFString)
        if err != .success {
            return [
                "handoff": true,
                "reason": "needs_front",
                "ax_error": Int(err.rawValue),
                "path": path,
            ]
        }
        return ["ok": true, "path": path]
    }

    private func findVerticalScrollBar(
        in element: AXUIElement,
        expectedPid: pid_t,
        depth: Int
    ) -> AXUIElement? {
        if depth > maxTreeDepth { return nil }
        guard elementBelongsToPid(element, expectedPid) else { return nil }
        setAXTimeout(element)
        let role = axString(element, kAXRoleAttribute) ?? ""
        if role == "AXScrollBar" {
            let orientation = axString(element, kAXOrientationAttribute) ?? ""
            if orientation.isEmpty || orientation == kAXVerticalOrientationValue {
                return element
            }
        }
        if let children = axAttribute(element, kAXChildrenAttribute) as? [AXUIElement] {
            for child in children.prefix(64) {
                if let bar = findVerticalScrollBar(in: child, expectedPid: expectedPid, depth: depth + 1) {
                    return bar
                }
            }
        }
        return nil
    }

    private func runScroll(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        down: Bool
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc: VerifiedTargetProcess
        let targetWindow: AXUIElement
        if let sid = snapshotId, !sid.isEmpty {
            guard !callerKey.isEmpty,
                  let stored = snapshots[sid],
                  stored.callerKey == callerKey else {
                return ["handoff": true, "reason": "ref_stale"]
            }
            guard HandsPolicy.asciiEqualIgnoreCase(stored.bundleId, spec.bundleId),
                  stored.teamId == spec.teamId else {
                throw HelperError.message("hands_app_not_allowed: snapshot belongs to a different app identity")
            }
            proc = try HandsPolicy.verifyLiveProcess(
                pid: stored.pid,
                expectedBundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: spec.electron || stored.electron,
                allowBrowser: spec.allowBrowser,
                expectedStartStamp: stored.startStamp
            )
            targetWindow = stored.windowElement
        } else {
            proc = try HandsPolicy.findAndVerifyApp(
                bundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: spec.electron,
                allowBrowser: spec.allowBrowser
            )
            let appEl = AXUIElementCreateApplication(proc.pid)
            setAXTimeout(appEl)
            guard let (win, _) = findWindow(appElement: appEl, expectedPid: proc.pid, query: "") else {
                return ["handoff": true, "reason": "window_not_found"]
            }
            targetWindow = win
        }

        if let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: true) {
            return yield
        }
        defer { releaseManualAXIfUnused(for: procKey) }

        guard elementBelongsToPid(targetWindow, proc.pid) else {
            return ["handoff": true, "reason": "ref_stale"]
        }
        setAXTimeout(targetWindow)
        guard axString(targetWindow, kAXRoleAttribute) != nil else {
            return ["handoff": true, "reason": "ref_stale"]
        }
        if isWindowMinimizedFailClosed(targetWindow) {
            return ["handoff": true, "reason": "window_minimized"]
        }
        guard let scrollBar = findVerticalScrollBar(
            in: targetWindow,
            expectedPid: proc.pid,
            depth: 0
        ) else {
            return ["handoff": true, "reason": "needs_front", "detail": "No AXScrollBar exposed by target window"]
        }
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )
        guard elementBelongsToPid(scrollBar, proc.pid),
              HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
            return ["handoff": true, "reason": "ref_stale"]
        }
        let action = (down ? kAXIncrementAction : kAXDecrementAction) as CFString
        let err = AXUIElementPerformAction(scrollBar, action)
        if err != .success {
            return ["handoff": true, "reason": "needs_front", "ax_error": Int(err.rawValue)]
        }
        return ["ok": true, "down": down]
    }
}

private extension String {
    var nilIfEmpty: String? {
        isEmpty ? nil : self
    }
}
