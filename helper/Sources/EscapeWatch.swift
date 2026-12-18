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

    var onDismissPreview: ((UInt64) -> Void)?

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
        escape(front: NSWorkspace.shared.frontmostApplication?.bundleIdentifier)
    }

    private func escape(front: String?) {
        // A completed precheck lingers for a second. Only a running job or a visible cursor
        // takes precedence over the owner's ring in the same app.
        let previewFirst = guide?.job.verb == "preview" && watched?.until != nil && watched?.job.badge == false
        let candidates = previewFirst ? [guide, watched] : [watched, guide]
        guard let match = candidates.compactMap({ $0 }).first(where: {
            Self.stops(target: $0.bundleId, front: front)
        }) else { return }
        if match.job.verb == "preview" {
            guide = nil
            if let id = match.job.guideID { onDismissPreview?(id) }
            if watched == nil { rest() }
            return
        }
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

    private static func escapeDuringPreviewAndHighlight() throws {
        let watch = EscapeWatch()
        let bundle = "com.apple.TextEdit"
        var dismissed = [UInt64]()
        var stopped = [String]()
        watch.onDismissPreview = { dismissed.append($0) }
        watch.onStop = { stopped.append($0.verb) }
        func show(_ verb: String) -> ActGate.Job {
            let job = ActGate.shared.open(verb: verb, args: ["guide_id": 7])
            watch.guide = Watched(job: job, bundleId: bundle)
            return job
        }
        let preview = show("preview")
        watch.escape(front: bundle)
        guard dismissed == [7], stopped.isEmpty, !ActGate.shared.isStopped(preview) else {
            throw HelperError.message("Esc must dismiss only the owner's preview")
        }
        let check = ActGate.shared.open(verb: "press", args: ["precheck": true])
        watch.watched = Watched(job: check, bundleId: bundle, until: ProcessInfo.processInfo.systemUptime + 1)
        _ = show("preview")
        watch.escape(front: bundle)
        guard dismissed == [7, 7], stopped.isEmpty else {
            throw HelperError.message("A completed precheck must not turn preview dismissal into a stop")
        }
        watch.watched = nil
        let highlight = show("highlight")
        watch.escape(front: bundle)
        guard dismissed == [7, 7], stopped == ["highlight"], ActGate.shared.isStopped(highlight) else {
            throw HelperError.message("Esc must stop an agent highlight")
        }
        _ = show("preview")
        let press = ActGate.shared.open(verb: "press", args: [:])
        watch.watched = Watched(job: press, bundleId: bundle)
        watch.escape(front: bundle)
        guard stopped.last == "press", ActGate.shared.isStopped(press) else {
            throw HelperError.message("A preview must not mask an acting verb")
        }
    }

    static func runSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("EscapeWatch self-test failed: \(what)") }
        }
        try escapeDuringPreviewAndHighlight()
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
