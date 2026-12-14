import AppKit
import ApplicationServices
import Carbon
import CryptoKit
import Foundation

/// Immutable witness captured at `Snapshot` time and re-verified before `Press` / `SetValue` / `Select`.
private struct ElementWitness: Equatable {
    let role: String
    let title: String
    let identifier: String
    let frameHash: String
}

private struct IndexedElement {
    let index: UInt32
    let witness: ElementWitness
    let element: AXUIElement
}

private struct StoredSnapshot {
    let snapshotId: String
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

    // Accessed exclusively on `workerQueue`.
    private var snapshotOrder: [String] = []
    private var snapshots: [String: StoredSnapshot] = [:]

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

    private init() {}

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

    // MARK: - Worker Dispatch

    private func executeOnWorker(args: [String: Any]) throws -> [String: Any] {
        guard let verbObj = args["verb"] as? [String: Any],
              let verbName = verbObj["verb"] as? String else {
            throw HelperError.message("hands_unsupported_op: missing verb payload")
        }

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
            let windowName = verbObj["window"] as? String ?? ""
            let includeTree = verbObj["tree"] as? Bool ?? false
            return try runSnapshot(spec: spec, windowQuery: windowName, includeTree: includeTree)

        case "press":
            let spec = try parseTargetSpec(args: args)
            let index = try requireUInt32(verbObj["index"], field: "index")
            let snapshotId = args["snapshot_id"] as? String
            return try runPress(spec: spec, snapshotId: snapshotId, index: index)

        case "set_value":
            let spec = try parseTargetSpec(args: args)
            let index = try requireUInt32(verbObj["index"], field: "index")
            guard let text = verbObj["text"] as? String else {
                throw HelperError.message("hands_unsupported_op: set_value requires `text`")
            }
            let snapshotId = args["snapshot_id"] as? String
            return try runSetValue(spec: spec, snapshotId: snapshotId, index: index, text: text)

        case "select":
            let spec = try parseTargetSpec(args: args)
            let index = try requireUInt32(verbObj["index"], field: "index")
            guard let option = verbObj["option"] as? String else {
                throw HelperError.message("hands_unsupported_op: select requires `option`")
            }
            let snapshotId = args["snapshot_id"] as? String
            return try runSelect(spec: spec, snapshotId: snapshotId, index: index, option: option)

        case "menu":
            let spec = try parseTargetSpec(args: args)
            guard let path = verbObj["path"] as? [String], !path.isEmpty else {
                throw HelperError.message("hands_unsupported_op: menu requires non-empty `path`")
            }
            return try runMenu(spec: spec, path: path)

        case "scroll":
            let spec = try parseTargetSpec(args: args)
            guard let down = verbObj["down"] as? Bool else {
                throw HelperError.message("hands_unsupported_op: scroll requires boolean `down`")
            }
            let snapshotId = args["snapshot_id"] as? String
            return try runScroll(spec: spec, snapshotId: snapshotId, down: down)

        default:
            throw HelperError.message("hands_unsupported_op: unknown closed HandVerb `\(verbName)`")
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

    private func withElectronManualAX<T>(
        appElement: AXUIElement,
        isElectron: Bool,
        body: () throws -> T
    ) rethrows -> T {
        if isElectron {
            _ = AXUIElementSetAttributeValue(
                appElement,
                "AXManualAccessibility" as CFString,
                kCFBooleanTrue
            )
        }
        defer {
            if isElectron {
                _ = AXUIElementSetAttributeValue(
                    appElement,
                    "AXManualAccessibility" as CFString,
                    kCFBooleanFalse
                )
            }
        }
        return try body()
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

    private func axBool(_ element: AXUIElement, _ attr: String) -> Bool {
        if let b = axAttribute(element, attr) as? Bool { return b }
        if let n = axAttribute(element, attr) as? NSNumber { return n.boolValue }
        return false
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

    /// Returns `true` if `element` itself (or any ancestor up to 8 levels) is an `AXSecureTextField`
    /// or password input. Such elements are NEVER listed, snapshotted, or mutated.
    private func isSecureElementOrDescendant(_ element: AXUIElement) -> Bool {
        var current: AXUIElement? = element
        for _ in 0..<8 {
            guard let el = current else { break }
            if isSingleSecureElement(el) {
                return true
            }
            guard let parent = axAttribute(el, kAXParentAttribute),
                  CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                break
            }
            current = (parent as! AXUIElement)
        }
        return false
    }

    private func isSingleSecureElement(_ element: AXUIElement) -> Bool {
        let role = axString(element, kAXRoleAttribute) ?? ""
        if role == "AXSecureTextField" { return true }
        let subrole = axString(element, kAXSubroleAttribute) ?? ""
        if subrole == "AXSecureTextField" { return true }
        let desc = (axString(element, kAXRoleDescriptionAttribute) ?? "").lowercased()
        if desc.contains("secure text") || desc.contains("password") { return true }
        return false
    }

    private func computeWitness(for element: AXUIElement) -> ElementWitness {
        let role = axString(element, kAXRoleAttribute) ?? ""
        let identifier = axString(element, kAXIdentifierAttribute) ?? ""
        let title = axString(element, kAXTitleAttribute)
            ?? axString(element, kAXDescriptionAttribute)
            ?? identifier
        return ElementWitness(
            role: role,
            title: title,
            identifier: identifier,
            frameHash: frameHash(for: element)
        )
    }

    private func isWindowMinimized(_ window: AXUIElement) -> Bool {
        axBool(window, kAXMinimizedAttribute)
    }

    private func axWindows(of appElement: AXUIElement) -> [AXUIElement] {
        guard let raw = axAttribute(appElement, kAXWindowsAttribute) as? [AXUIElement] else {
            return []
        }
        return raw
    }

    private func findWindow(appElement: AXUIElement, query: String) -> (AXUIElement, String)? {
        let windows = axWindows(of: appElement)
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
            guard let spec = specs.first(where: { $0.bundleId.caseInsensitiveCompare(bid) == .orderedSame }) else {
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
        return withElectronManualAX(appElement: appEl, isElectron: proc.isElectron) {
            let windows = axWindows(of: appEl)
            var out: [[String: Any]] = []
            for (idx, w) in windows.enumerated() {
                setAXTimeout(w)
                var row: [String: Any] = [
                    "index": idx,
                    "title": axString(w, kAXTitleAttribute) ?? "",
                    "minimized": isWindowMinimized(w),
                    "main": axBool(w, kAXMainAttribute),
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
    }

    private func runSnapshot(
        spec: AllowlistSpec,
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
        return withElectronManualAX(appElement: appEl, isElectron: proc.isElectron) {
            guard let (windowEl, windowTitle) = findWindow(appElement: appEl, query: windowQuery) else {
                return [
                    "handoff": true,
                    "reason": "window_not_found",
                    "window": windowQuery,
                ]
            }
            if isWindowMinimized(windowEl) {
                return [
                    "handoff": true,
                    "reason": "window_minimized",
                    "window": windowTitle,
                ]
            }

            var nextIdx: UInt32 = 0
            var indexedMap: [UInt32: IndexedElement] = [:]
            var elementsJson: [[String: Any]] = []

            func walk(_ el: AXUIElement, depth: Int) -> [String: Any]? {
                if depth > maxTreeDepth { return nil }
                setAXTimeout(el)
                // NEVER list, read, or descend into AXSecureTextField!
                if isSingleSecureElement(el) {
                    return nil
                }
                let witness = computeWitness(for: el)
                var assignedIndex: UInt32?
                if Self.interactiveRoles.contains(witness.role), nextIdx < UInt32(maxIndexedElements) {
                    let idx = nextIdx
                    nextIdx += 1
                    assignedIndex = idx
                    indexedMap[idx] = IndexedElement(index: idx, witness: witness, element: el)
                    elementsJson.append([
                        "index": Int(idx),
                        "role": witness.role,
                        "title": witness.title,
                        "identifier": witness.identifier,
                        "frame_hash": witness.frameHash,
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

            var out: [String: Any] = [
                "snapshot_id": snapId,
                "bundle_id": proc.bundleId,
                "window": windowTitle,
                "elements": elementsJson,
            ]
            if let t = treeNode {
                out["tree"] = t
            }
            return out
        }
    }

    private func storeSnapshot(_ snap: StoredSnapshot) {
        snapshots[snap.snapshotId] = snap
        snapshotOrder.removeAll(where: { $0 == snap.snapshotId })
        snapshotOrder.append(snap.snapshotId)
        while snapshotOrder.count > maxSnapshots {
            let evicted = snapshotOrder.removeFirst()
            snapshots.removeValue(forKey: evicted)
        }
    }

    private func resolveVerifiedElement(
        spec: AllowlistSpec,
        snapshotId: String?,
        index: UInt32
    ) throws -> (StoredSnapshot, IndexedElement, VerifiedTargetProcess)? {
        let snap: StoredSnapshot?
        if let sid = snapshotId, !sid.isEmpty {
            snap = snapshots[sid]
        } else {
            snap = snapshotOrder.reversed().compactMap { snapshots[$0] }.first {
                $0.bundleId.caseInsensitiveCompare(spec.bundleId) == .orderedSame
            }
        }
        guard let stored = snap else {
            return nil
        }
        guard stored.bundleId.caseInsensitiveCompare(spec.bundleId) == .orderedSame,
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
        item: IndexedElement
    ) -> [String: Any]? {
        var elemPid: pid_t = 0
        if AXUIElementGetPid(item.element, &elemPid) != .success || elemPid != stored.pid {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
            ]
        }
        setAXTimeout(stored.windowElement)
        if isWindowMinimized(stored.windowElement) {
            return [
                "handoff": true,
                "reason": "window_minimized",
                "window": stored.windowTitle,
            ]
        }
        setAXTimeout(item.element)
        if isSecureElementOrDescendant(item.element) {
            return [
                "handoff": true,
                "reason": "secure_text_field_blocked",
                "index": Int(item.index),
            ]
        }
        let liveWitness = computeWitness(for: item.element)
        if liveWitness != item.witness {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
                "expected_frame_hash": item.witness.frameHash,
                "actual_frame_hash": liveWitness.frameHash,
            ]
        }
        return nil
    }

    private func runPress(
        spec: AllowlistSpec,
        snapshotId: String?,
        index: UInt32
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        guard let (stored, item, proc) = try resolveVerifiedElement(
            spec: spec,
            snapshotId: snapshotId,
            index: index
        ) else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        return try withElectronManualAX(appElement: appEl, isElectron: proc.isElectron) {
            if let refusal = checkElementPreconditions(stored: stored, item: item) {
                return refusal
            }
            // Final PID + signature check immediately before AXUIElementPerformAction.
            _ = try HandsPolicy.verifyLiveProcess(
                pid: proc.pid,
                expectedBundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: proc.isElectron,
                allowBrowser: spec.allowBrowser,
                expectedStartStamp: proc.startStamp
            )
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
    }

    private func runSetValue(
        spec: AllowlistSpec,
        snapshotId: String?,
        index: UInt32,
        text: String
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        if IsSecureEventInputEnabled() {
            return ["handoff": true, "reason": "secure_input_enabled"]
        }
        try requireAccessibilityTrust()
        guard let (stored, item, proc) = try resolveVerifiedElement(
            spec: spec,
            snapshotId: snapshotId,
            index: index
        ) else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        return try withElectronManualAX(appElement: appEl, isElectron: proc.isElectron) {
            if let refusal = checkElementPreconditions(stored: stored, item: item) {
                return refusal
            }
            // Re-check IsSecureEventInputEnabled immediately before setting value to narrow race window.
            if IsSecureEventInputEnabled() {
                return ["handoff": true, "reason": "secure_input_enabled"]
            }
            _ = try HandsPolicy.verifyLiveProcess(
                pid: proc.pid,
                expectedBundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: proc.isElectron,
                allowBrowser: spec.allowBrowser,
                expectedStartStamp: proc.startStamp
            )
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
    }

    private func runSelect(
        spec: AllowlistSpec,
        snapshotId: String?,
        index: UInt32,
        option: String
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        guard let (stored, item, proc) = try resolveVerifiedElement(
            spec: spec,
            snapshotId: snapshotId,
            index: index
        ) else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        return try withElectronManualAX(appElement: appEl, isElectron: proc.isElectron) {
            if let refusal = checkElementPreconditions(stored: stored, item: item) {
                return refusal
            }
            _ = try HandsPolicy.verifyLiveProcess(
                pid: proc.pid,
                expectedBundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: proc.isElectron,
                allowBrowser: spec.allowBrowser,
                expectedStartStamp: proc.startStamp
            )
            if let children = axAttribute(item.element, kAXChildrenAttribute) as? [AXUIElement] {
                for child in children {
                    setAXTimeout(child)
                    let title = axString(child, kAXTitleAttribute) ?? ""
                    if title == option {
                        let pressErr = AXUIElementPerformAction(child, kAXPressAction as CFString)
                        if pressErr == .success {
                            return ["ok": true, "index": Int(index), "option": option]
                        }
                    }
                }
            }
            let setErr = AXUIElementSetAttributeValue(
                item.element,
                kAXValueAttribute as CFString,
                option as CFString
            )
            if setErr != .success {
                return [
                    "handoff": true,
                    "reason": "needs_front",
                    "ax_error": Int(setErr.rawValue),
                    "index": Int(index),
                    "option": option,
                ]
            }
            return ["ok": true, "index": Int(index), "option": option]
        }
    }

    private func runMenu(spec: AllowlistSpec, path: [String]) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        if let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        return try withElectronManualAX(appElement: appEl, isElectron: proc.isElectron) {
            let windows = axWindows(of: appEl)
            if !windows.isEmpty && windows.allSatisfy({ isWindowMinimized($0) }) {
                return ["handoff": true, "reason": "window_minimized", "path": path]
            }
            guard let menuBarRaw = axAttribute(appEl, kAXMenuBarAttribute),
                  CFGetTypeID(menuBarRaw) == AXUIElementGetTypeID() else {
                return ["handoff": true, "reason": "menu_unavailable", "path": path]
            }
            var container = menuBarRaw as! AXUIElement
            var leafItem: AXUIElement?
            for (depth, component) in path.enumerated() {
                setAXTimeout(container)
                let children = (axAttribute(container, kAXChildrenAttribute) as? [AXUIElement]) ?? []
                guard let matched = children.first(where: { el in
                    (axString(el, kAXTitleAttribute) ?? "") == component
                }) else {
                    return [
                        "handoff": true,
                        "reason": "menu_item_not_found",
                        "missing": component,
                        "path": path,
                    ]
                }
                if depth == path.count - 1 {
                    leafItem = matched
                } else {
                    let subChildren = (axAttribute(matched, kAXChildrenAttribute) as? [AXUIElement]) ?? []
                    guard let submenu = subChildren.first(where: {
                        (axString($0, kAXRoleAttribute) ?? "") == "AXMenu"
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
            guard let targetItem = leafItem else {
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
    }

    private func findVerticalScrollBar(in element: AXUIElement, depth: Int) -> AXUIElement? {
        if depth > maxTreeDepth { return nil }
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
                if let bar = findVerticalScrollBar(in: child, depth: depth + 1) {
                    return bar
                }
            }
        }
        return nil
    }

    private func runScroll(
        spec: AllowlistSpec,
        snapshotId: String?,
        down: Bool
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc: VerifiedTargetProcess
        let targetWindow: AXUIElement
        if let sid = snapshotId, let stored = snapshots[sid] {
            guard stored.bundleId.caseInsensitiveCompare(spec.bundleId) == .orderedSame,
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
            guard let (win, _) = findWindow(appElement: appEl, query: "") else {
                return ["handoff": true, "reason": "window_not_found"]
            }
            targetWindow = win
        }

        if let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        return try withElectronManualAX(appElement: appEl, isElectron: proc.isElectron) {
            setAXTimeout(targetWindow)
            if isWindowMinimized(targetWindow) {
                return ["handoff": true, "reason": "window_minimized"]
            }
            guard let scrollBar = findVerticalScrollBar(in: targetWindow, depth: 0) else {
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
            let action = (down ? kAXIncrementAction : kAXDecrementAction) as CFString
            let err = AXUIElementPerformAction(scrollBar, action)
            if err != .success {
                return ["handoff": true, "reason": "needs_front", "ax_error": Int(err.rawValue)]
            }
            return ["ok": true, "down": down]
        }
    }
}
