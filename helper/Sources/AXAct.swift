import AppKit
import ApplicationServices
import Carbon
import Foundation

extension AXEngine {
    // MARK: - Element Preconditions & Act Verbs

    private func collectCancelAndCloseButtons(
        sheet: AXUIElement?,
        window: AXUIElement,
        expectedPid: pid_t
    ) -> (cancel: [AXUIElement], close: [AXUIElement]) {
        var cancelBtns: [AXUIElement] = []
        var closeBtns: [AXUIElement] = []
        let winNode = RealAXNode(element: window, timeoutSeconds: axTimeoutSeconds)
        if let cb = winNode.cancelButton() as? RealAXNode, cb.belongsToPid(expectedPid) {
            cancelBtns.append(cb.element)
        }
        if let cl = winNode.closeButton() as? RealAXNode, cl.belongsToPid(expectedPid) {
            closeBtns.append(cl.element)
        }
        if let s = sheet {
            let sNode = RealAXNode(element: s, timeoutSeconds: axTimeoutSeconds)
            if let cb = sNode.cancelButton() as? RealAXNode, cb.belongsToPid(expectedPid) {
                cancelBtns.append(cb.element)
            }
            if let cl = sNode.closeButton() as? RealAXNode, cl.belongsToPid(expectedPid) {
                closeBtns.append(cl.element)
            }
        }
        return (cancelBtns, closeBtns)
    }

    /// The one door of a verb's AX write: the job's last checks, then the cursor over its target, then the write.
    func writeOnce(in pid: pid_t, _ write: () -> AXError) throws -> ActGate.WriteResult {
        return ActGate.shared.writeOnce(currentJob, owner: { checkOwnerActivityYield(targetPid: pid) }) {
            if let cursor, let job = currentJob {
                DispatchQueue.main.async {
                    guard !self.isKilled, !ActGate.shared.isStopped(job) else { return }
                    BotCursorOverlay.shared.show(
                        screenPointQuartz: cursor.point,
                        windowID: cursor.windowID,
                        verb: job.verb,
                        label: cursor.label
                    )
                }
            }
            return write()
        }
    }

    /// Whether the error of a write proves that the app was asked to do nothing: it has no such action or attribute, or
    /// Accessibility is off. `OpEnd::of_data` in the core reads the same codes.
    static func nothingRan(_ err: AXError) -> Bool {
        switch err {
        case .illegalArgument, .attributeUnsupported, .actionUnsupported, .notImplemented, .apiDisabled: return true
        default: return false
        }
    }

    /// Whether a combo box may get its value set after the press on its option came back with `err`. A press that may
    /// have picked the option is not followed by a second write.
    static func maySetAfterPress(role: String, _ err: AXError) -> Bool {
        role == "AXComboBox" && nothingRan(err)
    }

    /// The reply to a write that came back with an error. An app can do what it was asked and answer too late, so only
    /// `nothingRan` says that nothing happened.
    static func writeFailed(_ err: AXError, _ about: [String: Any] = [:]) -> [String: Any] {
        var out = about
        out["handoff"] = true
        out["ax_error"] = Int(err.rawValue)
        if nothingRan(err) {
            out["reason"] = "needs_front"
        } else {
            out["reason"] = "may_have_run"
            out["detail"] = "The app did not answer clearly, so this may have run. Do not repeat it. Take a fresh snapshot and look first."
        }
        return out
    }

    static func runWriteFailedSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("AXAct self-test failed: \(what)") }
        }
        // cannot_complete_may_have_run
        for (err, reason) in [
            (AXError.cannotComplete, "may_have_run"),
            (.failure, "may_have_run"),
            (.invalidUIElement, "may_have_run"),
            (.actionUnsupported, "needs_front"),
            (.attributeUnsupported, "needs_front"),
            (.apiDisabled, "needs_front"),
        ] {
            let out = writeFailed(err, ["index": 3])
            try check(out["reason"] as? String == reason, "\(err.rawValue) must say \(reason)")
            try check(out["ax_error"] as? Int == Int(err.rawValue) && out["index"] as? Int == 3, "it keeps the code and the place")
            // combo_box_press_that_may_have_run_is_not_followed_by_a_set
            try check(maySetAfterPress(role: "AXComboBox", err) == (reason == "needs_front"), "combo box after \(err.rawValue)")
            try check(!maySetAfterPress(role: "AXPopUpButton", err), "only a combo box takes a value")
        }
    }

    /// Finds where the cursor goes. Before the last look at the target and not at its write, so that asking the app
    /// for a place on the screen puts no time between the two.
    func aimCursor(at target: AXUIElement, in window: AXUIElement, pid: pid_t) {
        guard currentJob?.badge == true,
              let frame = axFrame(target),
              let (windowID, _) = resolveWindowID(
                  pid: pid,
                  windowElement: window,
                  windowTitle: axString(window, kAXTitleAttribute) ?? ""
              )
        else { return }
        let label = Self.cleanAndRedactText(axString(target, kAXTitleAttribute) ?? "", maxLen: 40)
        cursor = (CGPoint(x: frame.midX, y: frame.midY), windowID, label)
    }

    /// An attached sheet can cover a sibling of the control. Inspect the window and app as well as its ancestors.
    func batchDialog(_ stored: StoredSnapshot) -> Bool {
        let app = AXUIElementCreateApplication(stored.pid)
        setAXTimeout(app)
        let windows = axWindows(of: app, expectedPid: stored.pid)
        guard windows.contains(where: { CFEqual($0, stored.windowElement) }) else { return true }
        for window in windows {
            if axBool(window, kAXModalAttribute) == true
                || ["AXDialog", "AXSystemDialog"].contains(axString(window, kAXSubroleAttribute) ?? "") { return true }
            let (sheets, status) = axAttributeWithStatus(window, "AXSheets")
            if status == .success {
                guard let list = sheets as? [AXUIElement], list.isEmpty else { return true }
            } else if status != .attributeUnsupported && status != .noValue { return true }
        }
        guard let children = axAttribute(stored.windowElement, kAXChildrenAttribute) as? [AXUIElement] else { return true }
        return children.contains { axString($0, kAXRoleAttribute) == "AXSheet" }
    }

    func checkElementPreconditions(
        stored: StoredSnapshot,
        item: IndexedElement,
        expectedWitnessHash: String? = nil,
        optionSpec: String = "",
        secureAllowed: Bool = false
    ) -> PreconditionCheckResult {
        if !elementBelongsToPid(item.element, stored.pid)
            || !elementBelongsToPid(stored.windowElement, stored.pid) {
            return .refusal([
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
            ])
        }
        setAXTimeout(stored.windowElement)
        // Verify stored window is still alive before checking minimized state or title.
        guard axString(stored.windowElement, kAXRoleAttribute) != nil else {
            return .refusal([
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
            ])
        }
        if isWindowMinimizedFailClosed(stored.windowElement) {
            return .refusal([
                "handoff": true,
                "reason": "window_minimized",
                "window": Self.cleanAndRedactText(stored.windowTitle, maxLen: 200),
            ])
        }
        let liveWindowTitle = axString(stored.windowElement, kAXTitleAttribute) ?? ""
        if liveWindowTitle != stored.windowTitle {
            return .refusal([
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
                "expected_window_title": Self.cleanAndRedactText(stored.windowTitle, maxLen: 200),
                "actual_window_title": Self.cleanAndRedactText(liveWindowTitle, maxLen: 200),
            ])
        }
        setAXTimeout(item.element)
        // Verify element still belongs to the snapshotted window.
        guard let curWin = axAttribute(item.element, kAXWindowAttribute),
              CFGetTypeID(curWin) == AXUIElementGetTypeID(),
              CFEqual(curWin, stored.windowElement) else {
            return .refusal([
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
            ])
        }
        if !secureAllowed, item.isSecure || isSecureElementOrDescendant(item.element, expectedPid: stored.pid) {
            return .refusal([
                "handoff": true,
                "reason": "secure_text_field_blocked",
                "index": Int(item.index),
            ])
        }
        let (sheet, defButtons) = collectDefaultButtons(
            for: item.element,
            window: stored.windowElement,
            expectedPid: stored.pid
        )
        if currentJob?.batchUntil != nil && (sheet != nil || batchDialog(stored)) {
            return .refusal(["handoff": true, "reason": "ref_stale"])
        }
        let (cancelBtns, closeBtns) = collectCancelAndCloseButtons(
            sheet: sheet,
            window: stored.windowElement,
            expectedPid: stored.pid
        )
        let scopedCtx = inspectScopedContext(
            target: item.element,
            window: stored.windowElement,
            windowTitle: liveWindowTitle,
            expectedPid: stored.pid
        )
        let liveWitness = computeWitness(
            for: item.element,
            defaultButtons: defButtons,
            cancelButtons: cancelBtns,
            closeButtons: closeBtns,
            pageOrigin: scopedCtx.pageUrl,
            expectedPid: stored.pid,
            checkValueLuhn: true
        )
        if liveWitness.frameHash == "none" || !liveWitness.matchesCoreIdentity(item.witness) {
            return .refusal([
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
                "expected_frame_hash": item.witness.frameHash,
                "actual_frame_hash": liveWitness.frameHash,
            ])
        }
        if let expected = expectedWitnessHash {
            let liveHash = liveWitness.witnessHash(
                bundleId: stored.bundleId,
                teamId: stored.teamId,
                windowTitle: liveWindowTitle,
                windowStateHash: scopedCtx.windowStateHash,
                optionSpec: optionSpec
            )
            if liveHash != expected {
                return .refusal([
                    "handoff": true,
                    "reason": "ref_stale",
                    "index": Int(item.index),
                    "expected_witness_hash": expected,
                    "actual_witness_hash": liveHash,
                ])
            }
        }
        return .ok(
            liveWindowTitle: liveWindowTitle,
            liveWitness: liveWitness,
            scopedCtx: scopedCtx,
            defaultButtons: defButtons
        )
    }

    func runPress(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        index: UInt32,
        precheck: Bool,
        expectedWitnessHash: String?,
        guide: String? = nil
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let stored: StoredSnapshot
        let item: IndexedElement
        let proc: VerifiedTargetProcess
        switch try resolveVerifiedElement(spec: spec, callerKey: callerKey, snapshotId: snapshotId, index: index) {
        case .ok(let s, let i, let p):
            stored = s; item = i; proc = p
        case .evicted:
            return ["handoff": true, "reason": "snapshot_evicted", "index": Int(index)]
        case .stale:
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if guide == nil, !precheck, let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: false) {
            return yield
        }
        aimCursor(at: item.element, in: stored.windowElement, pid: proc.pid)

        // Tight check ordering: verifyLiveProcess FIRST, then preconditions + startStamp right before action.
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )
        let preRes = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash
        )
        guard case let .ok(liveWindowTitle, liveWitness, scopedCtx, _) = preRes else {
            if case let .refusal(ref) = preRes { return ref }
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if precheck {
            return inspectPayload(
                proc: proc,
                stored: stored,
                item: item,
                liveWitness: liveWitness,
                liveWindowTitle: liveWindowTitle,
                scopedCtx: scopedCtx
            )
        }
        if let guide {
            guard let cue = GuideCue(rawValue: guide), let job = currentJob, job.canGuide,
                  let id = job.guideID, expectedWitnessHash?.count == 64,
                  let frame = axFrame(item.element),
                  let (window, bounds) = resolveWindowID(pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle),
                  let ring = WitnessCapture.computeElementRing(elementFrame: frame, windowFrame: bounds)
            else { return ["handoff": true, "reason": "guide_not_allowed"] }
            let shown = DispatchQueue.main.sync {
                GuideOverlay.shared.show(window: window, pid: proc.pid, bundle: proc.bundleId,
                                         ring: ring.toDict(), cue: cue, job: job, id: id)
            }
            return shown ? ["ok": true] : ["handoff": true, "reason": "guide_not_allowed"]
        }
        let err: AXError
        switch try writeOnce(in: proc.pid, { AXUIElementPerformAction(item.element, kAXPressAction as CFString) }) {
        case .refused(let why): return why
        case .wrote(let result): err = result
        }
        if err != .success {
            return Self.writeFailed(err, ["index": Int(index)])
        }
        var out: [String: Any] = [
            "ok": true,
            "index": Int(index),
            "action": "AXPress",
            "bundle_id": proc.bundleId,
            "window_title": Self.cleanAndRedactText(liveWindowTitle, maxLen: 200),
        ]
        attachWitnessWindowHint(&out, pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle)
        return out
    }

    func runSetValue(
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
        let stored: StoredSnapshot
        let item: IndexedElement
        let proc: VerifiedTargetProcess
        switch try resolveVerifiedElement(spec: spec, callerKey: callerKey, snapshotId: snapshotId, index: index) {
        case .ok(let s, let i, let p):
            stored = s; item = i; proc = p
        case .evicted:
            return ["handoff": true, "reason": "snapshot_evicted", "index": Int(index)]
        case .stale:
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if !precheck, let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: false) {
            return yield
        }
        aimCursor(at: item.element, in: stored.windowElement, pid: proc.pid)

        // Tight check ordering: verifyLiveProcess FIRST, then preconditions + secure input + startStamp right before write.
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )
        let preRes = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash
        )
        guard case let .ok(liveWindowTitle, liveWitness, scopedCtx, _) = preRes else {
            if case let .refusal(ref) = preRes { return ref }
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if IsSecureEventInputEnabled() {
            return ["handoff": true, "reason": "secure_input_enabled"]
        }
        guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if precheck {
            return inspectPayload(
                proc: proc,
                stored: stored,
                item: item,
                liveWitness: liveWitness,
                liveWindowTitle: liveWindowTitle,
                scopedCtx: scopedCtx
            )
        }
        let err: AXError
        switch try writeOnce(in: proc.pid, {
            AXUIElementSetAttributeValue(
                item.element,
                kAXValueAttribute as CFString,
                text as CFString
            )
        }) {
        case .refused(let why): return why
        case .wrote(let result): err = result
        }
        if err != .success {
            return Self.writeFailed(err, ["index": Int(index)])
        }
        var out: [String: Any] = [
            "ok": true,
            "index": Int(index),
            "bundle_id": proc.bundleId,
            "window_title": Self.cleanAndRedactText(liveWindowTitle, maxLen: 200),
        ]
        attachWitnessWindowHint(&out, pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle)
        return out
    }

    func runSelect(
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
        let stored: StoredSnapshot
        let item: IndexedElement
        let proc: VerifiedTargetProcess
        switch try resolveVerifiedElement(spec: spec, callerKey: callerKey, snapshotId: snapshotId, index: index) {
        case .ok(let s, let i, let p):
            stored = s; item = i; proc = p
        case .evicted:
            return ["handoff": true, "reason": "snapshot_evicted", "index": Int(index)]
        case .stale:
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
        aimCursor(at: item.element, in: stored.windowElement, pid: proc.pid)

        // Tight check ordering: verifyLiveProcess FIRST, then resolve matching child option BEFORE
        // preconditions/precheck so non-AXComboBox options are witnessed and secure children fail closed early.
        _ = try HandsPolicy.verifyLiveProcess(
            pid: proc.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: proc.startStamp
        )

        var matchedChild: AXUIElement?
        var matchedChildWitness: ElementWitness?
        if let children = axAttribute(item.element, kAXChildrenAttribute) as? [AXUIElement] {
            for child in children {
                guard elementBelongsToPid(child, proc.pid) else { continue }
                setAXTimeout(child)
                let title = axString(child, kAXTitleAttribute) ?? ""
                if title == option {
                    if isSecureElementOrDescendant(child, expectedPid: proc.pid) {
                        return [
                            "handoff": true,
                            "reason": "secure_text_field_blocked",
                            "index": Int(index),
                            "option": option,
                        ]
                    }
                    matchedChild = child
                    matchedChildWitness = computeWitness(for: child, expectedPid: proc.pid)
                    break
                }
            }
        }
        if matchedChild == nil && item.witness.role != "AXComboBox" {
            return [
                "handoff": true,
                "reason": "needs_front",
                "index": Int(index),
                "option": option,
            ]
        }

        let optionSpec = matchedChildWitness?.optionSpecString() ?? ""
        let preRes = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash,
            optionSpec: optionSpec
        )
        guard case let .ok(liveWindowTitle, liveWitness, scopedCtx, _) = preRes else {
            if case let .refusal(ref) = preRes { return ref }
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
            return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
        }
        if precheck {
            return inspectPayload(
                proc: proc,
                stored: stored,
                item: item,
                liveWitness: liveWitness,
                liveWindowTitle: liveWindowTitle,
                scopedCtx: scopedCtx,
                optionWitness: matchedChildWitness
            )
        }
        if let child = matchedChild {
            guard elementBelongsToPid(child, proc.pid),
                  !isSecureElementOrDescendant(child, expectedPid: proc.pid),
                  HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
                return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
            }
            let pressErr: AXError
            switch try writeOnce(in: proc.pid, { AXUIElementPerformAction(child, kAXPressAction as CFString) }) {
            case .refused(let why): return why
            case .wrote(let result): pressErr = result
            }
            if pressErr == .success {
                var out: [String: Any] = [
                    "ok": true,
                    "index": Int(index),
                    "option": option,
                    "bundle_id": proc.bundleId,
                    "window_title": Self.cleanAndRedactText(liveWindowTitle, maxLen: 200),
                ]
                attachWitnessWindowHint(&out, pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle)
                return out
            }
            if !Self.maySetAfterPress(role: item.witness.role, pressErr) {
                return Self.writeFailed(pressErr, ["index": Int(index), "option": option])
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
            let setErr: AXError
            switch try writeOnce(in: proc.pid, {
                AXUIElementSetAttributeValue(
                    item.element,
                    kAXValueAttribute as CFString,
                    option as CFString
                )
            }) {
            case .refused(let why): return why
            case .wrote(let result): setErr = result
            }
            if setErr == .success {
                var out: [String: Any] = [
                    "ok": true,
                    "index": Int(index),
                    "option": option,
                    "bundle_id": proc.bundleId,
                    "window_title": Self.cleanAndRedactText(liveWindowTitle, maxLen: 200),
                ]
                attachWitnessWindowHint(&out, pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle)
                return out
            }
            return Self.writeFailed(setErr, ["index": Int(index), "option": option])
        }
        return [
            "handoff": true,
            "reason": "needs_front",
            "index": Int(index),
            "option": option,
        ]
    }

    /// Verifies that the app's live focused/main window equals the snapshotted window so `Menu`
    /// facts are never witnessed on window A while `AXPress` acts on window B.
    func checkMenuWindowBindingNode(
        focusedOrMain: (any AXNode)?,
        storedWindow: any AXNode,
        expectedPid: pid_t,
        path: [String]
    ) -> [String: Any]? {
        guard storedWindow.belongsToPid(expectedPid),
              let active = focusedOrMain,
              active.belongsToPid(expectedPid),
              active.isEqualNode(storedWindow)
        else {
            return ["handoff": true, "reason": "ref_stale", "path": path]
        }
        return nil
    }

    private func checkLiveMenuWindowBinding(
        appElement: AXUIElement,
        storedWindow: AXUIElement,
        expectedPid: pid_t,
        path: [String]
    ) -> [String: Any]? {
        let activeWin = focusedOrMainWindow(
            of: appElement,
            expectedPid: expectedPid,
            fallbackWindows: []
        )
        return checkMenuWindowBindingNode(
            focusedOrMain: activeWin.map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) },
            storedWindow: RealAXNode(element: storedWindow, timeoutSeconds: axTimeoutSeconds),
            expectedPid: expectedPid,
            path: path
        )
    }

    func runMenu(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        path: [String],
        precheck: Bool,
        expectedWitnessHash: String?
    ) throws -> [String: Any] {
        // Refuse Apple menu & localized Services menu immediately before touching Accessibility.
        try Self.validateMenuPath(path)
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let stored: StoredSnapshot
        let proc: VerifiedTargetProcess
        switch try resolveSnapshot(spec: spec, callerKey: callerKey, snapshotId: snapshotId) {
        case .ok(let s, let p):
            stored = s; proc = p
        case .evicted:
            return ["handoff": true, "reason": "snapshot_evicted", "path": path]
        case .stale:
            return ["handoff": true, "reason": "ref_stale", "path": path]
        }
        if !precheck, let yield = checkOwnerActivityYield(targetPid: proc.pid) { return yield }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: false) {
            return yield
        }
        defer { releaseManualAXIfUnused(for: procKey) }

        let targetWindow = stored.windowElement
        guard elementBelongsToPid(targetWindow, proc.pid) else {
            return ["handoff": true, "reason": "ref_stale", "path": path]
        }
        setAXTimeout(targetWindow)
        guard axString(targetWindow, kAXRoleAttribute) != nil else {
            return ["handoff": true, "reason": "ref_stale", "path": path]
        }
        if isWindowMinimizedFailClosed(targetWindow) {
            return ["handoff": true, "reason": "window_minimized", "path": path]
        }
        let liveWindowTitle = axString(targetWindow, kAXTitleAttribute) ?? ""
        if liveWindowTitle != stored.windowTitle {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "path": path,
                "expected_window_title": Self.cleanAndRedactText(stored.windowTitle, maxLen: 200),
                "actual_window_title": Self.cleanAndRedactText(liveWindowTitle, maxLen: 200),
            ]
        }
        if let stale = checkLiveMenuWindowBinding(
            appElement: appEl,
            storedWindow: targetWindow,
            expectedPid: proc.pid,
            path: path
        ) {
            return stale
        }
        let cleanWindowTitle = Self.cleanAndRedactText(liveWindowTitle, maxLen: 200)
        let scopedCtx = inspectScopedContext(
            target: targetWindow,
            window: targetWindow,
            windowTitle: liveWindowTitle,
            expectedPid: proc.pid
        )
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
        let witness = computeWitness(for: targetItem, expectedPid: proc.pid)
        let menuHash = witness.witnessHash(
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: liveWindowTitle,
            windowStateHash: scopedCtx.windowStateHash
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
            var out: [String: Any] = [
                "inspect": true,
                "bundle_id": proc.bundleId,
                "team_id": proc.teamId,
                "app_name": proc.localizedName,
                "window_title": cleanWindowTitle,
                "snapshot_id": stored.snapshotId,
                "path": path,
                "role": witness.role,
                "title": witness.title,
                "label": witness.label,
                "description": witness.description,
                "identifier": witness.identifier,
                "frame_hash": witness.frameHash,
                "is_default_button": false,
                "fields": scopedCtx.fields,
                "window_state_hash": scopedCtx.windowStateHash,
                "witness_hash": menuHash,
            ]
            for (k, v) in scopedFactsDict(witness: witness, scopedCtx: scopedCtx, proc: proc) {
                out[k] = v
            }
            attachWitnessWindowHint(&out, pid: proc.pid, windowElement: targetWindow, windowTitle: liveWindowTitle)
            return out
        }
        // Re-verify focused/main window binding immediately before performing AXPress (TOCTOU defense).
        if let stale = checkLiveMenuWindowBinding(
            appElement: appEl,
            storedWindow: targetWindow,
            expectedPid: proc.pid,
            path: path
        ) {
            return stale
        }
        let err: AXError
        switch try writeOnce(in: proc.pid, { AXUIElementPerformAction(targetItem, kAXPressAction as CFString) }) {
        case .refused(let why): return why
        case .wrote(let result): err = result
        }
        if err != .success {
            return Self.writeFailed(err, ["path": path])
        }
        var out: [String: Any] = ["ok": true, "path": path, "bundle_id": proc.bundleId, "window_title": cleanWindowTitle]
        attachWitnessWindowHint(&out, pid: proc.pid, windowElement: targetWindow, windowTitle: liveWindowTitle)
        return out
    }

    func runScroll(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        down: Bool
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let stored: StoredSnapshot
        let proc: VerifiedTargetProcess
        switch try resolveSnapshot(spec: spec, callerKey: callerKey, snapshotId: snapshotId) {
        case .ok(let s, let p):
            stored = s; proc = p
        case .evicted:
            return ["handoff": true, "reason": "snapshot_evicted"]
        case .stale:
            return ["handoff": true, "reason": "ref_stale"]
        }
        let targetWindow = stored.windowElement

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
        let err: AXError
        switch try writeOnce(in: proc.pid, { AXUIElementPerformAction(scrollBar, action) }) {
        case .refused(let why): return why
        case .wrote(let result): err = result
        }
        if err != .success {
            return Self.writeFailed(err)
        }
        let winTitle = axString(targetWindow, kAXTitleAttribute) ?? ""
        let cleanWinTitle = Self.cleanAndRedactText(winTitle, maxLen: 200)
        var out: [String: Any] = ["ok": true, "down": down, "bundle_id": proc.bundleId, "window_title": cleanWinTitle]
        attachWitnessWindowHint(&out, pid: proc.pid, windowElement: targetWindow, windowTitle: winTitle)
        return out
    }
}
