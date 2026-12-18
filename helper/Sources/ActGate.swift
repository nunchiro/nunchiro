import AppKit
import ApplicationServices
import Foundation

/// The last word before a job writes: did the owner stop Hands, was the job stopped, did its session move on, is the
/// screen locked, does the owner use the app. Every write of the helper asks here right before it happens: an AX write
/// of a verb through `writeOnce`, every other write (a calendar save, a shortcut run, a removed sign-in) through
/// `write`. The owner's stop closes the gate first, in memory, before it touches the disk or the core (`stop`).
final class ActGate: @unchecked Sendable {
    static let shared = ActGate()

    struct Job {
        let callerKey: String
        /// The steering epoch the core asked this job in. 0 from a core that names none.
        let epoch: UInt64
        /// The owner said Yes to exactly this. They left the app to say it, so only their work in it now holds it back.
        let approved: Bool
        /// Set on the one job that acts, never on a check: only this one shows the cursor.
        let badge: Bool
        let verb: String
        let serial: UInt64
    }

    /// How long the owner must leave an app alone before a job acts in it.
    static let quietSeconds = 15.0

    private let lock = NSLock()
    /// The owner stopped Hands. It never opens again: the process ends.
    private var closed = false
    private var nextSerial: UInt64 = 0
    private var stoppedThrough: UInt64 = 0
    /// Jobs of a caller asked in an epoch below this do not write.
    private var floors: [String: UInt64] = [:]
    /// When the owner left an app they had just used, by pid, in system uptime.
    private var leftAt: [pid_t: TimeInterval] = [:]

    func open(verb: String, args: [String: Any]) -> Job {
        lock.withLock {
            nextSerial += 1
            return Job(
                callerKey: args["caller_key"] as? String ?? "",
                epoch: (args["steering_epoch"] as? NSNumber)?.uint64Value ?? 0,
                approved: args["approved"] as? Bool ?? false,
                badge: args["badge"] as? String == "run" && args["precheck"] as? Bool != true,
                verb: verb,
                serial: nextSerial
            )
        }
    }

    /// No write starts after this returns.
    func close() {
        lock.withLock { closed = true }
    }

    var isClosed: Bool {
        lock.withLock { closed }
    }

    /// The owner's stop, in its one order: the gate closes, then the marker goes to disk, then everything else (the
    /// core is told, the clean-up runs). A write that asks the gate while the marker is being written is refused.
    /// `marker` is nil for a stop that is not the owner's own: one the core sent is on its disk already, and a plain
    /// SIGTERM (logout, an update) is no Stop.
    static func stop(gate: ActGate = .shared, marker: (() -> Void)?, rest: () -> Void) {
        gate.close()
        marker?()
        rest()
    }

    /// Runs a write that is no AX write of a verb, unless the owner stopped Hands (or cancelled `job`). Ask it right before the write.
    func write<T>(_ what: String, job: Job? = nil, _ run: () throws -> T) throws -> T {
        try lock.withLock {
            if closed {
                throw HelperError.message("hands_handoff: kill-switch active: \(what) did not start; nothing ran")
            }
            if let job, isStoppedLocked(job) {
                throw HelperError.message("hands_handoff: step_superseded: the owner stopped it")
            }
        }
        return try run()
    }

    /// Holds the gate lock across a fast, non-blocking write so `close()` strictly serializes with
    /// it and no write can start after `close()` returns.
    func writeLocked<T>(_ what: String, job: Job? = nil, _ run: () throws -> T) throws -> T {
        try lock.withLock {
            if closed {
                throw HelperError.message("hands_handoff: kill-switch active: \(what) did not start; nothing ran")
            }
            if let job, isStoppedLocked(job) {
                throw HelperError.message("hands_handoff: step_superseded: the owner stopped it")
            }
            return try run()
        }
    }

    private static let stopped: [String: Any] = [
        "handoff": true,
        "reason": "step_superseded",
        "detail": "The owner or a new message stopped this before it reached the app; nothing ran.",
    ]

    /// The core steered the caller on: what it asked before `epoch` does not write any more.
    func cancel(callerKey: String, below epoch: UInt64) {
        lock.withLock { floors[callerKey] = max(floors[callerKey] ?? 0, epoch) }
    }

    /// Esc: the job that runs now does not write, and nothing the caller asks in the same epoch does either.
    func stop(_ job: Job) {
        lock.withLock {
            stoppedThrough = max(stoppedThrough, job.serial)
            if job.epoch > 0 {
                floors[job.callerKey] = max(floors[job.callerKey] ?? 0, job.epoch + 1)
            }
        }
    }

    func isStopped(_ job: Job) -> Bool {
        lock.withLock { isStoppedLocked(job) }
    }

    private func isStoppedLocked(_ job: Job) -> Bool {
        job.serial <= stoppedThrough || (job.epoch > 0 && job.epoch < (floors[job.callerKey] ?? 0))
    }

    /// Runs `write` only when nothing speaks against it at this moment. `screen` and `owner` (`ownerActive` for the
    /// target) are read here and not earlier: the screen can lock, and the owner can turn to the app, between a check
    /// and its write.
    func writeOnce(
        _ job: Job?,
        screen: () -> (onConsole: Bool, screenLocked: Bool) = AXEngine.currentScreenState,
        owner: () -> [String: Any]?,
        write: () -> AXError
    ) -> WriteResult {
        guard let job else {
            return .refused(["handoff": true, "reason": "no_job"])
        }
        if isClosed || isStopped(job) {
            return .refused(Self.stopped)
        }
        if let locked = Self.lockRefusal(screen()) {
            return .refused(locked)
        }
        if let yield = owner() {
            return .refused(yield)
        }
        // The last look: the checks above take time, and a stop can come during them.
        if isClosed || isStopped(job) {
            return .refused(Self.stopped)
        }
        return .wrote(write())
    }

    enum WriteResult {
        case refused([String: Any])
        case wrote(AXError)
    }

    static func lockRefusal(_ screen: (onConsole: Bool, screenLocked: Bool)) -> [String: Any]? {
        if screen.onConsole && !screen.screenLocked { return nil }
        return [
            "handoff": true,
            "reason": "screen_locked",
            "detail": "The Mac is locked or another user is on the screen; nothing ran. Try again after the owner unlocks it.",
        ]
    }

    // MARK: - The owner in the app

    /// How long to leave the app to the owner, in ms. `sinceLeft`: how long ago they left it while they were still at
    /// work in it, so a quick switch to another app does not end the quiet time.
    static func retryAfterMs(appIsFront: Bool, idle: Double, sinceLeft: Double?) -> Int? {
        guard let since = appIsFront ? idle : sinceLeft else { return nil }
        guard since < quietSeconds else { return nil }
        return Int(((quietSeconds - max(since, 0)) * 1000).rounded(.up))
    }

    private static func isFront(_ pid: pid_t) -> Bool {
        NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
    }

    private static func idleSeconds() -> Double {
        // The combined clock also counts Screen Sharing input. Our own AX writes do not move it.
        CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: CGEventType(rawValue: UInt32.max)!)
    }

    /// Answers at once and never waits: the caller decides when to come back. For an `approved` job the time since the
    /// owner left the app does not count: they left it for the card.
    func ownerActive(
        in pid: pid_t,
        approved: Bool,
        isFront: (pid_t) -> Bool = ActGate.isFront,
        idle: () -> Double = ActGate.idleSeconds
    ) -> [String: Any]? {
        let left = approved
            ? nil
            : lock.withLock { leftAt[pid] }.map { ProcessInfo.processInfo.systemUptime - $0 }
        guard let ms = Self.retryAfterMs(appIsFront: isFront(pid), idle: idle(), sinceLeft: left) else {
            return nil
        }
        return [
            "handoff": true,
            "reason": "owner_active",
            "retry_after_ms": ms,
            "detail": "The owner uses this app now; nothing ran. Try again after retry_after_ms.",
        ]
    }

    @MainActor
    func watchOwnerLeavingApps() {
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didDeactivateApplicationNotification,
            object: nil,
            queue: nil
        ) { note in
            guard let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
            self.ownerLeft(app.processIdentifier, idle: Self.idleSeconds())
        }
    }

    private func ownerLeft(_ pid: pid_t, idle: Double) {
        let now = ProcessInfo.processInfo.systemUptime
        lock.withLock {
            leftAt = leftAt.filter { now - $0.value < Self.quietSeconds }
            if idle < Self.quietSeconds { leftAt[pid] = now }
        }
    }

    // MARK: - Self-test

    static func runSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("ActGate self-test failed: \(what)") }
        }
        let gate = ActGate()
        var writes = 0
        let free = { (onConsole: true, screenLocked: false) }
        func wrote(_ job: Job, _ screen: () -> (onConsole: Bool, screenLocked: Bool)) -> String {
            switch gate.writeOnce(job, screen: screen, owner: { nil }, write: { writes += 1; return .success }) {
            case .wrote: return "wrote"
            case .refused(let why): return why["reason"] as? String ?? ""
            }
        }
        func job(_ caller: String, _ epoch: UInt64) -> Job {
            gate.open(verb: "press", args: ["caller_key": caller, "steering_epoch": NSNumber(value: epoch), "badge": "run"])
        }

        // locked_between_precheck_and_write_does_not_write
        let held = job("a", 5)
        try check(lockRefusal(free()) == nil, "an unlocked screen must pass the check")
        try check(wrote(held, { (onConsole: true, screenLocked: true) }) == "screen_locked", "a lock after the check must stop the write")
        try check(wrote(held, { (onConsole: false, screenLocked: true) }) == "screen_locked", "another user on the console must stop the write")
        try check(wrote(held, { AXEngine.parseScreenState(from: nil) }) == "screen_locked", "an unreadable screen state must stop the write")
        try check(writes == 0, "a refused write must not run")
        try check(wrote(held, free) == "wrote" && writes == 1, "an unlocked write must run")

        // A message or an Esc between the check and the write.
        gate.cancel(callerKey: "a", below: 6)
        try check(wrote(held, free) == "step_superseded", "a job from before the message must not write")
        try check(wrote(job("b", 5), free) == "wrote", "another caller is not stopped")
        try check(wrote(job("a", 6), free) == "wrote", "the new epoch writes")
        gate.cancel(callerKey: "a", below: 3)
        try check(wrote(job("a", 5), free) == "step_superseded", "an old cancel must not lower the floor")
        let running = job("a", 6)
        gate.stop(running)
        try check(wrote(running, free) == "step_superseded", "Esc stops the running job")
        try check(wrote(job("a", 6), free) == "step_superseded", "and the next one of the same epoch")
        try check(wrote(job("a", 7), free) == "wrote", "until the owner speaks")
        let old = job("c", 0)
        gate.stop(old)
        try check(wrote(old, free) == "step_superseded" && wrote(job("c", 0), free) == "wrote", "a core without epochs: Esc stops that one job")

        // A stop during the last checks: the owner's Esc, and the stop of everything.
        let late = job("e", 1)
        let stopsLate = { () -> [String: Any]? in gate.stop(late); return nil }
        if case .wrote = gate.writeOnce(late, screen: free, owner: stopsLate, write: { writes += 1; return .success }) {
            try check(false, "an Esc during the checks must stop the write")
        }

        // gate_closed_then_marker: the stop closes the gate before the marker is written and before anything else.
        let other = ActGate()
        var order: [String] = []
        let asks = { (step: String) in
            let ax = other.writeOnce(other.open(verb: "press", args: [:]), screen: free, owner: { nil }, write: { .success })
            let plain = (try? other.write("probe") { true }) ?? false
            if case .refused = ax, !plain { order.append("\(step): closed") } else { order.append("\(step): open") }
        }
        asks("before")
        stop(gate: other, marker: { asks("marker") }, rest: { asks("rest") })
        try check(order == ["before: open", "marker: closed", "rest: closed"], "the stop order was \(order)")
        try check(wrote(job("a", 7), free) == "wrote", "another gate is not closed by it")
        let closing = ActGate()
        let closesLate = { () -> [String: Any]? in closing.close(); return nil }
        var lateWrites = 0
        _ = closing.writeOnce(closing.open(verb: "press", args: [:]), screen: free, owner: closesLate, write: { lateWrites += 1; return .success })
        try check(lateWrites == 0, "a stop of everything during the checks must stop the write")
        stop(gate: closing, marker: nil, rest: {})
        try check(closing.isClosed, "a stop without a marker closes the gate too")

        // writeLocked strictly serializes with close(): close() waits for an in-flight writeLocked
        // to complete and refuses any subsequent writeLocked.
        let serialGate = ActGate()
        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        let closeDone = DispatchSemaphore(value: 0)
        nonisolated(unsafe) var closedBeforeWriteFinished = false
        let writeThread = DispatchGroup()
        writeThread.enter()
        DispatchQueue.global(qos: .userInteractive).async {
            defer { writeThread.leave() }
            _ = try? serialGate.writeLocked("serial_probe") {
                entered.signal()
                _ = release.wait(timeout: .now() + 2.0)
                closedBeforeWriteFinished = closeDone.wait(timeout: .now()) == .success
            }
        }
        try check(entered.wait(timeout: .now() + 2.0) == .success, "writeLocked entered")
        DispatchQueue.global(qos: .userInteractive).async {
            serialGate.close()
            closeDone.signal()
        }
        Thread.sleep(forTimeInterval: 0.02)
        release.signal()
        try check(writeThread.wait(timeout: .now() + 2.0) == .success, "writeLocked finished")
        try check(closeDone.wait(timeout: .now() + 2.0) == .success, "close finished after writeLocked")
        try check(!closedBeforeWriteFinished, "close() must not complete while writeLocked holds the gate lock")
        let afterClose = (try? serialGate.writeLocked("after_close") { true }) ?? false
        try check(!afterClose, "writeLocked must refuse after close()")

        // badge: "run" only on the job that acts
        try check(held.badge, "the acting job shows the cursor")
        let check1 = gate.open(verb: "press", args: ["precheck": true])
        let check2 = gate.open(verb: "press", args: ["precheck": true, "badge": "run"])
        try check(!check1.badge && !check2.badge && !gate.open(verb: "scroll", args: [:]).badge, "a check never shows the cursor")

        // owner_active_returns_without_sleep
        try check(retryAfterMs(appIsFront: true, idle: 0, sinceLeft: nil) == 15_000, "the owner types now")
        try check(retryAfterMs(appIsFront: true, idle: 14.5, sinceLeft: nil) == 500, "half a second is left")
        try check(retryAfterMs(appIsFront: true, idle: 15, sinceLeft: nil) == nil, "a quiet app is free")
        try check(retryAfterMs(appIsFront: false, idle: 0, sinceLeft: nil) == nil, "the owner works elsewhere")
        try check(retryAfterMs(appIsFront: false, idle: 0, sinceLeft: 5) == 10_000, "a quick switch does not free the app")
        gate.ownerLeft(77, idle: 1)
        gate.ownerLeft(78, idle: 60)
        let began = ProcessInfo.processInfo.systemUptime
        let told = gate.ownerActive(in: 77, approved: false)
        try check(ProcessInfo.processInfo.systemUptime - began < 0.5, "the answer must come at once")
        try check(told?["reason"] as? String == "owner_active" && (told?["retry_after_ms"] as? Int ?? 0) > 13_000, "it names the time to come back")
        try check(gate.ownerActive(in: 78, approved: false) == nil, "an app left long after the last input is free")

        // approved_run_yields_to_the_owner_in_the_app: the target is pid 77, which the owner also left a moment ago.
        let front: (pid_t) -> (pid_t) -> Bool = { front in { $0 == front } }
        let nunchiro: pid_t = 1
        for (frontPid, approved, idle, yields) in [
            (pid_t(77), true, 1.0, true),
            (77, true, 20.0, false),
            (nunchiro, true, 1.0, false),
            (nunchiro, false, 1.0, true),
        ] {
            let held = gate.ownerActive(in: 77, approved: approved, isFront: front(frontPid), idle: { idle }) != nil
            try check(held == yields, "front \(frontPid), approved \(approved), idle \(idle): yields must be \(yields)")
        }

        // owner_active_between_check_and_write_does_not_write
        let yes = gate.open(verb: "press", args: ["caller_key": "d", "steering_epoch": NSNumber(value: 1), "approved": true])
        var frontNow = nunchiro
        let owner = { gate.ownerActive(in: 77, approved: yes.approved, isFront: { $0 == frontNow }, idle: { 1 }) }
        try check(owner() == nil, "the check passes while the owner is at the card")
        let before = writes
        frontNow = 77
        if case .wrote = gate.writeOnce(yes, screen: free, owner: owner, write: { writes += 1; return .success }) {
            try check(false, "the owner came to the app before the write")
        }
        try check(writes == before, "a write the owner is in the way of must not run")
    }
}
