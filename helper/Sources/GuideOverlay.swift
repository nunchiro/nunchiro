import AppKit
import CoreGraphics

private final class GuidePanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

enum GuideCue: String {
    case look, clickHere = "click_here", typeHere = "type_here"

    var label: String {
        switch self {
        case .look: "Look here"
        case .clickHere: "Click here"
        case .typeHere: "Type here"
        }
    }
}

/// Only fixed cues and textless owner previews. All geometry is in Quartz points until the last conversion.
@MainActor
final class GuideOverlay {
    static let shared = GuideOverlay()
    var onHide: ((UInt64) -> Void)?
    private var job: ActGate.Job?
    private var panel: GuidePanel?
    private var watch: Task<Void, Never>?
    private var active: UInt64 = 0
    private var hiddenThrough: UInt64 = 0

    private init() {
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.activeSpaceDidChangeNotification, object: nil, queue: .main
        ) { _ in MainActor.assumeIsolated { GuideOverlay.shared.hide() } }
    }

    func hide(through id: UInt64? = nil) {
        if let id {
            hiddenThrough = max(hiddenThrough, id)
            if active > id { return }
        }
        watch?.cancel()
        watch = nil
        panel?.orderOut(nil)
        if panel != nil {
            panel = nil
            if let job { EscapeWatch.shared.end(job, after: 0) }
            job = nil
            onHide?(active)
        }
    }

    private static func makePanel(_ size: CGSize, cue: GuideCue?) -> GuidePanel {
        let rect = CGRect(origin: .zero, size: size)
        let panel = GuidePanel(contentRect: rect, styleMask: [.borderless, .nonactivatingPanel],
                               backing: .buffered, defer: true)
        panel.level = .floating
        panel.ignoresMouseEvents = true
        panel.sharingType = .none
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.collectionBehavior = [.transient, .ignoresCycle]
        let ring = NSView(frame: rect)
        ring.wantsLayer = true
        ring.layer?.borderWidth = 3
        ring.layer?.borderColor = (cue == nil ? NSColor.gray : NSColor.controlAccentColor).cgColor
        ring.layer?.cornerRadius = 6
        if let cue {
            let label = NSTextField(labelWithString: cue.label)
            label.font = .boldSystemFont(ofSize: 12)
            label.textColor = .white
            label.drawsBackground = true
            label.backgroundColor = .black
            label.sizeToFit()
            label.setFrameOrigin(CGPoint(x: 3, y: 3))
            ring.addSubview(label)
        }
        panel.contentView = ring
        return panel
    }

    /// WindowServer orders this list front to back. Reject missing geometry, other Spaces and any
    /// overlap above the target, including a sheet belonging to the same process.
    private static func visible(_ windows: [[String: Any]], window: UInt32, pid: Int32,
                                ring: CGRect, size: CGSize, ignoring: UInt32 = 0) -> CGRect? {
        guard window != 0, pid > 0, !ring.isEmpty, CGRect(origin: .zero, size: size).contains(ring) else { return nil }
        var above = [CGRect]()
        for row in windows {
            guard let id = (row[kCGWindowNumber as String] as? NSNumber)?.uint32Value else { return nil }
            if id == ignoring { continue }
            guard let raw = row[kCGWindowBounds as String] as? NSDictionary,
                  let frame = CGRect(dictionaryRepresentation: raw) else { return nil }
            if id == window {
                guard (row[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid,
                      abs(frame.width - size.width) < 1, abs(frame.height - size.height) < 1 else { return nil }
                let target = ring.offsetBy(dx: frame.minX, dy: frame.minY)
                return above.contains(where: { $0.intersects(target) }) ? nil : target
            }
            if (row[kCGWindowAlpha as String] as? NSNumber)?.doubleValue != 0 { above.append(frame) }
        }
        return nil
    }

    func preview(_ args: [String: Any]) -> Bool {
        guard let pid = (args["pid"] as? NSNumber)?.int32Value,
              let window = (args["window"] as? NSNumber)?.uint32Value,
              let ring = args["ring"] as? [String: Double],
              let bundle = args["bundle_id"] as? String,
              let running = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier,
              HandsPolicy.asciiEqualIgnoreCase(running, bundle),
              let stamp = HandsPolicy.processStartStamp(pid: pid),
              args["pid_start_stamp"] as? String == "\(stamp.sec).\(stamp.usec)",
              let id = (args["guide_id"] as? NSNumber)?.uint64Value else { return false }
        let job = ActGate.shared.open(verb: "preview", args: args)
        return show(window: window, pid: pid, bundle: bundle, ring: ring, cue: nil, job: job, id: id)
    }

    func show(window: UInt32, pid: Int32, bundle: String, ring: [String: Double],
              cue: GuideCue?, job: ActGate.Job, id: UInt64) -> Bool {
        guard id > hiddenThrough, id > active, ActGate.shared.guideAllowed(job),
              let x = ring["x"], let y = ring["y"], let w = ring["w"], let h = ring["h"],
              let ww = ring["window_w"], let wh = ring["window_h"],
              let primary = NSScreen.screens.first else { return false }
        hide()
        let box = CGRect(x: x, y: y, width: w, height: h)
        let size = CGSize(width: ww, height: wh)
        func target(_ ignored: UInt32) -> CGRect? {
            let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]] ?? []
            return Self.visible(windows, window: window, pid: pid, ring: box, size: size, ignoring: ignored)
        }
        guard let rect = target(0) else { return false }
        let panel = Self.makePanel(rect.size, cue: cue)
        panel.setFrameOrigin(CGPoint(x: rect.minX, y: primary.frame.height - rect.maxY))
        guard ActGate.shared.guideAllowed(job), ActGate.lockRefusal(AXEngine.currentScreenState()) == nil else { return false }
        self.job = job
        self.panel = panel
        active = id
        panel.orderFrontRegardless()
        guard let own = UInt32(exactly: panel.windowNumber), own != 0 else {
            hide()
            return false
        }
        EscapeWatch.shared.begin(job, bundleId: bundle)
        EscapeWatch.shared.end(job, after: 5)
        let until = ProcessInfo.processInfo.systemUptime + 5
        watch = Task { @MainActor in
            while !Task.isCancelled {
                do { try await Task.sleep(for: .milliseconds(100)) } catch { return }
                guard self.active == id, !Task.isCancelled else { return }
                if ProcessInfo.processInfo.systemUptime >= until || !ActGate.shared.guideAllowed(job)
                    || target(own) != rect || !panel.isOnActiveSpace
                    || ActGate.lockRefusal(AXEngine.currentScreenState()) != nil {
                    self.hide()
                    return
                }
            }
        }
        return true
    }

    static func runSelfTest() throws {
        func check(_ ok: Bool, _ why: String) throws {
            guard ok else { throw HelperError.message("Guide overlay self-test failed: \(why)") }
        }
        let rect = CGRect(x: 0, y: 0, width: 180, height: 42)
        let panel = makePanel(rect.size, cue: nil)
        try check(panel.ignoresMouseEvents && panel.sharingType == .none && !panel.canBecomeKey
                  && !panel.canBecomeMain && panel.styleMask.contains(.nonactivatingPanel)
                  && !panel.collectionBehavior.contains(.canJoinAllSpaces), "passive panel on one Space")
        try check(panel.contentView?.subviews.isEmpty == true
                  && panel.contentView?.layer?.borderColor == NSColor.gray.cgColor, "textless grey payment ring")
        try check(GuideCue(rawValue: "send") == nil, "unknown cue")
        for (raw, expected) in [("look", "Look here"), ("click_here", "Click here"), ("type_here", "Type here")] {
            let view = makePanel(rect.size, cue: GuideCue(rawValue: raw)).contentView
            try check((view?.subviews.first as? NSTextField)?.stringValue == expected, "fixed cue")
        }
        func row(_ id: Int, _ frame: CGRect) -> [String: Any] {
            [kCGWindowNumber as String: id, kCGWindowBounds as String: frame.dictionaryRepresentation,
             kCGWindowOwnerPID as String: 77]
        }
        let app = row(1, rect), cover = row(2, rect), away = row(3, rect.offsetBy(dx: 200, dy: 0))
        func seen(_ rows: [[String: Any]], ignoring: UInt32 = 0) -> Bool {
            visible(rows, window: 1, pid: 77, ring: rect, size: rect.size, ignoring: ignoring) == rect
        }
        try check(seen([away, app, cover]) && seen([cover, app], ignoring: 2), "front to back")
        try check(!seen([cover, app]) && !seen([away]) && !seen([]), "occluded, closed or off Space")
        try check(!seen([row(1, rect.insetBy(dx: 2, dy: 2))]), "window resized")
    }
}
