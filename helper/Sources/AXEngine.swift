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

    func witnessHash(
        bundleId: String,
        teamId: String,
        windowTitle: String,
        windowStateHash: String = "",
        optionSpec: String = ""
    ) -> String {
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
            isDefaultButton: isDefaultButton,
            windowStateHash: windowStateHash,
            optionSpec: optionSpec
        )
    }

    func optionSpecString() -> String {
        [role, title, label, description, identifier, frameHash, isDefaultButton ? "1" : "0"]
            .joined(separator: "\u{1f}")
    }
}

/// Pure node description used to summarize an enclosing window or sheet subtree.
struct WindowContextNode {
    let role: String
    let subrole: String
    let title: String
    let label: String
    let description: String
    let identifier: String
    let value: String?
    let isSecure: Bool
}

/// Bounded, redacted summary of an enclosing window or sheet for witness hashing and Pay detection.
struct WindowContextSummary: Equatable {
    let fields: [[String: String]]
    let windowStateHash: String
    let payContext: Bool
    let truncated: Bool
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
    // Guarded by `manualAXLock` (independent of `workerQueue`) so KillSwitch can restore
    // `AXManualAccessibility = false` immediately even while an AX verb is stuck on `workerQueue`.
    private let manualAXLock = NSLock()
    private var enabledManualAX: Set<ProcessKey> = []
    // Set immediately when KillSwitch fires (from hotkey, menu bar, control poller, or SIGTERM)
    // and checked right before every AXUIElementPerformAction / AXUIElementSetAttributeValue.
    private let killedLock = NSLock()
    private var killed = false

    private static let witnessAttachVerbs: Set<String> = [
        "press",
        "set_value",
        "select",
        "menu",
        "scroll",
    ]

    var isKilled: Bool {
        killedLock.withLock { killed }
    }

    func markKilled() {
        killedLock.withLock { killed = true }
    }

    private func ensureNotKilled() throws {
        if isKilled {
            throw HelperError.message("hands_handoff: may_have_run: kill-switch active")
        }
    }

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
        let verbObj = args["verb"] as? [String: Any]
        let verbName = verbObj?["verb"] as? String ?? ""
        if let verbObj, verbName == "screenshot" {
            return try await executeScreenshot(args: args, verbObj: verbObj)
        }
        var result: [String: Any] = try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                do {
                    let res = try self.executeOnWorker(args: args)
                    cont.resume(returning: res)
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
        let targetWindowID = result.removeValue(forKey: "_witness_window_id") as? UInt32
        let targetWindowFrame = (result.removeValue(forKey: "_witness_window_frame") as? [Double])
            .flatMap { arr -> CGRect? in
                guard arr.count == 4 else { return nil }
                return CGRect(x: arr[0], y: arr[1], width: arr[2], height: arr[3])
            }
        if !isKilled,
           result["handoff"] as? Bool != true,
           let winFrame = targetWindowFrame,
           let ring = result["element_ring"] as? [String: Double],
           let rx = ring["x"], let ry = ring["y"], let rw = ring["w"], let rh = ring["h"]
        {
            let center = CGPoint(x: winFrame.minX + rx + rw / 2.0, y: winFrame.minY + ry + rh / 2.0)
            let elLabel = (result["label"] as? String) ?? (result["title"] as? String)
            await MainActor.run {
                BotCursorOverlay.shared.show(screenPointQuartz: center, verb: verbName, label: elLabel)
            }
        }
        // Opportunistically attach on-demand PNG witness ONLY for targeted mutating/precheck verbs
        // (NEVER snapshot, windows, or apps), bound strictly to verified (bundleId, CGWindowID),
        // and only when the full serialized frame stays within CoreClient.maxFrameBytes (480 KiB).
        if Self.witnessAttachVerbs.contains(verbName),
           result["handoff"] as? Bool != true,
           !isKilled,
           let bundleId = result["bundle_id"] as? String,
           !bundleId.isEmpty,
           let winID = targetWindowID,
           winID != kCGNullWindowID,
           let winFrame = targetWindowFrame
        {
            let hasFilter = await MainActor.run {
                WitnessCapture.shared.hasCachedFilter(bundleId: bundleId, windowID: winID)
            }
            if hasFilter {
                let cap = await MainActor.run {
                    Task {
                        await WitnessCapture.shared.captureWindowPNG(
                            bundleId: bundleId,
                            windowID: winID,
                            windowFrame: winFrame,
                            allowPicker: false
                        )
                    }
                }.value
                if case let .captured(pngData, sha, w, h) = cap {
                    var candidate = result
                    candidate["png_b64"] = pngData.base64EncodedString()
                    candidate["png_sha256"] = sha
                    candidate["width"] = w
                    candidate["height"] = h
                    if Self.fitsDoneFrameBudget(candidate) {
                        result = candidate
                    }
                }
            }
        }
        return result
    }

    private static func fitsDoneFrameBudget(_ result: [String: Any]) -> Bool {
        let probe: [String: Any] = [
            "token": String(repeating: "x", count: 128),
            "request": [
                "op": "hands_done",
                "id": UInt64.max,
                "ok": true,
                "result": result,
            ],
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: probe, options: []) else {
            return false
        }
        return data.count + 1 <= CoreClient.maxFrameBytes
    }

    /// Starts a throttled single-window `SCStream` reusing ONLY a previously owner-picked,
    /// `(bundleId, pid, CGWindowID)`-verified `SCContentFilter` (never pops a picker).
    func executeLiveStreamStart(
        args: [String: Any],
        homePath: String,
        socketPath: String,
        tokenPath: String
    ) async throws -> [String: Any] {
        let prep: [String: Any] = try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                do {
                    if let handoff = self.preflightActiveDisplay() {
                        cont.resume(returning: [
                            "handoff": true,
                            "reason": "pixel_witness_unavailable",
                            "detail": handoff["detail"] ?? "No active display detected.",
                        ])
                        return
                    }
                    let spec = try self.parseTargetSpec(args: args)
                    let proc = try HandsPolicy.findAndVerifyApp(
                        bundleId: spec.bundleId,
                        expectedTeamId: spec.teamId,
                        electronHint: spec.electron,
                        allowBrowser: spec.allowBrowser
                    )
                    cont.resume(returning: [
                        "bundle_id": proc.bundleId,
                        "pid": Int32(proc.pid),
                        "start_sec": proc.startStamp.sec,
                        "start_usec": proc.startStamp.usec,
                    ])
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
        if prep["handoff"] as? Bool == true {
            return prep
        }
        guard let bundleId = prep["bundle_id"] as? String,
              let pidVal = prep["pid"] as? Int32,
              let startSec = prep["start_sec"] as? UInt64,
              let startUsec = prep["start_usec"] as? UInt64
        else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "unable to verify target app process",
            ]
        }
        let expectedWindowID: CGWindowID?
        if let rawWid = args["window_id"], !(rawWid is NSNull) {
            let parsed: UInt32?
            if let wid = rawWid as? UInt32 {
                parsed = wid
            } else if let wid = rawWid as? Int, wid >= 0, wid <= Int(UInt32.max) {
                parsed = UInt32(wid)
            } else if let num = rawWid as? NSNumber {
                let v = num.int64Value
                parsed = (v >= 0 && v <= Int64(UInt32.max)) ? UInt32(v) : nil
            } else {
                parsed = nil
            }
            guard let validWid = parsed, validWid != kCGNullWindowID else {
                return [
                    "handoff": true,
                    "reason": "pixel_witness_unavailable",
                    "detail": "invalid target window_id",
                ]
            }
            expectedWindowID = CGWindowID(validWid)
        } else {
            expectedWindowID = nil
        }
        let startStamp = ProcStartStamp(sec: startSec, usec: startUsec)
        return await MainActor.run {
            Task {
                guard let verified = WitnessCapture.shared.verifiedCachedFilter(
                    bundleId: bundleId,
                    expectedPid: pid_t(pidVal),
                    expectedStartStamp: startStamp,
                    expectedWindowID: expectedWindowID
                ) else {
                    return [
                        "handoff": true,
                        "reason": "pixel_witness_unavailable",
                        "detail": "no verified owner-picked window filter for this lease; pick a window first",
                    ] as [String: Any]
                }
                return await LiveStream.shared.start(
                    verified: verified,
                    homePath: homePath,
                    socketPath: socketPath,
                    tokenPath: tokenPath
                )
            }
        }.value
    }

    /// Executes an owner-consented `witness_pick` job (presents streamless `SCContentSharingPicker`
    /// ONLY when `allow_picker == true`, verifies live code-signed app + macOS 15.2+ window identity,
    /// caches the `SCContentFilter` for the active lease, and captures a still PNG).
    func executeWitnessPick(args: [String: Any]) async throws -> [String: Any] {
        guard args["allow_picker"] as? Bool == true else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "window sharing picker requires explicit owner consent",
            ]
        }
        let prep: [String: Any] = try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                do {
                    if let handoff = self.preflightActiveDisplay() {
                        cont.resume(returning: [
                            "handoff": true,
                            "reason": "pixel_witness_unavailable",
                            "detail": handoff["detail"] ?? "No active display detected.",
                        ])
                        return
                    }
                    let spec = try self.parseTargetSpec(args: args)
                    let proc = try HandsPolicy.findAndVerifyApp(
                        bundleId: spec.bundleId,
                        expectedTeamId: spec.teamId,
                        electronHint: spec.electron,
                        allowBrowser: spec.allowBrowser
                    )
                    cont.resume(returning: [
                        "bundle_id": proc.bundleId,
                        "pid": Int32(proc.pid),
                    ])
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
        if prep["handoff"] as? Bool == true {
            return prep
        }
        guard let bundleId = prep["bundle_id"] as? String,
              let pidVal = prep["pid"] as? Int32
        else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "unable to verify target app process",
            ]
        }
        let expectedWindowID: CGWindowID?
        if let wid = args["window_id"] as? UInt32 {
            expectedWindowID = CGWindowID(wid)
        } else if let wid = args["window_id"] as? Int, wid > 0, wid <= Int(UInt32.max) {
            expectedWindowID = CGWindowID(UInt32(wid))
        } else {
            expectedWindowID = nil
        }
        let picked = await MainActor.run {
            Task {
                await WitnessCapture.shared.pickAndCaptureWindowPNG(
                    bundleId: bundleId,
                    expectedPid: pid_t(pidVal),
                    expectedWindowID: expectedWindowID
                )
            }
        }.value
        switch picked {
        case let .captured(pngData, sha, w, h, wid, winTitle):
            return [
                "ok": true,
                "bundle_id": bundleId,
                "window_id": UInt32(wid),
                "window": winTitle,
                "window_title": winTitle,
                "png_b64": pngData.base64EncodedString(),
                "png_sha256": sha,
                "width": w,
                "height": h,
            ]
        case let .unavailable(reason, detail):
            return [
                "handoff": true,
                "reason": reason,
                "detail": detail,
            ]
        }
    }

    private func executeScreenshot(args: [String: Any], verbObj: [String: Any]) async throws -> [String: Any] {
        let windowQuery = verbObj["window"] as? String ?? ""
        let allowPicker = args["allow_picker"] as? Bool ?? false
        let prep: [String: Any] = try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                do {
                    let info = try self.prepareScreenshotTarget(args: args, windowQuery: windowQuery)
                    cont.resume(returning: info)
                } catch {
                    cont.resume(throwing: error)
                }
            }
        }
        if prep["handoff"] as? Bool == true {
            return prep
        }
        let bundleId = prep["bundle_id"] as? String ?? ""
        let windowTitle = prep["window_title"] as? String ?? windowQuery
        guard let winID = prep["window_id"] as? UInt32,
              winID != kCGNullWindowID,
              let frameArr = prep["window_frame"] as? [Double],
              frameArr.count == 4
        else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": windowTitle,
                "detail": "unable to verify target window CGWindowID",
            ]
        }
        let windowFrame = CGRect(x: frameArr[0], y: frameArr[1], width: frameArr[2], height: frameArr[3])
        let cap = await MainActor.run {
            Task {
                await WitnessCapture.shared.captureWindowPNG(
                    bundleId: bundleId,
                    windowID: winID,
                    windowFrame: windowFrame,
                    allowPicker: allowPicker
                )
            }
        }.value
        switch cap {
        case let .captured(pngData, sha, w, h):
            return [
                "ok": true,
                "bundle_id": bundleId,
                "window": windowTitle,
                "window_title": windowTitle,
                "png_b64": pngData.base64EncodedString(),
                "png_sha256": sha,
                "width": w,
                "height": h,
            ]
        case let .unavailable(reason, detail):
            return [
                "handoff": true,
                "reason": reason,
                "window": windowTitle,
                "detail": detail,
            ]
        }
    }

    private func prepareScreenshotTarget(args: [String: Any], windowQuery: String) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": windowQuery,
                "detail": handoff["detail"] ?? "No active display detected.",
            ]
        }
        let spec = try parseTargetSpec(args: args)
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        guard AXIsProcessTrusted() else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": windowQuery,
                "detail": "Accessibility permission required to verify target window bounds",
            ]
        }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        guard let (winEl, title) = findWindow(appElement: appEl, expectedPid: proc.pid, query: windowQuery) else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": windowQuery,
                "detail": "target window not found",
            ]
        }
        if isWindowMinimizedFailClosed(winEl) {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": title,
                "detail": "Target window is minimized; pixel witness unavailable.",
            ]
        }
        guard let (windowID, windowFrame) = resolveWindowID(
            pid: proc.pid,
            windowElement: winEl,
            windowTitle: title
        ) else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": title,
                "detail": "unable to uniquely bind target window CGWindowID",
            ]
        }
        return [
            "bundle_id": proc.bundleId,
            "window_title": title,
            "window_id": UInt32(windowID),
            "window_frame": [
                Double(windowFrame.origin.x),
                Double(windowFrame.origin.y),
                Double(windowFrame.size.width),
                Double(windowFrame.size.height),
            ],
        ]
    }

    /// Resolves a verified `(CGWindowID, CGRect)` for an AX window owned by `pid` using public
    /// `CGWindowListCopyWindowInfo` (matching owner PID, layer 0, and frame within 4px tolerance).
    private func resolveWindowID(
        pid: pid_t,
        windowElement: AXUIElement,
        windowTitle: String
    ) -> (CGWindowID, CGRect)? {
        guard let frame = axFrame(windowElement),
              frame.width > 0, frame.height > 0,
              frame.origin.x.isFinite, frame.origin.y.isFinite,
              frame.width.isFinite, frame.height.isFinite
        else {
            return nil
        }
        guard let list = CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]]
        else {
            return nil
        }
        let tolerance: CGFloat = 4.0
        var matches: [(CGWindowID, String?)] = []
        for entry in list {
            guard let ownerPid = (entry[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value,
                  ownerPid == pid
            else {
                continue
            }
            let layer = (entry[kCGWindowLayer as String] as? NSNumber)?.intValue ?? 0
            guard layer == 0 else { continue }
            guard let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary,
                  let bounds = CGRect(dictionaryRepresentation: boundsDict),
                  let widNum = entry[kCGWindowNumber as String] as? NSNumber
            else {
                continue
            }
            let wid = CGWindowID(widNum.uint32Value)
            guard wid != kCGNullWindowID else { continue }
            if abs(bounds.origin.x - frame.origin.x) <= tolerance
                && abs(bounds.origin.y - frame.origin.y) <= tolerance
                && abs(bounds.width - frame.width) <= tolerance
                && abs(bounds.height - frame.height) <= tolerance
            {
                let name = entry[kCGWindowName as String] as? String
                matches.append((wid, name))
            }
        }
        if matches.count == 1 {
            return (matches[0].0, frame)
        }
        if matches.count > 1, !windowTitle.isEmpty {
            let titled = matches.filter { $0.1 == windowTitle }
            if titled.count == 1 {
                return (titled[0].0, frame)
            }
        }
        return nil
    }

    private func attachWitnessWindowHint(
        _ payload: inout [String: Any],
        pid: pid_t,
        windowElement: AXUIElement,
        windowTitle: String
    ) {
        if let (wid, frame) = resolveWindowID(pid: pid, windowElement: windowElement, windowTitle: windowTitle) {
            payload["_witness_window_id"] = UInt32(wid)
            payload["_witness_window_frame"] = [
                Double(frame.origin.x),
                Double(frame.origin.y),
                Double(frame.size.width),
                Double(frame.size.height),
            ]
        }
    }

    /// Dispatches `AXManualAccessibility = false` restoration onto a detached background queue
    /// tracked by `group` so `@MainActor` never stalls against a hung Electron app.
    func dispatchEmergencyRestoreManualAX(into group: DispatchGroup) {
        markKilled()
        let tracked: Set<ProcessKey> = manualAXLock.withLock {
            let copy = enabledManualAX
            enabledManualAX.removeAll()
            return copy
        }
        for key in tracked {
            group.enter()
            DispatchQueue.global(qos: .userInteractive).async {
                defer { group.leave() }
                self.restoreManualAXIfAlive(for: key)
            }
        }
    }

    /// Time-bounded non-blocking restoration of `AXManualAccessibility = false` for any Electron
    /// targets we transitioned `false -> true`, bounded by a hard `timeoutSeconds` deadline.
    func emergencyRestoreManualAX(timeoutSeconds: Double = 1.5) {
        let group = DispatchGroup()
        dispatchEmergencyRestoreManualAX(into: group)
        _ = group.wait(timeout: .now() + timeoutSeconds)
    }

    /// Restores `AXManualAccessibility = false` for any Electron targets we transitioned
    /// `false -> true`, and clears cached snapshots. Called before helper idle exit/termination.
    func shutdownCleanup() {
        emergencyRestoreManualAX()
        workerQueue.sync {
            snapshots.removeAll()
            snapshotOrder.removeAll()
        }
    }

    // MARK: - Witness Hashing & Menu Policy (also directly exercised by live Swift self-test)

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

    private static let valueFieldRoles: Set<String> = [
        "AXTextField",
        "AXTextArea",
        "AXComboBox",
        "AXPopUpButton",
        "AXCheckBox",
        "AXRadioButton",
        "AXSlider",
        "AXDateField",
        "AXIncrementor",
        "AXSearchField",
    ]

    private static let staticTextRoles: Set<String> = [
        "AXStaticText",
        "AXHeading",
    ]

    private static func sha256Hex(_ text: String) -> String {
        let digest = SHA256.hash(data: Data(text.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    private static func cleanDisplayText(_ raw: String, maxLen: Int = 200) -> String {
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

    private static func normalizeForScan(_ raw: String) -> String {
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
        let alreadyEnabled = manualAXLock.withLock { enabledManualAX.contains(key) }
        if alreadyEnabled {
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
        if isKilled {
            return ["handoff": true, "reason": "may_have_run"]
        }
        // Record the process key BEFORE mutating AXManualAccessibility so a kill-switch firing
        // mid-call still restores it; roll back immediately if the AX attribute write fails.
        manualAXLock.withLock { _ = enabledManualAX.insert(key) }
        let err = AXUIElementSetAttributeValue(
            appElement,
            "AXManualAccessibility" as CFString,
            kCFBooleanTrue
        )
        if err != .success {
            manualAXLock.withLock { _ = enabledManualAX.remove(key) }
        } else if waitForTree {
            for _ in 0..<electronPopulateMaxAttempts {
                if isKilled || hasPopulatedElectronTree(appElement, expectedPid: proc.pid) {
                    break
                }
                Thread.sleep(forTimeInterval: electronPopulatePollInterval)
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
        let tracked = manualAXLock.withLock { enabledManualAX.contains(key) }
        guard tracked else { return }
        let stillReferenced = snapshots.values.contains {
            $0.pid == key.pid && $0.startStamp == key.startStamp
        }
        guard !stillReferenced else { return }
        manualAXLock.withLock { _ = enabledManualAX.remove(key) }
        restoreManualAXIfAlive(for: key)
    }

    private func axAttributeWithStatus(_ element: AXUIElement, _ attr: String) -> (CFTypeRef?, AXError) {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        return (err == .success ? value : nil, err)
    }

    private func axAttribute(_ element: AXUIElement, _ attr: String) -> CFTypeRef? {
        axAttributeWithStatus(element, attr).0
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

    private func defaultButton(of container: AXUIElement) -> AXUIElement? {
        guard let raw = axAttribute(container, kAXDefaultButtonAttribute),
              CFGetTypeID(raw) == AXUIElementGetTypeID() else {
            return nil
        }
        return (raw as! AXUIElement)
    }

    private func enclosingSheet(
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

    private func collectDefaultButtons(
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

    private func axDisplayValue(_ element: AXUIElement, role: String) -> String? {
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

    /// Bounded read-only walk of the enclosing window or sheet subtree (strictly matching PID and
    /// skipping `AXSecureTextField` / password / payment fields) to gather `fields`,
    /// `window_state_hash`, and `pay_context`.
    private func inspectWindowContext(
        root: AXUIElement,
        windowTitle: String,
        expectedPid: pid_t
    ) -> WindowContextSummary {
        var nodes: [WindowContextNode] = []
        var visited = 0
        var truncated = false
        let maxNodes = 400
        let maxChildrenPerNode = 128

        func isTruncatingAXError(_ err: AXError) -> Bool {
            err != .success && err != .noValue && err != .attributeUnsupported
        }

        func readStringTracked(_ el: AXUIElement, _ attr: String) -> String {
            let (raw, err) = axAttributeWithStatus(el, attr)
            if isTruncatingAXError(err) {
                truncated = true
            }
            return raw as? String ?? ""
        }

        func walk(_ el: AXUIElement, depth: Int) {
            if depth > maxTreeDepth {
                truncated = true
                return
            }
            if visited >= maxNodes {
                truncated = true
                return
            }
            guard elementBelongsToPid(el, expectedPid) else {
                truncated = true
                return
            }
            visited += 1
            setAXTimeout(el)
            if isSingleSecureElement(el) {
                return
            }
            let role = readStringTracked(el, kAXRoleAttribute)
            let subrole = readStringTracked(el, kAXSubroleAttribute)
            let rawTitle = readStringTracked(el, kAXTitleAttribute)
            let description = readStringTracked(el, kAXDescriptionAttribute)
            let help = readStringTracked(el, kAXHelpAttribute)
            let identifier = readStringTracked(el, kAXIdentifierAttribute)
            let title = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : identifier)
            let label = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : (!help.isEmpty ? help : identifier))

            let metaPaymentHint = [title, label, description, identifier]
                .contains(where: { Self.hasPaymentFieldHint($0) })
            let shouldReadValue = !metaPaymentHint
                && (Self.valueFieldRoles.contains(role) || Self.staticTextRoles.contains(role))
            let val: String?
            if shouldReadValue {
                let (_, valErr) = axAttributeWithStatus(el, kAXValueAttribute)
                if isTruncatingAXError(valErr) {
                    truncated = true
                }
                val = axDisplayValue(el, role: role)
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

            let (childrenRaw, childErr) = axAttributeWithStatus(el, kAXChildrenAttribute)
            if isTruncatingAXError(childErr) {
                truncated = true
            }
            if let children = childrenRaw as? [AXUIElement] {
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
        }

        walk(root, depth: 0)
        return Self.summarizeWindowContext(
            windowTitle: windowTitle,
            nodes: nodes,
            truncated: truncated
        )
    }

    private func computeWitness(
        for element: AXUIElement,
        defaultButtons: [AXUIElement] = []
    ) -> ElementWitness {
        let role = axString(element, kAXRoleAttribute) ?? ""
        let identifier = axString(element, kAXIdentifierAttribute) ?? ""
        let rawTitle = axString(element, kAXTitleAttribute) ?? ""
        let description = axString(element, kAXDescriptionAttribute) ?? ""
        let help = axString(element, kAXHelpAttribute) ?? ""
        let title = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : identifier)
        let label = !rawTitle.isEmpty ? rawTitle : (!description.isEmpty ? description : (!help.isEmpty ? help : identifier))
        let matchesDefault = defaultButtons.contains { CFEqual(element, $0) }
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
            frameHash: frameHash(for: element),
            isDefaultButton: isDefault
        )
    }

    private func inspectPayload(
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

    private func focusedOrMainWindow(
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
        var initialDefaultButtons: [AXUIElement] = []
        if let winBtn = defaultButton(of: windowEl), elementBelongsToPid(winBtn, proc.pid) {
            initialDefaultButtons.append(winBtn)
        }

        func walk(_ el: AXUIElement, depth: Int, activeDefaults: [AXUIElement]) -> [String: Any]? {
            if depth > maxTreeDepth { return nil }
            // Refuse out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) nodes.
            guard elementBelongsToPid(el, proc.pid) else { return nil }
            setAXTimeout(el)
            // NEVER list, read, or descend into AXSecureTextField!
            if isSingleSecureElement(el) {
                return nil
            }
            var nextDefaults = activeDefaults
            let elRole = axString(el, kAXRoleAttribute) ?? ""
            if elRole == "AXSheet",
               let sheetBtn = defaultButton(of: el),
               elementBelongsToPid(sheetBtn, proc.pid) {
                nextDefaults.append(sheetBtn)
            }
            let witness = computeWitness(for: el, defaultButtons: nextDefaults)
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
                    if let node = walk(child, depth: depth + 1, activeDefaults: nextDefaults), includeTree {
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

        let treeNode = walk(windowEl, depth: 0, activeDefaults: initialDefaultButtons)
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

    private enum PreconditionCheckResult {
        case ok(
            liveWindowTitle: String,
            liveWitness: ElementWitness,
            windowCtx: WindowContextSummary,
            defaultButtons: [AXUIElement]
        )
        case refusal([String: Any])
    }

    private func checkElementPreconditions(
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
        try ensureNotKilled()
        let action = (down ? kAXIncrementAction : kAXDecrementAction) as CFString
        let err = AXUIElementPerformAction(scrollBar, action)
        if err != .success {
            return ["handoff": true, "reason": "needs_front", "ax_error": Int(err.rawValue)]
        }
        let winTitle = axString(targetWindow, kAXTitleAttribute) ?? ""
        var out: [String: Any] = ["ok": true, "down": down, "bundle_id": proc.bundleId, "window_title": winTitle]
        attachWitnessWindowHint(&out, pid: proc.pid, windowElement: targetWindow, windowTitle: winTitle)
        return out
    }
}

private extension String {
    var nilIfEmpty: String? {
        isEmpty ? nil : self
    }
}
