import AppKit
import ApplicationServices
import Carbon
import Foundation

extension AXEngine {
    // MARK: - Element Preconditions & Act Verbs

    func checkElementPreconditions(
        stored: StoredSnapshot,
        item: IndexedElement,
        expectedWitnessHash: String? = nil,
        optionSpec: String = ""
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
                "window": stored.windowTitle,
            ])
        }
        let liveWindowTitle = axString(stored.windowElement, kAXTitleAttribute) ?? ""
        if liveWindowTitle != stored.windowTitle {
            return .refusal([
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
                "expected_window_title": stored.windowTitle,
                "actual_window_title": liveWindowTitle,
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
        if isSecureElementOrDescendant(item.element) {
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
        let liveWitness = computeWitness(for: item.element, defaultButtons: defButtons)
        if liveWitness.frameHash == "none" || liveWitness != item.witness {
            return .refusal([
                "handoff": true,
                "reason": "ref_stale",
                "index": Int(item.index),
                "expected_frame_hash": item.witness.frameHash,
                "actual_frame_hash": liveWitness.frameHash,
            ])
        }
        let windowCtx: WindowContextSummary
        if let s = sheet {
            let sheetCtx = inspectWindowContext(
                root: s,
                windowTitle: liveWindowTitle,
                expectedPid: stored.pid
            )
            let parentCtx = inspectWindowContext(
                root: stored.windowElement,
                windowTitle: liveWindowTitle,
                expectedPid: stored.pid
            )
            windowCtx = Self.mergeSheetAndParentContext(sheet: sheetCtx, parent: parentCtx)
        } else {
            windowCtx = inspectWindowContext(
                root: stored.windowElement,
                windowTitle: liveWindowTitle,
                expectedPid: stored.pid
            )
        }
        if let expected = expectedWitnessHash {
            let liveHash = liveWitness.witnessHash(
                bundleId: stored.bundleId,
                teamId: stored.teamId,
                windowTitle: liveWindowTitle,
                windowStateHash: windowCtx.windowStateHash,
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
            windowCtx: windowCtx,
            defaultButtons: defButtons
        )
    }

    func runPress(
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
        let preRes = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash
        )
        guard case let .ok(liveWindowTitle, _, windowCtx, _) = preRes else {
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
                liveWindowTitle: liveWindowTitle,
                windowCtx: windowCtx
            )
        }
        try ensureNotKilled()
        let err = AXUIElementPerformAction(item.element, kAXPressAction as CFString)
        if err != .success {
            return [
                "handoff": true,
                "reason": "needs_front",
                "ax_error": Int(err.rawValue),
                "index": Int(index),
            ]
        }
        var out: [String: Any] = [
            "ok": true,
            "index": Int(index),
            "action": "AXPress",
            "bundle_id": proc.bundleId,
            "window_title": liveWindowTitle,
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
        let preRes = checkElementPreconditions(
            stored: stored,
            item: item,
            expectedWitnessHash: expectedWitnessHash
        )
        guard case let .ok(liveWindowTitle, _, windowCtx, _) = preRes else {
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
                liveWindowTitle: liveWindowTitle,
                windowCtx: windowCtx
            )
        }
        try ensureNotKilled()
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
        var out: [String: Any] = [
            "ok": true,
            "index": Int(index),
            "bundle_id": proc.bundleId,
            "window_title": liveWindowTitle,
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
                    if isSecureElementOrDescendant(child) {
                        return [
                            "handoff": true,
                            "reason": "secure_text_field_blocked",
                            "index": Int(index),
                            "option": option,
                        ]
                    }
                    matchedChild = child
                    matchedChildWitness = computeWitness(for: child)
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
        guard case let .ok(liveWindowTitle, _, windowCtx, _) = preRes else {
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
                liveWindowTitle: liveWindowTitle,
                windowCtx: windowCtx,
                optionWitness: matchedChildWitness
            )
        }
        if let child = matchedChild {
            guard elementBelongsToPid(child, proc.pid),
                  !isSecureElementOrDescendant(child),
                  HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else {
                return ["handoff": true, "reason": "ref_stale", "index": Int(index)]
            }
            try ensureNotKilled()
            let pressErr = AXUIElementPerformAction(child, kAXPressAction as CFString)
            if pressErr == .success {
                var out: [String: Any] = [
                    "ok": true,
                    "index": Int(index),
                    "option": option,
                    "bundle_id": proc.bundleId,
                    "window_title": liveWindowTitle,
                ]
                attachWitnessWindowHint(&out, pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle)
                return out
            }
            if item.witness.role != "AXComboBox" {
                return [
                    "handoff": true,
                    "reason": "needs_front",
                    "ax_error": Int(pressErr.rawValue),
                    "index": Int(index),
                    "option": option,
                ]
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
            try ensureNotKilled()
            let setErr = AXUIElementSetAttributeValue(
                item.element,
                kAXValueAttribute as CFString,
                option as CFString
            )
            if setErr == .success {
                var out: [String: Any] = [
                    "ok": true,
                    "index": Int(index),
                    "option": option,
                    "bundle_id": proc.bundleId,
                    "window_title": liveWindowTitle,
                ]
                attachWitnessWindowHint(&out, pid: proc.pid, windowElement: stored.windowElement, windowTitle: liveWindowTitle)
                return out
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

    func runMenu(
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
        let activeWindow = focusedOrMainWindow(
            of: appEl,
            expectedPid: proc.pid,
            fallbackWindows: windows
        )
        let liveWindowTitle = activeWindow.flatMap { axString($0, kAXTitleAttribute) } ?? ""
        let windowCtx: WindowContextSummary
        if let win = activeWindow {
            windowCtx = inspectWindowContext(
                root: win,
                windowTitle: liveWindowTitle,
                expectedPid: proc.pid
            )
        } else {
            windowCtx = Self.summarizeWindowContext(windowTitle: liveWindowTitle, nodes: [])
        }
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
            windowTitle: liveWindowTitle,
            windowStateHash: windowCtx.windowStateHash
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
                "window_title": liveWindowTitle,
                "path": path,
                "role": witness.role,
                "title": witness.title,
                "label": witness.label,
                "description": witness.description,
                "identifier": witness.identifier,
                "frame_hash": witness.frameHash,
                "is_default_button": false,
                "fields": windowCtx.fields,
                "window_state_hash": windowCtx.windowStateHash,
                "pay_context": windowCtx.payContext,
                "truncated": windowCtx.truncated,
                "witness_hash": menuHash,
            ]
            if let win = activeWindow {
                attachWitnessWindowHint(&out, pid: proc.pid, windowElement: win, windowTitle: liveWindowTitle)
            }
            return out
        }
        try ensureNotKilled()
        let err = AXUIElementPerformAction(targetItem, kAXPressAction as CFString)
        if err != .success {
            return [
                "handoff": true,
                "reason": "needs_front",
                "ax_error": Int(err.rawValue),
                "path": path,
            ]
        }
        var out: [String: Any] = ["ok": true, "path": path, "bundle_id": proc.bundleId, "window_title": liveWindowTitle]
        if let win = activeWindow {
            attachWitnessWindowHint(&out, pid: proc.pid, windowElement: win, windowTitle: liveWindowTitle)
        }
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
        try ensureNotKilled()
        let action = (down ? kAXIncrementAction : kAXDecrementAction) as CFString
        let err = AXUIElementPerformAction(scrollBar, action)
        if err != .success {
            return [
                "handoff": true,
                "reason": "needs_front",
                "ax_error": Int(err.rawValue),
            ]
        }
        let winTitle = axString(targetWindow, kAXTitleAttribute) ?? ""
        var out: [String: Any] = ["ok": true, "down": down, "bundle_id": proc.bundleId, "window_title": winTitle]
        attachWitnessWindowHint(&out, pid: proc.pid, windowElement: targetWindow, windowTitle: winTitle)
        return out
    }
}
