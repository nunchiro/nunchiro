import AppKit
import ApplicationServices
import Carbon
import CryptoKit
import Foundation

/// Immutable witness captured at `Snapshot` time and re-verified before `Press` / `SetValue` / `Select`.
struct ElementWitness: Equatable {
    let role: String
    let subrole: String
    let title: String
    let label: String
    let linkedLabel: String
    let description: String
    let identifier: String
    let frameHash: String
    let isDefaultButton: Bool
    let isCancelButton: Bool
    let isCloseButton: Bool
    let parentRole: String
    let parentSubrole: String
    let actionId: String
    let shortcutChar: String
    let shortcutMods: Int?
    let linkSameOrigin: Bool?
    let linkHasQuery: Bool?
    let linkUrl: String?
    let linkIsFragmentOnly: Bool?
    let linkPageUrl: String?
    let targetValueLuhn: Bool

    init(
        role: String,
        subrole: String = "",
        title: String,
        label: String,
        linkedLabel: String = "",
        description: String,
        identifier: String,
        frameHash: String,
        isDefaultButton: Bool,
        isCancelButton: Bool = false,
        isCloseButton: Bool = false,
        parentRole: String = "",
        parentSubrole: String = "",
        actionId: String = "",
        shortcutChar: String = "",
        shortcutMods: Int? = nil,
        linkSameOrigin: Bool? = nil,
        linkHasQuery: Bool? = nil,
        linkUrl: String? = nil,
        linkIsFragmentOnly: Bool? = nil,
        linkPageUrl: String? = nil,
        targetValueLuhn: Bool = false
    ) {
        self.role = role
        self.subrole = subrole
        self.title = title
        self.label = label
        self.linkedLabel = linkedLabel
        self.description = description
        self.identifier = identifier
        self.frameHash = frameHash
        self.isDefaultButton = isDefaultButton
        self.isCancelButton = isCancelButton
        self.isCloseButton = isCloseButton
        self.parentRole = parentRole
        self.parentSubrole = parentSubrole
        self.actionId = actionId
        self.shortcutChar = shortcutChar
        self.shortcutMods = shortcutMods
        self.linkSameOrigin = linkSameOrigin
        self.linkHasQuery = linkHasQuery
        self.linkUrl = linkUrl
        self.linkIsFragmentOnly = linkIsFragmentOnly
        self.linkPageUrl = linkPageUrl
        self.targetValueLuhn = targetValueLuhn
    }

    /// Compares core identity fields between snapshot time and live re-verification.
    func matchesCoreIdentity(_ other: ElementWitness) -> Bool {
        role == other.role
            && subrole == other.subrole
            && title == other.title
            && label == other.label
            && description == other.description
            && identifier == other.identifier
            && frameHash == other.frameHash
            && isDefaultButton == other.isDefaultButton
    }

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
            subrole: subrole,
            title: title,
            label: label,
            linkedLabel: linkedLabel,
            description: description,
            identifier: identifier,
            frameHash: frameHash,
            isDefaultButton: isDefaultButton,
            windowStateHash: windowStateHash,
            optionSpec: optionSpec
        )
    }

    func optionSpecString() -> String {
        [role, subrole, title, label, description, identifier, frameHash, isDefaultButton ? "1" : "0"]
            .joined(separator: "\u{1f}")
    }
}

/// Structured payment-field metadata reported to the Rust safety kernel (never holds secret/card values).
struct FieldHintFact: Equatable {
    let label: String
    let id: String
    let placeholder: String
    let luhn: Bool
    let secure: Bool

    func toDict() -> [String: Any] {
        [
            "label": label,
            "id": id,
            "placeholder": placeholder,
            "luhn": luhn,
            "secure": secure,
        ]
    }
}

/// Two-pass scoped context facts returned in precheck v3 (zero policy word-lists in Swift).
struct ScopedContextSummary: Equatable {
    let containerRole: String
    let containerSubrole: String
    let containerTitle: String
    let containerPath: [[String: String]]
    let targetAncestors: [[String: String]]
    let containerRead: String
    let containerButtons: [String]
    let containerDefaultButton: String
    let containerFieldHints: [FieldHintFact]
    let containerTexts: [String]
    let containerEditableValues: [[String: String]]
    let containerValuesDigest: String
    let containerValuesCount: Int
    let containerValuesComplete: Bool
    let restRead: String
    let restFieldHints: [FieldHintFact]
    let windowInputs: [[String: String]]
    let windowInputsDigest: String
    let windowInputsComplete: Bool
    let selectedRows: [String]
    let selectedRowsCount: Int
    let selectedRowsDigest: String
    let originOuter: String
    let originInner: String
    let pageUrl: String
    let inWebContent: Bool
    let windowEdited: Bool
    let fields: [[String: String]]
    let windowStateHash: String
}

struct IndexedElement {
    let index: UInt32
    let witness: ElementWitness
    let element: AXUIElement
    let isSecure: Bool

    init(index: UInt32, witness: ElementWitness, element: AXUIElement, isSecure: Bool = false) {
        self.index = index
        self.witness = witness
        self.element = element
        self.isSecure = isSecure
    }
}

struct ProcessKey: Hashable {
    let pid: pid_t
    let startStamp: ProcStartStamp
}

struct StoredSnapshot {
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

enum SnapshotResolveResult {
    case ok(StoredSnapshot, IndexedElement, VerifiedTargetProcess)
    case evicted
    case stale
}

enum SnapshotWindowResolveResult {
    case ok(StoredSnapshot, VerifiedTargetProcess)
    case evicted
    case stale
}

enum PreconditionCheckResult {
    case ok(
        liveWindowTitle: String,
        liveWitness: ElementWitness,
        scopedCtx: ScopedContextSummary,
        defaultButtons: [AXUIElement]
    )
    case refusal([String: Any])
}

/// Pure per-caller LRU snapshot eviction tracker (4 per caller, 32 total) testable without live AX.
struct SnapshotLRUCache<Value> {
    let maxPerCaller: Int
    let maxTotal: Int
    let maxEvictedHistory: Int

    private(set) var entries: [String: (callerKey: String, value: Value)] = [:]
    private(set) var order: [String] = []
    private var evictedHistory: [(id: String, callerKey: String)] = []
    /// The snapshots behind open cards, by card. Neither cap counts or evicts them: a card waits up to 30 minutes.
    private var pins: [String: (id: String, until: TimeInterval)] = [:]
    /// A card lives 30 minutes; a pin whose card is gone without a word ends by itself.
    static var pinSeconds: TimeInterval { 31 * 60 }

    init(maxPerCaller: Int = 4, maxTotal: Int = 32, maxEvictedHistory: Int = 256) {
        self.maxPerCaller = maxPerCaller
        self.maxTotal = maxTotal
        self.maxEvictedHistory = maxEvictedHistory
    }

    @discardableResult
    mutating func insert(id: String, callerKey: String, value: Value) -> [Value] {
        entries[id] = (callerKey: callerKey, value: value)
        order.removeAll(where: { $0 == id })
        order.append(id)
        evictedHistory.removeAll(where: { $0.id == id })
        return trim(keeping: id, callerKey: callerKey)
    }

    /// Evicts what is over the caps after `callerKey` got one more ordinary snapshot.
    private mutating func trim(keeping id: String, callerKey: String) -> [Value] {
        var evicted: [Value] = []
        let pinned = Set(pins.values.map(\.id))
        // 1. Evict this caller's own oldest snapshots first whenever caller exceeds `maxPerCaller`.
        while order.filter({ entries[$0]?.callerKey == callerKey && !pinned.contains($0) }).count > maxPerCaller {
            guard let idx = order.firstIndex(where: { entries[$0]?.callerKey == callerKey && !pinned.contains($0) }) else {
                break
            }
            let evictedId = order.remove(at: idx)
            if let removed = entries.removeValue(forKey: evictedId) {
                recordEvicted(id: evictedId, callerKey: removed.callerKey)
                evicted.append(removed.value)
            }
        }

        // 2. Enforce global total cap: evict the inserting caller's own oldest entry first
        // before touching another caller's entries.
        while order.filter({ !pinned.contains($0) }).count > maxTotal {
            let free = order.indices.filter { !pinned.contains(order[$0]) }
            guard let evictIdx = free.first(where: { order[$0] != id && entries[order[$0]]?.callerKey == callerKey })
                ?? free.first
            else { break }
            let evictedId = order.remove(at: evictIdx)
            if let removed = entries.removeValue(forKey: evictedId) {
                recordEvicted(id: evictedId, callerKey: removed.callerKey)
                evicted.append(removed.value)
            }
        }
        return evicted
    }

    /// Keeps `id` for the card. `false` when it is not here any more.
    @discardableResult
    mutating func pin(id: String, callerKey: String, cardId: String, now: TimeInterval) -> Bool {
        guard lookup(id: id, callerKey: callerKey) != nil else { return false }
        pins[cardId] = (id: id, until: now + Self.pinSeconds)
        return true
    }

    /// The card is closed: its snapshot is an ordinary one again, and may go at once. Returns what went.
    mutating func unpin(cardId: String) -> [Value] {
        guard let id = pins.removeValue(forKey: cardId)?.id, let entry = entries[id] else { return [] }
        return trim(keeping: id, callerKey: entry.callerKey)
    }

    /// Lets the pins of forgotten cards go. `true` while an open card still needs its snapshot.
    mutating func hasPins(now: TimeInterval) -> Bool {
        pins = pins.filter { now < $0.value.until }
        return !pins.isEmpty
    }

    mutating func touch(id: String) {
        guard entries[id] != nil else { return }
        order.removeAll(where: { $0 == id })
        order.append(id)
    }

    func lookup(id: String, callerKey: String) -> Value? {
        guard let item = entries[id], item.callerKey == callerKey else { return nil }
        return item.value
    }

    func wasEvicted(id: String, callerKey: String) -> Bool {
        evictedHistory.contains { $0.id == id && $0.callerKey == callerKey }
    }

    func callerCount(_ callerKey: String) -> Int {
        entries.values.reduce(0) { $0 + ($1.callerKey == callerKey ? 1 : 0) }
    }

    mutating func removeAll() {
        entries.removeAll()
        order.removeAll()
        pins.removeAll()
        evictedHistory.removeAll()
    }

    private mutating func recordEvicted(id: String, callerKey: String) {
        evictedHistory.append((id: id, callerKey: callerKey))
        if evictedHistory.count > maxEvictedHistory {
            evictedHistory.removeFirst(evictedHistory.count - maxEvictedHistory)
        }
    }
}

/// Closed `AXUIElement` verb engine running on a dedicated background worker queue so the helper's
/// main RunLoop stays completely free and responsive for instant kill-switch exit.
final class AXEngine: @unchecked Sendable {
    static let shared = AXEngine()

    let workerQueue = DispatchQueue(
        label: "dev.nunchiro.hands.ax-worker",
        qos: .userInitiated
    )
    let axTimeoutSeconds: Float = 3.0
    let maxSnapshotsPerCaller = 4
    let maxTotalSnapshots = 32
    let maxTreeDepth = 48
    let maxSemanticTreeDepth = 20
    let maxVisitedNodes = 4000
    let maxIndexedElements = 800
    let maxSnapshotSeconds: Double = 1.5
    let maxSnapshotReplyBytes = 400 * 1024
    let maxContainerNodes = 1500
    let maxContainerSeconds: Double = 0.4
    let maxRestNodes = 4000
    let maxRestSeconds: Double = 0.4
    let maxOutsideSiblingErrors = 16
    let electronPopulateMaxAttempts = 10
    let electronPopulatePollInterval: TimeInterval = 0.04

    // Accessed exclusively on `workerQueue`.
    /// The verb that runs now.
    private(set) var currentJob: ActGate.Job?
    /// Where its cursor goes.
    var cursor: (point: CGPoint, windowID: CGWindowID, label: String)?
    var snapshotCache = SnapshotLRUCache<StoredSnapshot>(maxPerCaller: 4, maxTotal: 32)
    // Guarded by `manualAXLock` (independent of `workerQueue`) so KillSwitch can restore
    // `AXManualAccessibility = false` immediately even while an AX verb is stuck on `workerQueue`.
    private let manualAXLock = NSLock()
    private var enabledManualAX: Set<ProcessKey> = []

    static let witnessAttachVerbs: Set<String> = [
        "press", "highlight",
        "set_value",
        "select",
        "menu",
        "scroll",
    ]

    /// The owner stopped Hands (hotkey, menu bar, the core's stop, or SIGTERM). The one flag is the gate's.
    var isKilled: Bool {
        ActGate.shared.isClosed
    }

    func markKilled() {
        // The flag only: the clean-up that calls this must not wait for a write that holds the gate.
        ActGate.shared.shut()
    }

    func ensureNotKilled() throws {
        if isKilled {
            throw HelperError.message("hands_handoff: may_have_run: kill-switch active")
        }
    }

    static let interactiveRoles: Set<String> = [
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

    /// Pressed like controls, but their title is what the app lists (a file, a mail), not a control's label.
    static let listItemRoles: Set<String> = ["AXRow", "AXCell", "AXOutlineRow"]

    /// A tab, whose title is that of its window or page. macOS gives most of them the role of a radio button.
    static func isTabRole(_ role: String, subrole: String) -> Bool {
        role == "AXTab" || subrole == "AXTabButton"
    }

    static func isControlRole(_ role: String, subrole: String) -> Bool {
        interactiveRoles.contains(role) && !listItemRoles.contains(role) && !isTabRole(role, subrole: subrole)
    }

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

    static let secureRoleTokens: Set<String> = [
        "axsecuretextfield",
        "axpasswordfield",
    ]

    static let secureContainerRoles: Set<String> = [
        "AXRow",
        "AXCell",
        "AXOutlineRow",
        "AXComboBox",
    ]

    static let valueFieldRoles: Set<String> = [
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

    static let staticTextRoles: Set<String> = [
        "AXStaticText",
        "AXHeading",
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
        if result["inspect"] as? Bool == true, let targetWindowID {
            result["guide_window"] = targetWindowID
        }
        let targetWindowFrame = (result.removeValue(forKey: "_witness_window_frame") as? [Double])
            .flatMap { arr -> CGRect? in
                guard arr.count == 4 else { return nil }
                return CGRect(x: arr[0], y: arr[1], width: arr[2], height: arr[3])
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
            let cleanWinTitle = Self.cleanAndRedactText(winTitle, maxLen: 200)
            return [
                "ok": true,
                "bundle_id": bundleId,
                "window_id": UInt32(wid),
                "window": cleanWinTitle,
                "window_title": cleanWinTitle,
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
        let windowTitle = Self.cleanAndRedactText(prep["window_title"] as? String ?? windowQuery, maxLen: 200)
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
        let cleanQuery = Self.cleanAndRedactText(windowQuery, maxLen: 200)
        if let handoff = preflightActiveDisplay() {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": cleanQuery,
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
                "window": cleanQuery,
                "detail": "Accessibility permission required to verify target window bounds",
            ]
        }
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        guard let (winEl, title, _) = findWindow(appElement: appEl, expectedPid: proc.pid, query: windowQuery) else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": cleanQuery,
                "detail": "target window not found",
            ]
        }
        let cleanTitle = Self.cleanAndRedactText(title, maxLen: 200)
        if isWindowMinimizedFailClosed(winEl) {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "window": cleanTitle,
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
                "window": cleanTitle,
                "detail": "unable to uniquely bind target window CGWindowID",
            ]
        }
        return [
            "bundle_id": proc.bundleId,
            "window_title": cleanTitle,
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
    func resolveWindowID(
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

    func attachWitnessWindowHint(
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
            snapshotCache.removeAll()
        }
    }

    // MARK: - Worker Dispatch

    func executeOnWorker(args: [String: Any]) throws -> [String: Any] {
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
        let job = ActGate.shared.open(verb: verbName, args: args)
        currentJob = job
        cursor = nil
        defer { currentJob = nil }
        if Self.witnessAttachVerbs.contains(verbName) {
            if let locked = ActGate.lockRefusal(Self.currentScreenState()) { return locked }
            EscapeWatch.shared.begin(job, bundleId: args["expected_bundle_id"] as? String ?? "")
        }
        defer {
            // A check is the first half of one action: the watch goes on until the second half is here.
            EscapeWatch.shared.end(job, after: job.canGuide ? 5 : (job.badge ? BotCursorOverlay.visibleSeconds : 1))
        }

        do {
            switch verbName {
            case "handoff":
                let reason = verbObj["reason"] as? String ?? "handoff_requested"
                return ["handoff": true, "reason": reason]

            case "apps":
                return try runApps(args: args)

            case "windows":
                let spec = try parseTargetSpec(args: args)
                return try runWindows(spec: spec, readText: args["read_text"] as? Bool ?? false)

            case "snapshot":
                let spec = try parseTargetSpec(args: args)
                guard !callerKey.isEmpty else {
                    throw HelperError.message("hands_permission_denied: missing caller_key for snapshot")
                }
                let windowName = verbObj["window"] as? String ?? ""
                let includeTree = verbObj["tree"] as? Bool ?? false
                let readText = args["read_text"] as? Bool ?? false
                return try runSnapshot(
                    spec: spec,
                    callerKey: callerKey,
                    windowQuery: windowName,
                    includeTree: includeTree,
                    readText: readText,
                    batchSource: job.batchUntil == nil ? nil : args["snapshot_id"] as? String,
                    batchIndex: (args["container_index"] as? NSNumber)?.uint32Value
                )

            case "highlight", "press":
                let spec = try parseTargetSpec(args: args)
                let index = try requireUInt32(verbObj["index"], field: "index")
                let snapshotId = args["snapshot_id"] as? String
                return try runPress(
                    spec: spec,
                    callerKey: callerKey,
                    snapshotId: snapshotId,
                    index: index,
                    precheck: precheck,
                    expectedWitnessHash: expectedWitnessHash,
                    guide: verbName == "highlight" ? (verbObj["cue"] as? String ?? "") : nil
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
                let snapshotId = args["snapshot_id"] as? String
                return try runMenu(
                    spec: spec,
                    callerKey: callerKey,
                    snapshotId: snapshotId,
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

    /// Runs `body` as the job that the last checks before a write look at.
    func asJob<T>(_ job: ActGate.Job, _ body: () throws -> T) rethrows -> T {
        currentJob = job
        cursor = nil
        defer { currentJob = nil }
        return try body()
    }

    func parseTargetSpec(args: [String: Any]) throws -> AllowlistSpec {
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

    func requireUInt32(_ raw: Any?, field: String) throws -> UInt32 {
        if let u = raw as? UInt32 { return u }
        if let i = raw as? Int, i >= 0, i <= Int(UInt32.max) { return UInt32(i) }
        if let n = raw as? NSNumber {
            let v = n.int64Value
            if v >= 0 && v <= Int64(UInt32.max) { return UInt32(v) }
        }
        throw HelperError.message("hands_unsupported_op: invalid unsigned integer for `\(field)`")
    }

    // MARK: - Safety Guards & Snapshot Cache

    /// Headless Mac Mini preflight: refuses AX verbs cleanly when 0 displays are active.
    func preflightActiveDisplay() -> [String: Any]? {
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

    /// The refusal while the owner uses the target app, also for what they said Yes to.
    func checkOwnerActivityYield(targetPid: pid_t) -> [String: Any]? {
        ActGate.shared.ownerActive(in: targetPid, approved: currentJob?.approved == true)
    }

    func requireAccessibilityTrust() throws {
        guard AXIsProcessTrusted() else {
            throw HelperError.message("hands_permission_denied: Nunchiro Hands does not hold macOS Accessibility permission")
        }
    }

    /// Enables `AXManualAccessibility` on an Electron app ONLY if it was previously `false`,
    /// recording `(pid, startStamp)` so it stays enabled while snapshots are cached and is
    /// restored to `false` on eviction/shutdown (NEVER disabling if it was already `true`).
    func ensureElectronManualAX(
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
        let (rawManual, manualErr) = axAttributeWithStatus(appElement, "AXManualAccessibility")
        if manualErr == .success {
            let wasEnabled = (rawManual as? Bool) ?? (rawManual as? NSNumber)?.boolValue ?? true
            if wasEnabled {
                // Already enabled by VoiceOver / another assistive tool: never track or turn off.
                return nil
            }
        } else if manualErr != .noValue && manualErr != .attributeUnsupported {
            // Read error: fail closed (do not assume false or later turn off another tool's flag).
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

    func restoreManualAXIfAlive(for key: ProcessKey) {
        if NSWorkspace.shared.isVoiceOverEnabled {
            return
        }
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

    func releaseManualAXIfUnused(for key: ProcessKey) {
        let tracked = manualAXLock.withLock { enabledManualAX.contains(key) }
        guard tracked else { return }
        let stillReferenced = snapshotCache.entries.values.contains {
            $0.value.pid == key.pid && $0.value.startStamp == key.startStamp
        }
        guard !stillReferenced else { return }
        manualAXLock.withLock { _ = enabledManualAX.remove(key) }
        restoreManualAXIfAlive(for: key)
    }

    func storeSnapshot(_ snap: StoredSnapshot) {
        letGo(snapshotCache.insert(id: snap.snapshotId, callerKey: snap.callerKey, value: snap))
    }

    private func letGo(_ evicted: [StoredSnapshot]) {
        for old in evicted {
            releaseManualAXIfUnused(for: ProcessKey(pid: old.pid, startStamp: old.startStamp))
        }
    }

    /// What the core says beside the jobs: a caller was steered on, a card opened or closed. `false` for anything else.
    func control(op: String, args: [String: Any]) -> Bool {
        switch op {
        case "guide_hide":
            guard let id = args["guide_id"] as? NSNumber else { return true }
            DispatchQueue.main.async { GuideOverlay.shared.hide(through: id.uint64Value) }
        case "hands_cancel":
            guard let caller = args["caller_key"] as? String, let epoch = args["epoch"] as? NSNumber else { return true }
            ActGate.shared.cancel(callerKey: caller, below: epoch.uint64Value)
        case "snapshot_pin":
            guard let caller = args["caller_key"] as? String,
                  let id = args["snapshot_id"] as? String,
                  let card = args["card_id"] as? String
            else { return true }
            workerQueue.async {
                self.snapshotCache.pin(id: id, callerKey: caller, cardId: card, now: ProcessInfo.processInfo.systemUptime)
            }
        case "snapshot_unpin":
            guard let card = args["card_id"] as? String else { return true }
            workerQueue.async { self.letGo(self.snapshotCache.unpin(cardId: card)) }
        case "menu_status":
            let rows = MenuRow.read(args)
            DispatchQueue.main.async { KillSwitch.shared.show(rows: rows) }
        default:
            return false
        }
        return true
    }

    /// `true` while an open card needs a snapshot that only this process has.
    func hasPinnedSnapshot() -> Bool {
        workerQueue.sync { snapshotCache.hasPins(now: ProcessInfo.processInfo.systemUptime) }
    }

    func resolveSnapshot(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?
    ) throws -> SnapshotWindowResolveResult {
        guard !callerKey.isEmpty,
              let sid = snapshotId,
              !sid.isEmpty else {
            return .stale
        }
        guard let stored = snapshotCache.lookup(id: sid, callerKey: callerKey) else {
            if snapshotCache.wasEvicted(id: sid, callerKey: callerKey) {
                return .evicted
            }
            return .stale
        }
        snapshotCache.touch(id: sid)
        guard HandsPolicy.asciiEqualIgnoreCase(stored.bundleId, spec.bundleId),
              stored.teamId == spec.teamId else {
            throw HelperError.message("hands_app_not_allowed: snapshot belongs to a different app identity")
        }
        let proc = try HandsPolicy.verifyLiveProcess(
            pid: stored.pid,
            expectedBundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron || stored.electron,
            allowBrowser: spec.allowBrowser,
            expectedStartStamp: stored.startStamp
        )
        return .ok(stored, proc)
    }

    func resolveVerifiedElement(
        spec: AllowlistSpec,
        callerKey: String,
        snapshotId: String?,
        index: UInt32
    ) throws -> SnapshotResolveResult {
        guard !callerKey.isEmpty, let sid = snapshotId, !sid.isEmpty else {
            return .stale
        }
        guard let stored = snapshotCache.lookup(id: sid, callerKey: callerKey) else {
            if snapshotCache.wasEvicted(id: sid, callerKey: callerKey) {
                return .evicted
            }
            return .stale
        }
        snapshotCache.touch(id: sid)
        guard HandsPolicy.asciiEqualIgnoreCase(stored.bundleId, spec.bundleId),
              stored.teamId == spec.teamId else {
            throw HelperError.message("hands_app_not_allowed: snapshot belongs to a different app identity")
        }
        guard let item = stored.elements[index] else {
            return .stale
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
        return .ok(stored, item, proc)
    }
}

extension String {
    var nilIfEmpty: String? {
        isEmpty ? nil : self
    }
}
