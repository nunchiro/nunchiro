import AppKit
import CoreGraphics
import Foundation

/// Non-activating, click-through `NSPanel` excluded from all ScreenCaptureKit frames (`sharingType = .none`).
private final class ClickThroughCursorPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

private final class BotCursorBadgeView: NSView {
    var badgeText: String = "Hands" {
        didSet { needsDisplay = true }
    }

    override var isOpaque: Bool { false }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.clear.setFill()
        dirtyRect.fill()

        // Draw crisp synthetic pointer arrow anchored near the top-left of the panel.
        let arrow = NSBezierPath()
        let top = bounds.height - 2
        arrow.move(to: NSPoint(x: 2, y: top))
        arrow.line(to: NSPoint(x: 2, y: top - 16))
        arrow.line(to: NSPoint(x: 7, y: top - 12))
        arrow.line(to: NSPoint(x: 13, y: top - 14))
        arrow.close()

        NSColor.controlAccentColor.setFill()
        arrow.fill()
        NSColor.white.setStroke()
        arrow.lineWidth = 1.5
        arrow.stroke()

        // Draw compact verb/label pill to the right of the arrow tip.
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedSystemFont(ofSize: 11, weight: .semibold),
            .foregroundColor: NSColor.white,
        ]
        let text = badgeText as NSString
        let textSize = text.size(withAttributes: attrs)
        let pillRect = NSRect(
            x: 15,
            y: max(2, top - 24),
            width: min(bounds.width - 17, ceil(textSize.width) + 14),
            height: 20
        )
        let pill = NSBezierPath(roundedRect: pillRect, xRadius: 10, yRadius: 10)
        NSColor.controlAccentColor.withAlphaComponent(0.92).setFill()
        pill.fill()
        NSColor.white.withAlphaComponent(0.35).setStroke()
        pill.lineWidth = 1.0
        pill.stroke()

        let textRect = NSRect(
            x: pillRect.minX + 7,
            y: pillRect.minY + (pillRect.height - textSize.height) / 2,
            width: pillRect.width - 14,
            height: textSize.height
        )
        text.draw(in: textRect, withAttributes: attrs)
    }
}

/// Lightweight click-through synthetic Bot Cursor overlay displayed at target element screen
/// coordinates while a Hands verb runs, and immediately hidden on Kill-Switch, disarm, or eviction.
///
/// Always sets `sharingType = .none` so it NEVER appears inside `SCStream` or `SCScreenshotManager`
/// captures, and requires zero additional TCC permissions.
@MainActor
final class BotCursorOverlay {
    static let shared = BotCursorOverlay()

    private static let panelWidth: CGFloat = 190
    private static let panelHeight: CGFloat = 30
    private static let autoHideSeconds: UInt64 = 3

    private var panel: ClickThroughCursorPanel?
    private var badgeView: BotCursorBadgeView?
    private var autoHideTask: Task<Void, Never>?

    private init() {}

    /// Builds a configured click-through panel (also exercised directly by `--self-test`).
    fileprivate static func makePanel() -> ClickThroughCursorPanel {
        let rect = NSRect(x: 0, y: 0, width: panelWidth, height: panelHeight)
        let panel = ClickThroughCursorPanel(
            contentRect: rect,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: true
        )
        panel.ignoresMouseEvents = true
        panel.level = .floating
        panel.sharingType = .none
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .transient, .ignoresCycle]
        return panel
    }

    private func hasActiveDisplay() -> Bool {
        var displayCount: UInt32 = 0
        return CGGetActiveDisplayList(0, nil, &displayCount) == .success && displayCount > 0
    }

    /// Shows the click-through synthetic Bot Cursor pill at Quartz top-left screen coordinates.
    /// Safely no-ops on headless Macs or invalid coordinates.
    func show(screenPointQuartz point: CGPoint, verb: String, label: String? = nil) {
        guard hasActiveDisplay(),
              point.x.isFinite, point.y.isFinite,
              let primaryScreen = NSScreen.screens.first
        else {
            return
        }
        let panel: ClickThroughCursorPanel
        let view: BotCursorBadgeView
        if let existing = self.panel, let existingView = self.badgeView {
            panel = existing
            view = existingView
        } else {
            panel = Self.makePanel()
            view = BotCursorBadgeView(frame: NSRect(x: 0, y: 0, width: Self.panelWidth, height: Self.panelHeight))
            panel.contentView = view
            self.panel = panel
            self.badgeView = view
        }
        let cleanVerb = verb.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanLabel = (label ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let rawBadge = cleanLabel.isEmpty ? (cleanVerb.isEmpty ? "Hands" : cleanVerb) : "\(cleanVerb): \(cleanLabel)"
        view.badgeText = String(rawBadge.prefix(24))

        // Convert Quartz global coordinates (origin top-left of primary screen) to AppKit (bottom-left).
        let primaryHeight = primaryScreen.frame.height
        let originX = point.x - 2
        let originY = primaryHeight - point.y - (Self.panelHeight - 2)
        panel.setFrameOrigin(NSPoint(x: originX, y: originY))
        panel.orderFrontRegardless()

        autoHideTask?.cancel()
        autoHideTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: Self.autoHideSeconds * 1_000_000_000)
            if !Task.isCancelled {
                self?.hide()
            }
        }
    }

    /// Immediately hides the synthetic Bot Cursor overlay (called on Kill-Switch, disarm, or eviction).
    func hide() {
        autoHideTask?.cancel()
        autoHideTask = nil
        panel?.orderOut(nil)
    }

    /// Self-test verifying click-through, non-activating, floating, and `sharingType == .none` invariants.
    static func runSelfTest() throws {
        let p = makePanel()
        guard p.ignoresMouseEvents else {
            throw HelperError.message("BotCursorOverlay self-test failed: ignoresMouseEvents must be true")
        }
        guard !p.canBecomeKey && !p.canBecomeMain else {
            throw HelperError.message("BotCursorOverlay self-test failed: panel must never become key/main")
        }
        guard p.level == .floating else {
            throw HelperError.message("BotCursorOverlay self-test failed: panel level must be .floating")
        }
        guard p.sharingType == .none else {
            throw HelperError.message("BotCursorOverlay self-test failed: sharingType must be .none")
        }
        shared.hide()
    }
}
