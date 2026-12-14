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
    private(set) var isArmed: Bool = false

    /// Invoked on the main thread when `⌃⌥⌘.` fires or the menu bar Stop item is clicked.
    var onTriggered: ((String) -> Void)?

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

    private func ensureStatusItem() {
        guard statusItem == nil else { return }
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.title = "Hands"
        item.button?.toolTip = "Nunchiro Hands active — press \(Self.hotkeyDisplay) to stop"
        let menu = NSMenu()
        let stopItem = NSMenuItem(
            title: "Stop Nunchiro Hands (\(Self.hotkeyDisplay))",
            action: #selector(handleMenuBarStop(_:)),
            keyEquivalent: ""
        )
        stopItem.target = self
        menu.addItem(stopItem)
        item.menu = menu
        statusItem = item
    }

    @objc private func handleMenuBarStop(_ sender: Any?) {
        trigger(reason: "menu_bar")
    }

    func trigger(reason: String) {
        disarm()
        onTriggered?(reason)
    }
}
