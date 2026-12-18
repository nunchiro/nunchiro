import AppKit
import Carbon
import Foundation

/// Helper-owned global kill-switch (`⌃⌥⌘.`, 0 Input Monitoring TCC) and active-lease menu bar item.
///
/// Runs strictly on `@MainActor` (main RunLoop) while AX verbs execute on `AXEngine.workerQueue`,
/// so a stuck or blocked AX verb can never delay or block hotkey preemption and process exit.
@MainActor
final class KillSwitch: NSObject {
    static let shared = KillSwitch()
    nonisolated static let hotkeyDisplay = "⌃⌥⌘."

    private var hotKeyRef: EventHotKeyRef?
    private var handlerRef: EventHandlerRef?
    private var statusItem: NSStatusItem?
    private var rows: [MenuRow] = []
    private(set) var isArmed: Bool = false

    /// Invoked on the main thread when `⌃⌥⌘.` fires or the menu bar Stop item is clicked.
    var onTriggered: ((String) -> Void)?
    /// The owner paused these sessions from the menu: none acts again before the owner's next message to it.
    var onPause: (([String]) -> Void)?

    private override init() {
        super.init()
    }

    static func fourCharCode(_ string: String) -> OSType {
        var result: OSType = 0
        for byte in string.utf8.prefix(4) {
            result = (result << 8) + OSType(byte)
        }
        return result
    }

    /// Registers Carbon `RegisterEventHotKey` for `⌃⌥⌘.` (0 Input Monitoring TCC) and displays
    /// the active-lease menu bar item. Returns `(armed: false, ...)` fail-closed on failure.
    func arm() -> (armed: Bool, status: OSStatus, reason: String?) {
        if isArmed && hotKeyRef != nil {
            ensureStatusItem()
            return (true, noErr, nil)
        }
        disarm()

        let hotKeyID = EventHotKeyID(signature: Self.fourCharCode("NCHS"), id: 1)
        var eventType = EventTypeSpec(
            eventClass: OSType(kEventClassKeyboard),
            eventKind: UInt32(kEventHotKeyPressed)
        )

        let handler: EventHandlerUPP = { _, eventRef, userData -> OSStatus in
            guard let userData else { return noErr }
            let me = Unmanaged<KillSwitch>.fromOpaque(userData).takeUnretainedValue()
            var receivedID = EventHotKeyID()
            let err = GetEventParameter(
                eventRef,
                EventParamName(kEventParamDirectObject),
                EventParamType(typeEventHotKeyID),
                nil,
                MemoryLayout<EventHotKeyID>.size,
                nil,
                &receivedID
            )
            if err == noErr && receivedID.id == 1 {
                MainActor.assumeIsolated {
                    me.trigger(reason: "hotkey")
                }
            }
            return noErr
        }

        let installStatus = InstallEventHandler(
            GetApplicationEventTarget(),
            handler,
            1,
            &eventType,
            Unmanaged.passUnretained(self).toOpaque(),
            &handlerRef
        )
        guard installStatus == noErr else {
            disarm()
            return (false, installStatus, "install_event_handler_failed_\(installStatus)")
        }

        let regStatus = RegisterEventHotKey(
            UInt32(kVK_ANSI_Period),
            UInt32(controlKey | optionKey | cmdKey),
            hotKeyID,
            GetApplicationEventTarget(),
            0,
            &hotKeyRef
        )
        guard regStatus == noErr else {
            disarm()
            return (false, regStatus, "hotkey_registration_failed_\(regStatus)")
        }

        isArmed = true
        ensureStatusItem()
        return (true, noErr, nil)
    }

    /// Cleanly unregisters the Carbon hotkey and removes the active-lease menu bar item.
    func disarm() {
        if let ref = hotKeyRef {
            UnregisterEventHotKey(ref)
            hotKeyRef = nil
        }
        if let h = handlerRef {
            RemoveEventHandler(h)
            handlerRef = nil
        }
        if let item = statusItem {
            NSStatusBar.system.removeStatusItem(item)
            statusItem = nil
        }
        isArmed = false
    }

    /// Non-destructive registration and unregistration round-trip check for self-tests.
    static func testHotkeyRoundTrip() -> (status: OSStatus, ok: Bool) {
        var ref: EventHotKeyRef?
        let hotKeyID = EventHotKeyID(signature: fourCharCode("NCHT"), id: 99)
        let status = RegisterEventHotKey(
            UInt32(kVK_ANSI_Period),
            UInt32(controlKey | optionKey | cmdKey),
            hotKeyID,
            GetApplicationEventTarget(),
            0,
            &ref
        )
        if let ref {
            UnregisterEventHotKey(ref)
        }
        return (status, status == noErr)
    }

    /// Who uses which app now. The core sends it whenever it changes.
    func show(rows: [MenuRow]) {
        self.rows = rows
        if statusItem != nil {
            fillStatusItem()
        }
    }

    private func ensureStatusItem() {
        if statusItem == nil {
            statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
            statusItem?.button?.toolTip = "Nunchiro Hands active — press \(Self.hotkeyDisplay) to stop"
        }
        fillStatusItem()
    }

    private func fillStatusItem() {
        statusItem?.button?.title = MenuRow.title(rows)
        let menu = NSMenu()
        menu.autoenablesItems = false
        for row in rows {
            let item = NSMenuItem(title: row.line, action: nil, keyEquivalent: "")
            item.isEnabled = false
            menu.addItem(item)
        }
        if !rows.isEmpty {
            menu.addItem(.separator())
            let pause = NSMenuItem(title: "Pause", action: #selector(handleMenuBarPause(_:)), keyEquivalent: "")
            pause.target = self
            pause.isEnabled = !MenuRow.toPause(rows).isEmpty
            menu.addItem(pause)
        }
        let stopItem = NSMenuItem(
            title: "Stop all (\(Self.hotkeyDisplay))",
            action: #selector(handleMenuBarStop(_:)),
            keyEquivalent: ""
        )
        stopItem.target = self
        menu.addItem(stopItem)
        statusItem?.menu = menu
    }

    @objc private func handleMenuBarPause(_ sender: Any?) {
        let callers = MenuRow.toPause(rows)
        // Stopped before it is shown as paused, so "(paused)" is never ahead of the truth.
        onPause?(callers)
        // Shown at once; the core's next list is the truth.
        show(rows: rows.map { MenuRow(callerKey: $0.callerKey, who: $0.who, app: $0.app, paused: true) })
    }

    @objc private func handleMenuBarStop(_ sender: Any?) {
        trigger(reason: "menu_bar")
    }

    func trigger(reason: String) {
        disarm()
        onTriggered?(reason)
    }
}

/// One bot or chat at work in one app, as the menu bar item names it.
struct MenuRow: Equatable {
    let callerKey: String
    let who: String
    let app: String
    let paused: Bool

    private static let nameMax = 28

    static func read(_ args: [String: Any]) -> [MenuRow] {
        let list = args["rows"] as? [[String: Any]] ?? []
        return list.compactMap { row in
            guard let key = row["caller_key"] as? String, !key.isEmpty else { return nil }
            return MenuRow(
                callerKey: key,
                who: short(row["who"]),
                app: short(row["app"]),
                paused: row["paused"] as? Bool ?? false
            )
        }
    }

    private static func short(_ value: Any?) -> String {
        let words = (value as? String ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return words.count > nameMax ? words.prefix(nameMax - 1) + "…" : words
    }

    static func title(_ rows: [MenuRow]) -> String {
        switch rows.count {
        case 0: return "Hands"
        case 1: return "\(rows[0].who) · \(rows[0].app)"
        default: return "Hands · \(rows.count)"
        }
    }

    var line: String {
        "\(who) in \(app)" + (paused ? " (paused)" : "")
    }

    static func toPause(_ rows: [MenuRow]) -> [String] {
        rows.filter { !$0.paused }.reduce(into: []) { keys, row in
            if !keys.contains(row.callerKey) { keys.append(row.callerKey) }
        }
    }

    static func runSelfTest() throws {
        func row(_ key: String, _ who: String, paused: Bool = false) -> [String: Any] {
            ["caller_key": key, "who": who, "app": "Notes", "paused": paused]
        }
        let one = read(["rows": [row("a", "Mira")]])
        let long = read(["rows": [row("a", String(repeating: "x", count: 60) + "\n")]])
        let two = read(["rows": [row("a", "Mira"), row("a", "Mira"), row("b", "Leo", paused: true), ["who": "no key"]]])
        guard title([]) == "Hands", title(one) == "Mira · Notes", title(two) == "Hands · 3",
              two[2].line == "Leo in Notes (paused)", toPause(two) == ["a"],
              long[0].who.count == nameMax, read([:]).isEmpty
        else {
            throw HelperError.message("MenuRow self-test failed: \(title(two)) \(two)")
        }
    }
}
