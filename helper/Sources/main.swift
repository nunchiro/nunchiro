import AppKit
import ApplicationServices
import Darwin
import EventKit
import Foundation

final class HandsAppDelegate: NSObject, NSApplicationDelegate {
    private let args: [String]
    private var lastActivity = Date()
    private var sigtermSource: DispatchSourceSignal?

    init(args: [String]) {
        self.args = args
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        #if NUNCHIRO_HANDS_TEST_OVERRIDE
        let idleSeconds = Double(argValue("--idle-seconds") ?? "300") ?? 300.0
        #else
        let idleSeconds = 300.0
        #endif
        guard let homePath = resolvePinnedHomePath() else {
            Self.logError("refused: unable to resolve pinned channel home from Bundle.main.bundleIdentifier")
            exit(2)
        }
        let sockPath = (homePath as NSString).appendingPathComponent("core.sock")
        let tokenPath = (homePath as NSString).appendingPathComponent("core.token")

        // Handle core-initiated SIGTERM preemption on pane-stop with time-bounded manual-AX restore.
        signal(SIGTERM, SIG_IGN)
        let termSrc = DispatchSource.makeSignalSource(signal: SIGTERM, queue: DispatchQueue.global(qos: .userInteractive))
        termSrc.setEventHandler {
            Self.performEmergencyKillSwitchExit(
                homePath: homePath,
                socketPath: sockPath,
                tokenPath: tokenPath,
                reason: "sigterm",
                notifyCore: false
            )
        }
        termSrc.resume()
        self.sigtermSource = termSrc

        MainActor.assumeIsolated {
            KillSwitch.shared.onTriggered = { reason in
                Self.performEmergencyKillSwitchExit(
                    homePath: homePath,
                    socketPath: sockPath,
                    tokenPath: tokenPath,
                    reason: reason,
                    notifyCore: true
                )
            }
        }

        MainActor.assumeIsolated {
            GuideOverlay.shared.onHide = { id in
                DispatchQueue.global().async {
                    do {
                        try Self.verifySecureHomeDirectory(homePath)
                        let client = CoreClient(socketPath: sockPath, token: try Self.readSecureToken(at: tokenPath))
                        _ = try client.send(request: ["op": "hands_guide_hidden", "guide_id": id], timeoutSeconds: 1)
                    } catch {
                        // The core also expires a guide if the helper disconnects before this acknowledgement.
                        Self.logError("could not acknowledge guide removal")
                    }
                }
            }
            KillSwitch.shared.onPause = { callers in
                BotCursorOverlay.shared.hide()
                GuideOverlay.shared.hide()
                Self.ownerStopExit(callers, homePath: homePath, socketPath: sockPath, tokenPath: tokenPath)
            }
        }

        ActGate.shared.watchOwnerLeavingApps()
        EscapeWatch.shared.onDismissPreview = { id in
            DispatchQueue.main.async { GuideOverlay.shared.hide(through: id) }
        }
        EscapeWatch.shared.onStop = { job in
            DispatchQueue.main.async { BotCursorOverlay.shared.hide(); GuideOverlay.shared.hide() }
            Self.ownerStopExit([job.callerKey], homePath: homePath, socketPath: sockPath, tokenPath: tokenPath)
        }

        Task.detached {
            await self.pollLoop(
                homePath: homePath,
                socketPath: sockPath,
                tokenPath: tokenPath,
                idleSeconds: idleSeconds
            )
            await MainActor.run {
                LiveStream.shared.emergencyStopSync()
                BotCursorOverlay.shared.hide()
                GuideOverlay.shared.hide()
                KillSwitch.shared.disarm()
                WitnessCapture.shared.clearFilters()
            }
            AXEngine.shared.shutdownCleanup()
            Self.leaveNothing()
            exit(0)
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        MainActor.assumeIsolated {
            LiveStream.shared.emergencyStopSync()
            BotCursorOverlay.shared.hide()
            GuideOverlay.shared.hide()
            KillSwitch.shared.disarm()
            WitnessCapture.shared.clearFilters()
        }
        Self.leaveNothing()
        AXEngine.shared.emergencyRestoreManualAX(timeoutSeconds: 1.5)
    }

    /// The secrets this app would leave behind: every way it ends comes through here. Only a forced kill does not.
    static func leaveNothing() {
        Vault.shared.forgetOnce()
        CopiedCode.shared.clear()
    }

    /// Runs off `AXEngine.workerQueue` when `⌃⌥⌘.`, menu bar Stop, `kill_switch_exit`, or `SIGTERM`
    /// fires: sets the atomic kill flag immediately, dispatches core notification (when triggered
    /// locally) and `AXManualAccessibility` restoration onto a detached background queue bounded
    /// by ONE hard 1.5s deadline so `@MainActor` never stalls against a hung Electron app, then
    /// exits via `Darwin._exit(0)`. The deadline runs from the first line (`ActGate.stop`), so a write
    /// that hangs while it holds the gate cannot hold up the exit either.
    private static func performEmergencyKillSwitchExit(
        homePath: String,
        socketPath: String,
        tokenPath: String,
        reason: String,
        notifyCore: Bool
    ) {
        // `notifyCore` is the owner's own stop here (hotkey, menu bar). The order is `ActGate.stop`'s: the gate shuts
        // first, so no write starts while the marker goes to disk.
        let marker = notifyCore ? { _ = StopMarker.write(homePath: homePath, reason: reason) } : nil
        ActGate.stop(exit: { Darwin._exit(0) }, marker: marker) { deadline in
            Self.endAfterStop(
                homePath: homePath, socketPath: socketPath, tokenPath: tokenPath, reason: reason,
                notifyCore: notifyCore, deadline: deadline
            )
        }
    }

    /// What a stop does after the gate is shut and the marker is written: it tells the core and cleans up, all until
    /// the stop's one `deadline`.
    private static func endAfterStop(
        homePath: String,
        socketPath: String,
        tokenPath: String,
        reason: String,
        notifyCore: Bool,
        deadline: DispatchTime
    ) {
        let group = DispatchGroup()
        // Under the deadline below: a clipboard that does not answer must not hold up a stop.
        group.enter()
        DispatchQueue.global(qos: .userInteractive).async {
            defer { group.leave() }
            Self.leaveNothing()
        }

        if notifyCore {
            group.enter()
            DispatchQueue.global(qos: .userInteractive).async {
                defer { group.leave() }
                if (try? Self.verifySecureHomeDirectory(homePath)) != nil,
                   let token = try? Self.readSecureToken(at: tokenPath)
                {
                    let client = CoreClient(socketPath: socketPath, token: token)
                    _ = try? client.send(
                        request: ["op": "hands_kill_switch", "reason": reason],
                        timeoutSeconds: 2
                    )
                }
            }
        }

        AXEngine.shared.dispatchEmergencyRestoreManualAX(into: group)

        if Thread.isMainThread {
            MainActor.assumeIsolated {
                LiveStream.shared.emergencyStopSync()
                BotCursorOverlay.shared.hide()
                GuideOverlay.shared.hide()
                KillSwitch.shared.disarm()
                WitnessCapture.shared.clearFilters()
            }
        } else {
            group.enter()
            DispatchQueue.main.async {
                defer { group.leave() }
                LiveStream.shared.emergencyStopSync()
                BotCursorOverlay.shared.hide()
                GuideOverlay.shared.hide()
                KillSwitch.shared.disarm()
                WitnessCapture.shared.clearFilters()
            }
        }

        _ = group.wait(timeout: deadline)
    }

    /// Esc, or Pause in the menu bar: the helper ends at once, as for the kill-switch, so nothing that waits or runs here
    /// writes or moves the cursor afterwards. Returns at once; the rest runs off the main thread. The core hears which
    /// chats stopped and keeps them stopped (`hands_owner_stop`), also when it starts the helper again for the others.
    /// When it cannot be told within the deadline, the stop marker stops everything instead: a stop never goes unheard.
    /// The order is the gate's (`ActGate.closeAndLeave`): the gate closes here, in memory, before this returns; then
    /// the marker goes to disk; then the core is told.
    private static func ownerStopExit(_ callers: [String], homePath: String, socketPath: String, tokenPath: String) {
        let nonce = UUID().uuidString.lowercased()
        // The marker is on disk before anything is told or waited for: if the core never hears the stop, or this process
        // dies on the way, the marker stops everything. A marker that cannot be written holds up nothing either.
        let marker: @Sendable () -> Bool = { StopMarker.write(homePath: homePath, reason: "menu_bar", nonce: nonce) }
        ActGate.shared.closeAndLeave(marker: marker) { placed, deadline in
            let group = DispatchGroup()
            let told = NSLock()
            var heard = 0
            for caller in callers {
                group.enter()
                DispatchQueue.global(qos: .userInteractive).async {
                    defer { group.leave() }
                    if Self.reportOwnerStop(caller, homePath: homePath, socketPath: socketPath, tokenPath: tokenPath) {
                        told.withLock { heard += 1 }
                    }
                }
            }
            group.enter()
            DispatchQueue.global(qos: .userInteractive).async {
                defer { group.leave() }
                Self.leaveNothing()
            }
            AXEngine.shared.dispatchEmergencyRestoreManualAX(into: group)
            group.enter()
            DispatchQueue.main.async {
                defer { group.leave() }
                LiveStream.shared.emergencyStopSync()
                BotCursorOverlay.shared.hide()
                GuideOverlay.shared.hide()
                KillSwitch.shared.disarm()
                WitnessCapture.shared.clearFilters()
            }
            _ = group.wait(timeout: deadline)
            // Counted at the deadline: a report that comes later is not waited for.
            if placed && !callers.isEmpty && told.withLock({ heard }) == callers.count {
                let path = (homePath as NSString).appendingPathComponent(StopMarker.fileName(nonce))
                _ = unlink(path)
            }
        }
    }

    /// Tells the core that the owner pressed Esc, or Pause in the menu bar, for one chat. `false`: the core did not
    /// answer.
    private static func reportOwnerStop(_ callerKey: String, homePath: String, socketPath: String, tokenPath: String) -> Bool {
        do {
            try verifySecureHomeDirectory(homePath)
            let client = CoreClient(socketPath: socketPath, token: try readSecureToken(at: tokenPath))
            _ = try client.send(request: ["op": "hands_owner_stop", "caller_key": callerKey], timeoutSeconds: 1)
            return true
        } catch {
            logError("hands_owner_stop: \(error.localizedDescription)")
            return false
        }
    }

    #if NUNCHIRO_HANDS_TEST_OVERRIDE
    private func argValue(_ flag: String) -> String? {
        guard let idx = args.firstIndex(of: flag), idx + 1 < args.count else { return nil }
        return args[idx + 1]
    }
    #endif

    private static func passwdHomeDirectory() -> String? {
        guard let pw = getpwuid(getuid()), let dirPtr = pw.pointee.pw_dir else {
            return nil
        }
        let dir = String(cString: dirPtr)
        return dir.isEmpty ? nil : dir
    }

    /// Pins the home directory strictly from `Bundle.main.bundleIdentifier`.
    /// Arbitrary `--home` / `NUNCHIRO_HOME` overrides are rejected in all production/signed builds
    /// and gated strictly behind compile-time `#if NUNCHIRO_HANDS_TEST_OVERRIDE`.
    private func resolvePinnedHomePath() -> String? {
        #if NUNCHIRO_HANDS_TEST_OVERRIDE
        if let explicit = argValue("--home"), !explicit.isEmpty {
            return explicit
        }
        if let envHome = ProcessInfo.processInfo.environment["NUNCHIRO_HOME"], !envHome.isEmpty {
            return envHome
        }
        #endif

        guard let userHome = Self.passwdHomeDirectory() else {
            return nil
        }
        guard let bundleId = Bundle.main.bundleIdentifier else {
            return nil
        }
        switch bundleId {
        case "dev.nunchiro.app.hands":
            return (userHome as NSString).appendingPathComponent(".nunchiro")
        case "dev.nunchiro.app.rc.hands":
            // Canonical RC home created by Nunchiro RC.app (`main.rs::home_for`), with fallback
            // to `~/.nunchiro-rc` if present; never falls back to release `~/.nunchiro`.
            let rcBundleHome = (userHome as NSString).appendingPathComponent(".nunchiro-dev.nunchiro.app.rc")
            let rcShortHome = (userHome as NSString).appendingPathComponent(".nunchiro-rc")
            if FileManager.default.fileExists(atPath: rcBundleHome) {
                return rcBundleHome
            }
            if FileManager.default.fileExists(atPath: rcShortHome) {
                return rcShortHome
            }
            return rcBundleHome
        default:
            return nil
        }
    }

    /// Verifies `homePath` is `0700`, owned by `getuid()`, and has zero symlinks on its path.
    static func verifySecureHomeDirectory(_ path: String) throws {
        // Walk every ancestor prefix and reject any symlink component.
        let nsPath = path as NSString
        let components = nsPath.pathComponents
        var cur = ""
        for comp in components {
            if comp == "/" {
                cur = "/"
                continue
            }
            cur = (cur as NSString).appendingPathComponent(comp)
            var st = stat()
            guard lstat(cur, &st) == 0 else {
                throw HelperError.message("home path unavailable: \(cur) errno=\(errno)")
            }
            if (st.st_mode & S_IFMT) == S_IFLNK {
                throw HelperError.message("hands_peer_untrusted: symlink on home path \(cur)")
            }
        }
        var homeSt = stat()
        guard lstat(path, &homeSt) == 0 else {
            throw HelperError.message("home directory missing errno=\(errno)")
        }
        guard (homeSt.st_mode & S_IFMT) == S_IFDIR else {
            throw HelperError.message("hands_peer_untrusted: home path is not a directory")
        }
        guard homeSt.st_uid == getuid() else {
            throw HelperError.message("hands_peer_untrusted: home directory not owned by current user")
        }
        guard (homeSt.st_mode & 0o777) == 0o700 else {
            throw HelperError.message("hands_peer_untrusted: home directory mode is not 0700")
        }
    }

    /// Reads `core.token` strictly via `O_NOFOLLOW` regular-file check owned by `getuid()`.
    static func readSecureToken(at tokenPath: String) throws -> String {
        let fd = open(tokenPath, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
        guard fd >= 0 else {
            throw HelperError.message("core.token open failed errno=\(errno)")
        }
        defer { close(fd) }
        var st = stat()
        guard fstat(fd, &st) == 0 else {
            throw HelperError.message("core.token fstat failed errno=\(errno)")
        }
        guard (st.st_mode & S_IFMT) == S_IFREG else {
            throw HelperError.message("hands_peer_untrusted: core.token is not a regular file")
        }
        guard st.st_uid == getuid() else {
            throw HelperError.message("hands_peer_untrusted: core.token owner uid mismatch")
        }
        guard st.st_size > 0 && st.st_size <= 4096 else {
            throw HelperError.message("core.token size out of bounds")
        }
        var buf = [UInt8](repeating: 0, count: Int(st.st_size))
        let n = read(fd, &buf, buf.count)
        guard n > 0 else {
            throw HelperError.message("core.token read failed")
        }
        let token = String(decoding: buf[0..<n], as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !token.isEmpty else {
            throw HelperError.message("core.token empty")
        }
        return token
    }

    private func currentVersion() -> String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.1.0"
    }

    private static func notesAutomationGranted() -> Bool {
        let bundleId = "com.apple.Notes"
        guard let data = bundleId.data(using: .utf8) else { return false }
        var desc = AEDesc()
        let createSt = data.withUnsafeBytes { raw in
            AECreateDesc(DescType(typeApplicationBundleID), raw.baseAddress, data.count, &desc)
        }
        guard createSt == noErr else { return false }
        defer { AEDisposeDesc(&desc) }
        let st = AEDeterminePermissionToAutomateTarget(
            &desc,
            AEEventClass(typeWildCard),
            AEEventID(typeWildCard),
            false
        )
        return st == noErr
    }

    private func currentGrantedCapabilities() -> [String] {
        var granted: [String] = []
        if EKEventStore.authorizationStatus(for: .event) == .fullAccess {
            granted.append("com.apple.iCal")
        }
        if EKEventStore.authorizationStatus(for: .reminder) == .fullAccess {
            granted.append("com.apple.reminders")
        }
        if Self.notesAutomationGranted() {
            granted.append("com.apple.Notes")
        }
        granted.append("com.apple.shortcuts")
        if AXIsProcessTrusted() {
            granted.append("accessibility")
        }
        return granted
    }

    private static func logError(_ message: String) {
        if let data = "nunchiro-hands: \(message)\n".data(using: .utf8) {
            FileHandle.standardError.write(data)
        }
    }

    private static func boundedDoneRequest(id: UInt64, request: [String: Any]) -> [String: Any] {
        let probe: [String: Any] = ["token": String(repeating: "x", count: 128), "request": request]
        if let data = try? JSONSerialization.data(withJSONObject: probe, options: []),
           data.count + 1 <= CoreClient.maxFrameBytes {
            return request
        }
        return [
            "op": "hands_done",
            "id": id,
            "ok": false,
            "error": "hands_payload_too_large: bridge response exceeded \(CoreClient.maxFrameBytes) byte frame limit",
        ]
    }

    /// Lightweight concurrent control poller (`control_only: true`) active while a job executes on
    /// `workerQueue` so pane-stop `kill_switch_exit` / `kill_switch_disarm` / `witness_evict`
    /// preempts immediately without stealing normal queued jobs.
    private func controlPollLoop(
        homePath: String,
        socketPath: String,
        tokenPath: String
    ) async {
        while !Task.isCancelled {
            // On the way out after Pause or Esc: no more jobs, and no poll that could take the core's look at the marker.
            if ActGate.shared.isClosed {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                continue
            }
            let token: String
            do {
                try Self.verifySecureHomeDirectory(homePath)
                token = try Self.readSecureToken(at: tokenPath)
            } catch {
                try? await Task.sleep(nanoseconds: 250_000_000)
                continue
            }
            if Task.isCancelled { return }
            let client = CoreClient(socketPath: socketPath, token: token)
            let killSwitchReady = await MainActor.run { KillSwitch.shared.isArmed }
            let pollReq: [String: Any] = [
                "op": "hands_next",
                "granted_apps": [] as [String],
                "protocol_version": CoreClient.handsProtocolVersion,
                "kill_switch_ready": killSwitchReady,
                "control_only": true,
            ]
            do {
                let reply = try client.send(request: pollReq, timeoutSeconds: 5)
                if let job = reply["job"] as? [String: Any],
                   let op = job["op"] as? String
                {
                    let jobArgs = job["args"] as? [String: Any] ?? [:]
                    if AXEngine.shared.control(op: op, args: jobArgs) {
                        continue
                    }
                    if op == "kill_switch_exit" {
                        Self.performEmergencyKillSwitchExit(
                            homePath: homePath,
                            socketPath: socketPath,
                            tokenPath: tokenPath,
                            reason: "pane_stop",
                            notifyCore: false
                        )
                    } else if op == "kill_switch_disarm" {
                        await MainActor.run {
                            LiveStream.shared.emergencyStopSync()
                            BotCursorOverlay.shared.hide()
                            GuideOverlay.shared.hide()
                            KillSwitch.shared.disarm()
                            WitnessCapture.shared.clearFilters()
                        }
                    } else if op == "witness_evict",
                              let bundleId = jobArgs["bundle_id"] as? String
                    {
                        await LiveStream.shared.stop(bundleId: bundleId)
                        await MainActor.run {
                            BotCursorOverlay.shared.hide()
                            GuideOverlay.shared.hide()
                            WitnessCapture.shared.evictFilters(forBundleId: bundleId)
                        }
                    } else if op == "live_stream_stop" {
                        let bundleId = jobArgs["bundle_id"] as? String
                        await LiveStream.shared.stop(bundleId: bundleId)
                        await MainActor.run {
                            BotCursorOverlay.shared.hide()
                            GuideOverlay.shared.hide()
                        }
                    }
                }
            } catch {
                if Task.isCancelled { return }
                try? await Task.sleep(nanoseconds: 250_000_000)
            }
        }
    }

    private static let maxConsecutiveArmedPollFailures = 10

    private func pollLoop(
        homePath: String,
        socketPath: String,
        tokenPath: String,
        idleSeconds: Double
    ) async {
        var consecutivePollFailures = 0
        while true {
            if ActGate.shared.isClosed {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                continue
            }
            let (killSwitchReady, streamActive) = await MainActor.run {
                (KillSwitch.shared.isArmed, LiveStream.shared.isActive)
            }
            // Never idle-exit while the global kill-switch is armed, a live stream is active, or an open card still
            // needs its snapshot.
            if !killSwitchReady && !streamActive && Date().timeIntervalSince(lastActivity) >= idleSeconds
                && !AXEngine.shared.hasPinnedSnapshot()
            {
                return
            }
            let token: String
            do {
                try Self.verifySecureHomeDirectory(homePath)
                token = try Self.readSecureToken(at: tokenPath)
            } catch {
                consecutivePollFailures += 1
                if killSwitchReady && consecutivePollFailures >= Self.maxConsecutiveArmedPollFailures {
                    Self.logError("core unreachable for \(consecutivePollFailures) consecutive polls while armed; disarming and exiting")
                    return
                }
                try? await Task.sleep(nanoseconds: 500_000_000)
                continue
            }
            let client = CoreClient(socketPath: socketPath, token: token)
            let pollReq: [String: Any] = [
                "op": "hands_next",
                "helper_version": currentVersion(),
                "granted_apps": currentGrantedCapabilities(),
                "protocol_version": CoreClient.handsProtocolVersion,
                "kill_switch_ready": killSwitchReady,
            ]
            do {
                let reply = try client.send(request: pollReq, timeoutSeconds: 15)
                consecutivePollFailures = 0
                if let job = reply["job"] as? [String: Any],
                   let id = job["id"] as? UInt64 ?? (job["id"] as? Int).map({ UInt64($0) }),
                   let op = job["op"] as? String {
                    lastActivity = Date()
                    if op == "kill_switch_exit" {
                        Self.performEmergencyKillSwitchExit(
                            homePath: homePath,
                            socketPath: socketPath,
                            tokenPath: tokenPath,
                            reason: "pane_stop",
                            notifyCore: false
                        )
                    }
                    let jobArgs = job["args"] as? [String: Any] ?? [:]
                    if AXEngine.shared.control(op: op, args: jobArgs) {
                        continue
                    }
                    let controlWatcher: Task<Void, Never>? = (op != "kill_switch_arm"
                        && op != "kill_switch_disarm"
                        && op != "witness_evict"
                        && op != "live_stream_stop")
                        ? Task.detached { [self] in
                            await self.controlPollLoop(
                                homePath: homePath,
                                socketPath: socketPath,
                                tokenPath: tokenPath
                            )
                        }
                        : nil
                    let rawDone = await executeJob(
                        id: id,
                        op: op,
                        args: jobArgs,
                        homePath: homePath,
                        socketPath: socketPath,
                        tokenPath: tokenPath
                    )
                    controlWatcher?.cancel()
                    let doneReq = Self.boundedDoneRequest(id: id, request: rawDone)
                    if id != 0 {
                        do {
                            _ = try client.send(request: doneReq, timeoutSeconds: 15)
                        } catch {
                            Self.logError("hands_done send failed for job \(id) (\(op)): \(error.localizedDescription)")
                        }
                    }
                    lastActivity = Date()
                }
            } catch {
                consecutivePollFailures += 1
                Self.logError("poll failed: \(error.localizedDescription)")
                if killSwitchReady && consecutivePollFailures >= Self.maxConsecutiveArmedPollFailures {
                    Self.logError("core unreachable for \(consecutivePollFailures) consecutive polls while armed; disarming and exiting")
                    return
                }
                try? await Task.sleep(nanoseconds: 500_000_000)
            }
        }
    }

    private func executeJob(
        id: UInt64,
        op: String,
        args: [String: Any],
        homePath: String,
        socketPath: String,
        tokenPath: String
    ) async -> [String: Any] {
        do {
            let result: [String: Any]
            switch op {
            case "calendar_list":
                result = try await CalendarBridge.list(args: args)
            case "calendar_get":
                result = try await CalendarBridge.get(args: args)
            case "calendar_create":
                result = try await CalendarBridge.create(args: args)
            case "calendar_move":
                result = try await CalendarBridge.move(args: args)
            case "reminders_list":
                result = try await RemindersBridge.list(args: args)
            case "reminder_add":
                result = try await RemindersBridge.add(args: args)
            case "reminder_complete":
                result = try await RemindersBridge.complete(args: args)
            case "notes_search":
                result = try await NotesBridge.search(args: args)
            case "notes_read":
                result = try await NotesBridge.read(args: args)
            case "shortcut_list":
                result = try ShortcutsBridge.list()
            case "shortcut_run":
                result = try ShortcutsBridge.run(args: args)
            case "app_identify":
                result = try AppIdentify.run(args: args)
            case "app_icon":
                result = try await AppCatalog.icon(args: args)
            case "apps_running":
                result = await ["apps": AppCatalog.running()]
            case "guide_preview":
                result = await ["ok": GuideOverlay.shared.preview(args)]
            case "hands_verb":
                result = try await AXEngine.shared.execute(args: args)
            case "sign_in_place", "sign_in_drain", "sign_in_form":
                if op == "sign_in_drain" { await GuideOverlay.shared.hide() }
                result = try await AXEngine.shared.executeSignIn(op: op, args: args)
            case "fill_look", "fill_secret":
                result = try await AXEngine.shared.executeFill(op: op, args: args)
            case let op where VaultJobs.ops.contains(op):
                result = try await VaultJobs.run(op: op, args: args)
            case "witness_pick":
                result = try await AXEngine.shared.executeWitnessPick(args: args)
            case "live_stream_start":
                result = try await AXEngine.shared.executeLiveStreamStart(
                    args: args,
                    homePath: homePath,
                    socketPath: socketPath,
                    tokenPath: tokenPath
                )
            case "live_stream_stop":
                let bundleId = args["bundle_id"] as? String
                await LiveStream.shared.stop(bundleId: bundleId)
                await MainActor.run {
                    BotCursorOverlay.shared.hide()
                    GuideOverlay.shared.hide()
                }
                result = ["active": false]
            case "kill_switch_arm":
                let armed = await MainActor.run { KillSwitch.shared.arm() }
                var out: [String: Any] = [
                    "armed": armed.armed,
                    "status": Int(armed.status),
                    "hotkey": KillSwitch.hotkeyDisplay,
                ]
                if let reason = armed.reason {
                    out["reason"] = reason
                }
                result = out
            case "kill_switch_disarm":
                await MainActor.run {
                    LiveStream.shared.emergencyStopSync()
                    BotCursorOverlay.shared.hide()
                    GuideOverlay.shared.hide()
                    KillSwitch.shared.disarm()
                    WitnessCapture.shared.clearFilters()
                }
                result = ["armed": false]
            case "witness_evict":
                if let bundleId = args["bundle_id"] as? String {
                    await LiveStream.shared.stop(bundleId: bundleId)
                    await MainActor.run {
                        BotCursorOverlay.shared.hide()
                        GuideOverlay.shared.hide()
                        WitnessCapture.shared.evictFilters(forBundleId: bundleId)
                    }
                }
                result = ["evicted": true]
            default:
                throw HelperError.message("hands_unsupported_op: unsupported bridge op `\(op)`")
            }
            return [
                "op": "hands_done",
                "id": id,
                "ok": true,
                "result": result,
            ]
        } catch {
            return [
                "op": "hands_done",
                "id": id,
                "ok": false,
                "error": error.localizedDescription,
            ]
        }
    }
}

/// The core's job ids use 63 bits. One bit lost in JSON, and the reply belongs to no job.
private func testJobIdRoundTrip() throws {
    let id: UInt64 = 0x7FFF_FFFF_0000_0001
    let wire = Data("{\"id\":\(id)}".utf8)
    let read = try JSONSerialization.jsonObject(with: wire) as? [String: Any]
    let back = try JSONSerialization.data(withJSONObject: ["id": read?["id"] as? UInt64 ?? 0])
    guard back == wire else {
        throw HelperError.message("job id round trip self-test failed: \(String(decoding: back, as: UTF8.self))")
    }
}

if CommandLine.arguments.contains("--self-test") {
    let app = NSApplication.shared
    app.setActivationPolicy(.prohibited)
    let fixturesDir: String?
    if let idx = CommandLine.arguments.firstIndex(where: { $0 == "--fixtures" || $0 == "--fixtures-dir" }), idx + 1 < CommandLine.arguments.count {
        fixturesDir = CommandLine.arguments[idx + 1]
    } else {
        fixturesDir = nil
    }
    do {
        try MainActor.assumeIsolated {
            try StopMarker.runSelfTest()
            try ActGate.runSelfTest()
            try AXEngine.runWriteFailedSelfTest()
            try EscapeWatch.runSelfTest()
            try testJobIdRoundTrip()
            try AppIdentify.runSelfTest()
            try AXEngine.runSignInSelfTest(fixturesDir: fixturesDir)
            try OneTimeCode.runSelfTest()
            try Vault.runSelfTest()
            try Vault.runCancelledJobSelfTest()
            try Vault.runStopSerializesSelfTest()
            try VaultSheet.runSelfTest()
            try AXEngine.runFillSelfTest(fixturesDir: fixturesDir)
            try AppCatalog.runSelfTest()
            try MenuRow.runSelfTest()
            try LiveStream.runSelfTest()
            try BotCursorOverlay.runSelfTest()
            try GuideOverlay.runSelfTest()
            let ring = WitnessCapture.computeElementRing(
                elementFrame: CGRect(x: 50, y: 60, width: 100, height: 40),
                windowFrame: CGRect(x: 10, y: 20, width: 200, height: 150)
            )
            guard let ring, ring.x == 40, ring.y == 40, ring.w == 100, ring.h == 40 else {
                throw HelperError.message("WitnessCapture.computeElementRing self-test failed")
            }
            guard WitnessCapture.contentRectMatchesWindowFrame(
                contentRect: CGRect(x: 0, y: 0, width: 800, height: 600),
                windowFrame: CGRect(x: 100, y: 100, width: 802, height: 598)
            ) else {
                throw HelperError.message("WitnessCapture.contentRectMatchesWindowFrame self-test failed")
            }
        }
        try AXEngine.runSelfTest(fixturesDir: fixturesDir)
        try MainActor.assumeIsolated {
            try Vault.runClosedGateSelfTest {
                try VaultSheet.runPasteboardStopRaceSelfTest()
            }
            try VaultSheet.runClosedGateSelfTest()
        }
        print("nunchiro-hands self-test: ok")
        exit(0)
    } catch {
        fputs("nunchiro-hands self-test failed: \(error.localizedDescription)\n", stderr)
        exit(1)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = HandsAppDelegate(args: CommandLine.arguments)
app.delegate = delegate
app.run()
