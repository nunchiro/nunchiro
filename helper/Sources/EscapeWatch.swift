import AppKit
import Foundation

/// Esc stops what Hands does in the app the owner looks at. It reads the key's state and takes no event away from any
/// app, so Esc still does in that app what it always does. It looks only while a verb runs or its cursor shows, and it
/// is no global stop: that is the kill-switch.
final class EscapeWatch: @unchecked Sendable {
    static let shared = EscapeWatch()

    private static let escapeKey: CGKeyCode = 53
    private static let interval: DispatchTimeInterval = .milliseconds(30)

    /// Called off the main thread when Esc stopped a job. The job does not write any more when this runs.
    var onStop: ((ActGate.Job) -> Void)?

    private struct Watched {
        let job: ActGate.Job
        let bundleId: String
        /// System uptime when the watch ends; `nil` while the verb runs.
        var until: TimeInterval?
    }

    /// Turns the key's level into presses. A key that is down when the watch starts was pressed for something else.
    struct Press {
        private var wasUp = false
        mutating func isNew(down: Bool) -> Bool {
            defer { wasUp = !down }
            return down && wasUp
        }
    }

    private let queue = DispatchQueue(label: "dev.nunchiro.hands.escape-watch", qos: .userInteractive)
    // Both only on `queue`.
    private var watched: Watched?
    // A later precheck must not displace the guide's Escape watch in a different app.
    private var guide: Watched?
    private var timer: DispatchSourceTimer?

    func begin(_ job: ActGate.Job, bundleId: String) {
        queue.async {
            let entry = Watched(job: job, bundleId: bundleId, until: nil)
            if job.canGuide { self.guide = entry } else { self.watched = entry }
            guard self.timer == nil else { return }
            var press = Press()
            let timer = DispatchSource.makeTimerSource(queue: self.queue)
            timer.schedule(deadline: .now(), repeating: Self.interval)
            timer.setEventHandler {
                let down = CGEventSource.keyState(.combinedSessionState, key: Self.escapeKey)
                self.tick(newPress: press.isNew(down: down))
            }
            self.timer = timer
            timer.resume()
        }
    }

    /// The verb is over. The watch goes on for `seconds`.
    func end(_ job: ActGate.Job, after seconds: Double) {
        queue.async {
            let until = ProcessInfo.processInfo.systemUptime + seconds
            if self.watched?.job.serial == job.serial { self.watched?.until = until }
            if self.guide?.job.serial == job.serial {
                if seconds <= 0 { self.guide = nil } else { self.guide?.until = until }
            }
        }
    }

    private func tick(newPress: Bool) {
        let now = ProcessInfo.processInfo.systemUptime
        if let until = watched?.until, now >= until { watched = nil }
        if let until = guide?.until, now >= until { guide = nil }
        guard watched != nil || guide != nil else { return rest() }
        guard newPress else { return }
        let front = NSWorkspace.shared.frontmostApplication?.bundleIdentifier
        guard let match = [watched, guide].compactMap({ $0 }).first(where: {
            Self.stops(target: $0.bundleId, front: front)
        }) else { return }
        ActGate.shared.stop(match.job)
        rest()
        onStop?(match.job)
    }

    private func rest() {
        watched = nil
        guide = nil
        timer?.cancel()
        timer = nil
    }

    /// Esc in another app, Nunchiro's own window included, closes something there and says nothing about Hands.
    static func stops(target: String, front: String?) -> Bool {
        guard let front else { return false }
        return HandsPolicy.asciiEqualIgnoreCase(front, target)
    }

    static func runSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("EscapeWatch self-test failed: \(what)") }
        }
        // esc_in_unrelated_app_is_ignored
        try check(stops(target: "com.apple.TextEdit", front: "com.apple.textedit"), "Esc in the target app stops")
        for other in ["com.apple.Safari", "dev.nunchiro.app", nil] {
            try check(!stops(target: "com.apple.TextEdit", front: other), "Esc in \(other ?? "no app") must be ignored")
        }
        var press = Press()
        let seen = [true, true, false, true, true, false, true].map { press.isNew(down: $0) }
        try check(seen == [false, false, false, true, false, false, true], "only a new press counts: \(seen)")
    }
}
