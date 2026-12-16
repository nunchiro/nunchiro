import AppKit
import ApplicationServices
import CryptoKit
import Foundation

/// Status of an AX attribute read, separating benign absence from truncating AX errors.
enum AXAttrStatus: Equatable {
    case ok
    case absent
    case error
}

/// Minimal read-only Accessibility node protocol shared by live `AXUIElement` trees
/// (`RealAXNode`) and offline JSON fixture trees (`JSONAXNode`) exercised by `--self-test`.
protocol AXNode {
    func belongsToPid(_ expectedPid: pid_t) -> Bool
    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus)
    func boolAttribute(_ attr: String) -> Bool?
    func displayValueWithStatus(role: String) -> (String?, AXAttrStatus)
    func frame() -> CGRect?
    func childrenWithStatus() -> ([any AXNode], AXAttrStatus)
    func defaultButton() -> (any AXNode)?
    func isEqualNode(_ other: any AXNode) -> Bool
}

extension AXNode {
    func stringAttribute(_ attr: String) -> String? {
        stringAttributeWithStatus(attr).0
    }
}

/// Live `AXUIElement` adapter implementing `AXNode`.
struct RealAXNode: AXNode {
    let element: AXUIElement
    let timeoutSeconds: Float

    private static func mapStatus(_ err: AXError) -> AXAttrStatus {
        switch err {
        case .success:
            return .ok
        case .noValue, .attributeUnsupported:
            return .absent
        default:
            return .error
        }
    }

    func belongsToPid(_ expectedPid: pid_t) -> Bool {
        var pid: pid_t = 0
        return AXUIElementGetPid(element, &pid) == .success && pid == expectedPid
    }

    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        return (err == .success ? value as? String : nil, Self.mapStatus(err))
    }

    func boolAttribute(_ attr: String) -> Bool? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        guard err == .success, let raw = value else { return nil }
        if let b = raw as? Bool { return b }
        if let n = raw as? NSNumber { return n.boolValue }
        return nil
    }

    func displayValueWithStatus(role: String) -> (String?, AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, &value)
        let status = Self.mapStatus(err)
        guard err == .success, let raw = value else {
            return (nil, status)
        }
        if let s = raw as? String {
            return (String(s.prefix(500)), status)
        }
        if let b = raw as? Bool {
            return (b ? "on" : "off", status)
        }
        if let n = raw as? NSNumber {
            if role == "AXCheckBox" || role == "AXRadioButton" {
                return (n.boolValue ? "on" : "off", status)
            }
            return (n.stringValue, status)
        }
        return (nil, status)
    }

    func frame() -> CGRect? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var posVal: CFTypeRef?
        var sizeVal: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXPositionAttribute as CFString, &posVal) == .success,
              AXUIElementCopyAttributeValue(element, kAXSizeAttribute as CFString, &sizeVal) == .success,
              let p = posVal, let s = sizeVal,
              CFGetTypeID(p) == AXValueGetTypeID(),
              CFGetTypeID(s) == AXValueGetTypeID() else {
            return nil
        }
        var pt = CGPoint.zero
        var sz = CGSize.zero
        let gotPos = AXValueGetValue(p as! AXValue, .cgPoint, &pt)
        let gotSize = AXValueGetValue(s as! AXValue, .cgSize, &sz)
        guard gotPos && gotSize else { return nil }
        return CGRect(origin: pt, size: sz)
    }

    func childrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &raw)
        let status = Self.mapStatus(err)
        guard err == .success, let list = raw as? [AXUIElement] else {
            return ([], status)
        }
        return (list.map { RealAXNode(element: $0, timeoutSeconds: timeoutSeconds) }, status)
    }

    func defaultButton() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXDefaultButtonAttribute as CFString, &raw) == .success,
              let btn = raw,
              CFGetTypeID(btn) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: btn as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    func isEqualNode(_ other: any AXNode) -> Bool {
        guard let rhs = other as? RealAXNode else { return false }
        return CFEqual(element, rhs.element)
    }
}

/// Decodable JSON representation of a fixture AX tree node under `helper/Fixtures/`.
struct JSONAXFixture: Decodable {
    let bundleId: String
    let teamId: String
    let windowTitle: String
    let pid: Int32
    let root: JSONAXNodeData

    enum CodingKeys: String, CodingKey {
        case bundleId = "bundle_id"
        case teamId = "team_id"
        case windowTitle = "window_title"
        case pid
        case root
    }
}

struct JSONAXNodeData: Decodable {
    let id: String?
    let pid: Int32?
    let role: String
    let subrole: String?
    let title: String?
    let description: String?
    let help: String?
    let identifier: String?
    let value: String?
    let frame: [Double]?
    let defaultButtonId: String?
    let minimized: Bool?
    let axError: Bool?
    let children: [JSONAXNodeData]?

    enum CodingKeys: String, CodingKey {
        case id, pid, role, subrole, title, description, help, identifier, value, frame, minimized, children
        case defaultButtonId = "default_button_id"
        case axError = "ax_error"
    }
}

/// Offline JSON-tree test adapter implementing `AXNode` without requiring live Accessibility access.
final class JSONAXNode: AXNode {
    let id: String?
    let pid: pid_t
    let role: String
    let subrole: String?
    let title: String?
    let axDescription: String?
    let help: String?
    let identifier: String?
    let value: String?
    let rect: CGRect?
    let defaultButtonId: String?
    let minimized: Bool?
    let axError: Bool
    let children: [JSONAXNode]

    init(data: JSONAXNodeData, inheritedPid: pid_t) {
        let resolvedPid = data.pid ?? inheritedPid
        self.id = data.id
        self.pid = resolvedPid
        self.role = data.role
        self.subrole = data.subrole
        self.title = data.title
        self.axDescription = data.description
        self.help = data.help
        self.identifier = data.identifier
        self.value = data.value
        if let f = data.frame, f.count == 4 {
            self.rect = CGRect(x: f[0], y: f[1], width: f[2], height: f[3])
        } else {
            self.rect = nil
        }
        self.defaultButtonId = data.defaultButtonId
        self.minimized = data.minimized
        self.axError = data.axError ?? false
        self.children = (data.children ?? []).map { JSONAXNode(data: $0, inheritedPid: resolvedPid) }
    }

    func findNode(byId targetId: String) -> JSONAXNode? {
        if id == targetId { return self }
        for child in children {
            if let found = child.findNode(byId: targetId) {
                return found
            }
        }
        return nil
    }

    func belongsToPid(_ expectedPid: pid_t) -> Bool {
        pid == expectedPid
    }

    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus) {
        if axError { return (nil, .error) }
        let raw: String?
        switch attr {
        case kAXRoleAttribute: raw = role
        case kAXSubroleAttribute: raw = subrole
        case kAXTitleAttribute: raw = title
        case kAXDescriptionAttribute: raw = axDescription
        case kAXHelpAttribute: raw = help
        case kAXIdentifierAttribute: raw = identifier
        default: raw = nil
        }
        if let raw { return (raw, .ok) }
        return (nil, .absent)
    }

    func boolAttribute(_ attr: String) -> Bool? {
        if axError { return nil }
        if attr == kAXMinimizedAttribute { return minimized }
        return nil
    }

    func displayValueWithStatus(role: String) -> (String?, AXAttrStatus) {
        if axError { return (nil, .error) }
        guard let v = value else { return (nil, .absent) }
        return (String(v.prefix(500)), .ok)
    }

    func frame() -> CGRect? {
        rect
    }

    func childrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        if axError { return ([], .error) }
        return (children, .ok)
    }

    func defaultButton() -> (any AXNode)? {
        guard let targetId = defaultButtonId else { return nil }
        return findNode(byId: targetId)
    }

    func isEqualNode(_ other: any AXNode) -> Bool {
        guard let rhs = other as? JSONAXNode else { return false }
        return self === rhs
    }
}

struct SnapshotWalkOutput {
    let elementsJson: [[String: Any]]
    let indexedMap: [UInt32: IndexedElement]
    let treeNode: [String: Any]?
}

extension AXEngine {
    // MARK: - Low-Level AX Readers

    func setAXTimeout(_ element: AXUIElement) {
        AXUIElementSetMessagingTimeout(element, axTimeoutSeconds)
    }

    /// Guards against out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) crossings.
    func elementBelongsToPid(_ el: AXUIElement, _ expectedPid: pid_t) -> Bool {
        var pid: pid_t = 0
        return AXUIElementGetPid(el, &pid) == .success && pid == expectedPid
    }

    func hasPopulatedElectronTree(_ appElement: AXUIElement, expectedPid: pid_t) -> Bool {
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

    func axAttributeWithStatus(_ element: AXUIElement, _ attr: String) -> (CFTypeRef?, AXError) {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        return (err == .success ? value : nil, err)
    }

    func axAttribute(_ element: AXUIElement, _ attr: String) -> CFTypeRef? {
        axAttributeWithStatus(element, attr).0
    }

    func axString(_ element: AXUIElement, _ attr: String) -> String? {
        axAttribute(element, attr) as? String
    }

    /// Returns `nil` when the boolean attribute cannot be read so security checks can fail closed.
    func axBool(_ element: AXUIElement, _ attr: String) -> Bool? {
        guard let raw = axAttribute(element, attr) else { return nil }
        if let b = raw as? Bool { return b }
        if let n = raw as? NSNumber { return n.boolValue }
        return nil
    }

    func axFrame(_ element: AXUIElement) -> CGRect? {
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

    static func frameHash(for rect: CGRect?) -> String {
        guard let rect else { return "none" }
        let spec = "\(Int(rect.origin.x.rounded())),\(Int(rect.origin.y.rounded())),\(Int(rect.size.width.rounded())),\(Int(rect.size.height.rounded()))"
        let digest = SHA256.hash(data: Data(spec.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    func frameHash(for element: AXUIElement) -> String {
        Self.frameHash(for: axFrame(element))
    }

    func isSingleSecureNode(_ node: any AXNode) -> Bool {
        let role = HandsPolicy.asciiLower(node.stringAttribute(kAXRoleAttribute) ?? "")
        if Self.secureRoleTokens.contains(role) { return true }
        let subrole = HandsPolicy.asciiLower(node.stringAttribute(kAXSubroleAttribute) ?? "")
        if Self.secureRoleTokens.contains(subrole) { return true }
        return false
    }

    func isSingleSecureElement(_ element: AXUIElement) -> Bool {
        let role = HandsPolicy.asciiLower(axString(element, kAXRoleAttribute) ?? "")
        if Self.secureRoleTokens.contains(role) { return true }
        let subrole = HandsPolicy.asciiLower(axString(element, kAXSubroleAttribute) ?? "")
        if Self.secureRoleTokens.contains(subrole) { return true }
        return false
    }

    func containsSecureChildNode(_ node: any AXNode, remainingDepth: Int) -> Bool {
        guard remainingDepth > 0 else { return false }
        let (children, _) = node.childrenWithStatus()
        for child in children.prefix(64) {
            if isSingleSecureNode(child) {
                return true
            }
            if remainingDepth > 1 && containsSecureChildNode(child, remainingDepth: remainingDepth - 1) {
                return true
            }
        }
        return false
    }

    func containsSecureChild(_ element: AXUIElement, remainingDepth: Int) -> Bool {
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
    func isSecureElementOrDescendant(_ element: AXUIElement) -> Bool {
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

    func defaultButton(of container: AXUIElement) -> AXUIElement? {
        guard let raw = axAttribute(container, kAXDefaultButtonAttribute),
              CFGetTypeID(raw) == AXUIElementGetTypeID() else {
            return nil
        }
        return (raw as! AXUIElement)
    }

    func enclosingSheet(
        of element: AXUIElement,
        window: AXUIElement,
        expectedPid: pid_t
    ) -> AXUIElement? {
        var current: AXUIElement? = element
        for _ in 0..<(maxTreeDepth + 4) {
            guard let el = current, elementBelongsToPid(el, expectedPid) else { break }
            setAXTimeout(el)
            let role = axString(el, kAXRoleAttribute) ?? ""
            if role == "AXSheet" {
                return el
            }
            if CFEqual(el, window) {
                break
            }
            guard let parent = axAttribute(el, kAXParentAttribute),
                  CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                break
            }
            current = (parent as! AXUIElement)
        }
        return nil
    }

    func collectDefaultButtons(
        for element: AXUIElement,
        window: AXUIElement,
        expectedPid: pid_t
    ) -> (sheet: AXUIElement?, buttons: [AXUIElement]) {
        var buttons: [AXUIElement] = []
        if let winBtn = defaultButton(of: window), elementBelongsToPid(winBtn, expectedPid) {
            buttons.append(winBtn)
        }
        let sheet = enclosingSheet(of: element, window: window, expectedPid: expectedPid)
        if let s = sheet, let sheetBtn = defaultButton(of: s), elementBelongsToPid(sheetBtn, expectedPid) {
            buttons.append(sheetBtn)
        }
        return (sheet, buttons)
    }

    func axDisplayValue(_ element: AXUIElement, role: String) -> String? {
        guard let raw = axAttribute(element, kAXValueAttribute) else { return nil }
        if let s = raw as? String {
            return String(s.prefix(500))
        }
        if let b = raw as? Bool {
            return b ? "on" : "off"
        }
        if let n = raw as? NSNumber {
            if role == "AXCheckBox" || role == "AXRadioButton" {
                return n.boolValue ? "on" : "off"
            }
            return n.stringValue
        }
        return nil
    }

    func focusedOrMainWindow(
        of appElement: AXUIElement,
        expectedPid: pid_t,
        fallbackWindows: [AXUIElement]
    ) -> AXUIElement? {
        for attr in [kAXFocusedWindowAttribute, kAXMainWindowAttribute] {
            if let raw = axAttribute(appElement, attr),
               CFGetTypeID(raw) == AXUIElementGetTypeID() {
                let win = raw as! AXUIElement
                if elementBelongsToPid(win, expectedPid) {
                    setAXTimeout(win)
                    return win
                }
            }
        }
        if let first = fallbackWindows.first {
            setAXTimeout(first)
            return first
        }
        return nil
    }

    /// Fail-closed minimized check: returns `true` when minimized OR when `AXMinimized` cannot be read.
    func isWindowMinimizedFailClosed(_ window: AXUIElement) -> Bool {
        axBool(window, kAXMinimizedAttribute) != false
    }

    func axWindows(of appElement: AXUIElement, expectedPid: pid_t) -> [AXUIElement] {
        guard let raw = axAttribute(appElement, kAXWindowsAttribute) as? [AXUIElement] else {
            return []
        }
        return raw.filter { elementBelongsToPid($0, expectedPid) }
    }

    func findWindow(appElement: AXUIElement, expectedPid: pid_t, query: String) -> (AXUIElement, String)? {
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

    func findVerticalScrollBar(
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

    // MARK: - Read Verbs & Node-Backed Snapshot Walk

    func runApps(args: [String: Any]) throws -> [String: Any] {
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

    func runWindows(spec: AllowlistSpec) throws -> [String: Any] {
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

    /// Walks an `AXNode` tree (live `RealAXNode` or offline `JSONAXNode`) using identical
    /// security filtering, interactive indexing, default-button tracking, and witness hashing.
    func walkSnapshotNodes(
        root: any AXNode,
        expectedPid: pid_t,
        bundleId: String,
        teamId: String,
        windowTitle: String,
        includeTree: Bool
    ) -> SnapshotWalkOutput {
        var nextIdx: UInt32 = 0
        var indexedMap: [UInt32: IndexedElement] = [:]
        var elementsJson: [[String: Any]] = []
        var initialDefaultButtons: [any AXNode] = []
        if let winBtn = root.defaultButton(), winBtn.belongsToPid(expectedPid) {
            initialDefaultButtons.append(winBtn)
        }

        func walk(_ node: any AXNode, depth: Int, activeDefaults: [any AXNode]) -> [String: Any]? {
            if depth > maxTreeDepth { return nil }
            // Refuse out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) nodes.
            guard node.belongsToPid(expectedPid) else { return nil }
            // NEVER list, read, or descend into AXSecureTextField!
            if isSingleSecureNode(node) {
                return nil
            }
            var nextDefaults = activeDefaults
            let elRole = node.stringAttribute(kAXRoleAttribute) ?? ""
            if elRole == "AXSheet",
               let sheetBtn = node.defaultButton(),
               sheetBtn.belongsToPid(expectedPid) {
                nextDefaults.append(sheetBtn)
            }
            let witness = computeWitness(for: node, defaultButtons: nextDefaults)
            var assignedIndex: UInt32?
            if Self.interactiveRoles.contains(witness.role),
               nextIdx < UInt32(maxIndexedElements),
               !(Self.secureContainerRoles.contains(witness.role) && containsSecureChildNode(node, remainingDepth: 2)) {
                let idx = nextIdx
                nextIdx += 1
                assignedIndex = idx
                if let real = node as? RealAXNode {
                    indexedMap[idx] = IndexedElement(index: idx, witness: witness, element: real.element)
                }
                let wh = witness.witnessHash(
                    bundleId: bundleId,
                    teamId: teamId,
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
            let (children, _) = node.childrenWithStatus()
            for child in children.prefix(128) {
                if let treeChild = walk(child, depth: depth + 1, activeDefaults: nextDefaults), includeTree {
                    childNodes.append(treeChild)
                }
            }
            guard includeTree else { return nil }
            var outNode: [String: Any] = [
                "role": witness.role,
                "title": witness.title,
            ]
            if let idx = assignedIndex {
                outNode["index"] = Int(idx)
            }
            if !childNodes.isEmpty {
                outNode["children"] = childNodes
            }
            return outNode
        }

        let treeNode = walk(root, depth: 0, activeDefaults: initialDefaultButtons)
        return SnapshotWalkOutput(
            elementsJson: elementsJson,
            indexedMap: indexedMap,
            treeNode: treeNode
        )
    }

    func runSnapshot(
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

        let rootNode = RealAXNode(element: windowEl, timeoutSeconds: axTimeoutSeconds)
        let walked = walkSnapshotNodes(
            root: rootNode,
            expectedPid: proc.pid,
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: windowTitle,
            includeTree: includeTree
        )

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
            elements: walked.indexedMap
        )
        storeSnapshot(stored)
        keptSnapshot = true

        var out: [String: Any] = [
            "snapshot_id": snapId,
            "bundle_id": proc.bundleId,
            "app_name": proc.localizedName,
            "window": windowTitle,
            "window_title": windowTitle,
            "elements": walked.elementsJson,
        ]
        if let t = walked.treeNode {
            out["tree"] = t
        }
        return out
    }
}
