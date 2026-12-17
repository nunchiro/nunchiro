import AppKit
import Foundation

/// What the owner is told about a place, read by this app and by nobody else.
struct SheetPlace {
    let place: VaultPlace
    let appName: String
    let maker: String?

    /// The site when there is one, or the app.
    var name: String { place.origin.map { $0.replacingOccurrences(of: "https://", with: "") } ?? appName }

    /// Reads the reply of `sign_in_place`. Throws for a place that nothing can ever be filled into, so that the owner
    /// does not type a password for nothing.
    init(_ read: [String: Any]) throws {
        guard let bundleId = read["bundle_id"] as? String, let teamId = read["team_id"] as? String else {
            throw HelperError.message("hands_app_not_allowed: the app could not be identified")
        }
        if let why = AXEngine.placeRefusal(read) {
            throw HelperError.message("hands_effect_blocked: \(why): this sign-in is done by hand")
        }
        place = VaultPlace(bundleId: bundleId, teamId: teamId, origin: read["nearest"] as? String)
        appName = read["app_name"] as? String ?? bundleId
        maker = read["maker"] as? String
    }
}

/// A panel that takes keys without bringing this app to the front, and that no screenshot or screen share shows.
private final class KeyPanel: NSPanel {
    override var canBecomeKey: Bool { true }

    /// This app has no menu, and the shortcuts of a text field come from one.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command {
            let action: Selector? = switch event.charactersIgnoringModifiers {
            case "v": #selector(NSText.paste(_:))
            case "x": #selector(NSText.cut(_:))
            case "c": #selector(NSText.copy(_:))
            case "a": #selector(NSText.selectAll(_:))
            default: nil
            }
            if let action, NSApp.sendAction(action, to: nil, from: self) { return true }
        }
        return super.performKeyEquivalent(with: event)
    }
}

@MainActor
private func makePanel(title: String, delegate: NSWindowDelegate, rows: [NSView], width: CGFloat = 380) -> NSPanel {
    let panel = KeyPanel(
        contentRect: NSRect(x: 0, y: 0, width: width, height: 10),
        styleMask: [.titled, .closable, .nonactivatingPanel], backing: .buffered, defer: true)
    panel.title = title
    panel.sharingType = .none
    panel.level = .floating
    panel.hidesOnDeactivate = false
    panel.isReleasedWhenClosed = false
    panel.collectionBehavior = [.canJoinAllSpaces, .transient]
    panel.delegate = delegate
    let stack = NSStackView(views: rows)
    stack.orientation = .vertical
    stack.alignment = .leading
    stack.spacing = 8
    stack.edgeInsets = NSEdgeInsets(top: 16, left: 20, bottom: 16, right: 20)
    stack.translatesAutoresizingMaskIntoConstraints = false
    let content = NSView()
    content.addSubview(stack)
    NSLayoutConstraint.activate([
        stack.leadingAnchor.constraint(equalTo: content.leadingAnchor),
        stack.trailingAnchor.constraint(equalTo: content.trailingAnchor),
        stack.topAnchor.constraint(equalTo: content.topAnchor),
        stack.bottomAnchor.constraint(equalTo: content.bottomAnchor),
        stack.widthAnchor.constraint(equalToConstant: width),
    ])
    for row in rows where row is NSTextField || row is NSStackView {
        row.widthAnchor.constraint(equalToConstant: width - 40).isActive = true
    }
    panel.contentView = content
    panel.setContentSize(content.fittingSize)
    return panel
}

@MainActor
private func label(_ text: String, bold: Bool = false, quiet: Bool = false) -> NSTextField {
    let field = NSTextField(wrappingLabelWithString: text)
    field.isSelectable = false
    field.font = bold ? .boldSystemFont(ofSize: 15) : .systemFont(ofSize: quiet ? 11 : 13)
    if quiet { field.textColor = .secondaryLabelColor }
    return field
}

/// The rows that say where the sign-in belongs, first and largest.
@MainActor
private func placeRows(_ at: SheetPlace) -> [NSView] {
    var rows = [label(at.place.origin ?? at.appName, bold: true)]
    let maker = at.maker.map { "by \($0)" } ?? "maker not known"
    rows.append(label(at.place.origin == nil ? "Mac app \(maker)" : "in \(at.appName), \(maker)", quiet: true))
    return rows
}

/// The panel where the owner types a password. Its words go to the vault and nowhere else: the core and the window hear
/// only that something was saved, and under which name.
@MainActor
final class VaultSheet: NSObject, NSWindowDelegate {
    static let shared = VaultSheet()

    /// An open panel that nobody uses goes away by itself.
    nonisolated static let openSeconds: Double = 5 * 60

    private var id = ""
    /// `open`, `saved`, `once` or `closed`.
    private var state = "closed"
    private var item: [String: Any]?
    private var at: SheetPlace?
    private var session = ""
    private var panel: NSPanel?
    private let password = NSSecureTextField()
    private let code = NSSecureTextField()
    private let name = NSTextField()
    private let problem = NSTextField(wrappingLabelWithString: "")
    private var end: Task<Void, Never>?

    func open(at: SheetPlace, session: String) -> [String: Any] {
        close()
        id = UUID().uuidString.lowercased()
        state = "open"
        item = nil
        self.at = at
        self.session = session
        let save = NSButton(
            title: at.place.origin == nil ? "Save for this app" : "Save for this site", target: self, action: #selector(saveIt))
        save.keyEquivalent = "\r"
        let buttons = NSStackView(views: [
            NSButton(title: "Cancel", target: self, action: #selector(cancel)),
            NSButton(title: "Use once", target: self, action: #selector(useOnce)),
            save,
        ])
        password.setAccessibilityLabel("Password")
        code.setAccessibilityLabel("Key for one-time codes")
        name.setAccessibilityLabel("Name")
        code.placeholderString = "Optional: key or otpauth:// address"
        name.stringValue = at.name
        problem.textColor = .systemRed
        problem.stringValue = ""
        let rows = placeRows(at) + [
            label("Password"), password, label("Key for one-time codes"), code, label("Name"), name, problem, buttons,
            label("Agents never see this. Save keeps it in this Mac's keychain, for this place only. Use once keeps it in memory for 15 minutes at most.", quiet: true),
        ]
        let panel = makePanel(title: "Password for a sign-in", delegate: self, rows: rows)
        panel.initialFirstResponder = password
        panel.center()
        panel.makeKeyAndOrderFront(nil)
        panel.makeFirstResponder(password)
        self.panel = panel
        end = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(Self.openSeconds * 1_000_000_000))
            if !Task.isCancelled { self?.close() }
        }
        return status(id)
    }

    /// Only the last panel has a state. Any other is closed.
    func status(_ sheet: String) -> [String: Any] {
        guard sheet == id else { return ["sheet": sheet, "state": "closed"] }
        var out: [String: Any] = ["sheet": sheet, "state": state]
        if let item { out["item"] = item }
        return out
    }

    func close() {
        end?.cancel()
        if state == "open" { state = "closed" }
        for field in [password, code, name] { field.stringValue = "" }
        panel?.delegate = nil
        panel?.orderOut(nil)
        panel = nil
    }

    func windowWillClose(_ notification: Notification) { close() }

    @objc private func cancel() { close() }
    @objc private func useOnce() { keep(once: true) }
    @objc private func saveIt() { keep(once: false) }

    private func keep(once: Bool) {
        guard let at else { return close() }
        do {
            let typed = try Self.read(password: password.stringValue, code: code.stringValue, name: name.stringValue, at: at)
            if !once, try Vault.shared.hasSaved(label: typed.name, at: at.place) {
                throw HelperError.message("This name is already used for this place. Choose another one.")
            }
            item = try Vault.shared.add(
                place: at.place, label: typed.name, password: typed.password, code: typed.code, onlyFor: once ? session : nil)
            state = once ? "once" : "saved"
            close()
        } catch {
            problem.stringValue = Self.words(for: error)
            panel.map { $0.setContentSize($0.contentView?.fittingSize ?? $0.frame.size) }
        }
    }

    /// The owner reads these in the panel, where no core turns a code into words.
    static func words(for error: Error) -> String {
        switch error as? VaultRefusal {
        case .unsigned: "This build of Nunchiro cannot save passwords. Choose Use once."
        case .some: "The Mac's keychain did not take it. Unlock the keychain and try again, or choose Use once."
        case nil: error.localizedDescription
        }
    }

    static func read(
        password: String, code: String, name: String, at: SheetPlace
    ) throws -> (password: SecretBytes?, code: OneTimeCode?, name: String) {
        guard !password.isEmpty || !code.isEmpty else {
            throw HelperError.message("Type a password, or a key for one-time codes.")
        }
        guard password.utf8.count <= 1024, code.utf8.count <= 1024 else { throw HelperError.message("This is too long.") }
        let label = String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
        // The name is shown in Nunchiro's window.
        guard password.isEmpty || !label.contains(password), code.isEmpty || !label.contains(code) else {
            throw HelperError.message("The name must not hold the password or the key.")
        }
        return (
            password.isEmpty ? nil : SecretBytes(password.utf8),
            code.isEmpty ? nil : try OneTimeCode(parsing: code),
            label.isEmpty ? at.name : label
        )
    }
}

/// Shows one code for the owner to type, with a copy button that cleans up after itself.
@MainActor
final class CodePanel: NSObject, NSWindowDelegate {
    static let shared = CodePanel()

    nonisolated static let clearSeconds: Double = 30

    private var panel: NSPanel?
    private var code: SecretBytes?
    private var end: Task<Void, Never>?

    func show(_ code: SecretBytes, at: SheetPlace) {
        close()
        self.code = code
        let digits = NSTextField(labelWithString: code.withBytes { String(decoding: $0, as: UTF8.self) })
        digits.font = .monospacedDigitSystemFont(ofSize: 28, weight: .medium)
        let rows = placeRows(at) + [
            digits,
            NSStackView(views: [
                NSButton(title: "Copy", target: self, action: #selector(copyIt)),
                NSButton(title: "Done", target: self, action: #selector(done)),
            ]),
            label("This code works once. After Copy, the clipboard is cleared in 30 seconds. Until then other apps on this Mac can read it.", quiet: true),
        ]
        let panel = makePanel(title: "One-time code", delegate: self, rows: rows, width: 320)
        panel.center()
        panel.orderFrontRegardless()
        self.panel = panel
        // Longer than a code lives, and not longer.
        end = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 60_000_000_000)
            if !Task.isCancelled { self?.close() }
        }
    }

    func close() {
        end?.cancel()
        code = nil
        panel?.delegate = nil
        panel?.orderOut(nil)
        panel = nil
    }

    func windowWillClose(_ notification: Notification) { close() }

    @objc private func done() { close() }

    @objc private func copyIt() {
        guard let code else { return }
        let board = NSPasteboard.general
        let mine = Self.put(code, on: board)
        Task {
            try? await Task.sleep(nanoseconds: UInt64(Self.clearSeconds * 1_000_000_000))
            Self.clear(board, ifStill: mine)
        }
    }

    /// Copies for this Mac only, marked so that clipboard history tools leave it out. Returns the state to clear.
    static func put(_ code: SecretBytes, on board: NSPasteboard) -> Int {
        board.prepareForNewContents(with: .currentHostOnly)
        let item = NSPasteboardItem()
        item.setString(code.withBytes { String(decoding: $0, as: UTF8.self) }, forType: .string)
        for mark in ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"] {
            item.setString("", forType: NSPasteboard.PasteboardType(mark))
        }
        board.writeObjects([item])
        return board.changeCount
    }

    /// What the owner copied since then stays.
    static func clear(_ board: NSPasteboard, ifStill mine: Int) {
        if board.changeCount == mine { board.clearContents() }
    }
}

/// The jobs of the saved sign-ins, apart from the fill itself.
enum VaultJobs {
    static let ops: Set<String> = [
        "vault_list", "vault_unlock", "vault_remove", "vault_wipe", "secret_sheet", "secret_sheet_state", "code_panel",
    ]

    static func run(op: String, args: [String: Any]) async throws -> [String: Any] {
        func text(_ key: String) throws -> String {
            guard let value = args[key] as? String, !value.isEmpty else {
                throw HelperError.message("hands_unsupported_op: \(op) needs `\(key)`")
            }
            return value
        }
        switch op {
        case "vault_list":
            guard args["expected_bundle_id"] != nil else {
                try await Vault.shared.unlock(item: nil, reason: "show your saved sign-ins")
                return ["items": try Vault.shared.listAll()]
            }
            let place = VaultPlace(
                bundleId: try text("expected_bundle_id"), teamId: try text("expected_team_id"),
                origin: args["origin"] as? String)
            return ["items": try Vault.shared.list(place: place, session: try text("session"))]
        case "vault_unlock":
            try await Vault.shared.unlock(item: args["item"] as? String, reason: "use a saved sign-in")
            return ["unlocked": true]
        case "vault_remove":
            try await Vault.shared.unlock(item: args["item"] as? String, reason: "delete a saved sign-in")
            try Vault.shared.remove(try text("item"))
            return ["removed": true]
        case "vault_wipe":
            try await Vault.shared.unlock(item: nil, reason: "delete all saved sign-ins")
            try Vault.shared.wipe()
            return ["wiped": true]
        case "secret_sheet":
            let session = try text("session")
            let at = try SheetPlace(try await AXEngine.shared.executeSignIn(op: "sign_in_place", args: args))
            return await VaultSheet.shared.open(at: at, session: session)
        case "secret_sheet_state":
            return await VaultSheet.shared.status(try text("sheet"))
        case "code_panel":
            let (item, session) = (try text("item"), try text("session"))
            let at = try SheetPlace(try await AXEngine.shared.executeSignIn(op: "sign_in_place", args: args))
            try await Vault.shared.unlock(item: item, reason: "show a one-time code")
            let taken = try await take(item, at: at.place, session: session)
            guard case .ready(let ready) = taken else {
                if case .later(let seconds) = taken { return later(seconds) }
                throw VaultRefusal.missing
            }
            Vault.shared.spend(ready)
            await CodePanel.shared.show(ready.value, at: at)
            return ["shown": true]
        default:
            throw HelperError.message("hands_unsupported_op: unsupported bridge op `\(op)`")
        }
    }

    /// Off the cooperative threads: it can wait some seconds for the next code.
    private static func take(_ item: String, at place: VaultPlace, session: String) async throws -> Vault.Take {
        try await withCheckedThrowingContinuation { cont in
            AXEngine.shared.workerQueue.async {
                cont.resume(with: Result {
                    try Vault.shared.take(item, code: true, place: place, session: session) { Thread.sleep(forTimeInterval: $0) }
                })
            }
        }
    }

    static func later(_ seconds: Double) -> [String: Any] {
        [
            "handoff": true,
            "reason": "code_not_ready",
            "retry_after_ms": Int((seconds * 1000).rounded(.up)),
            "detail": "The code of this moment was used already; nothing ran. The next one comes after retry_after_ms.",
        ]
    }
}

extension VaultSheet {
    static func runSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("VaultSheet self-test failed: \(what)") }
        }
        func place(_ more: [String: Any]) -> [String: Any] {
            ["bundle_id": "com.example.app", "team_id": "TEAM", "app_name": "Example", "browser": false, "electron": false, "web": false]
                .merging(more) { _, new in new }
        }
        let page: [String: Any] = ["web": true, "electron": true, "nearest": "https://a.com", "outermost": "https://a.com"]
        let app = try SheetPlace(place([:]))
        let site = try SheetPlace(place(page))
        try check(app.place.origin == nil && app.name == "Example", "a screen of the app itself")
        try check(site.place.origin == "https://a.com" && site.name == "a.com", "a page is named by its address")
        for (more, why) in [
            (["browser": true], "browser_by_hand"),
            (["electron": false], "embedded_page_by_hand"),
            (["nearest": "http://a.com", "outermost": "http://a.com"], "address_not_encrypted"),
            (["outermost": "https://b.com"], "frame_origin_mismatch"),
        ] as [([String: Any], String)] {
            let read = place(page.merging(more) { _, new in new })
            do {
                _ = try SheetPlace(read)
                try check(false, "\(why) must not open a panel")
            } catch { try check(error.localizedDescription.contains(why), "\(why): \(error.localizedDescription)") }
        }
        try check(AXEngine.placeRefusal(place(["web": true, "electron": true])) == "address_unread", "an unread address")
        try check(AXEngine.placeRefusal([:]) != nil, "a place that nothing was read of")

        func read(_ password: String, _ code: String, _ name: String) -> Bool {
            (try? Self.read(password: password, code: code, name: name, at: app)) != nil
        }
        try check(read("hunter2", "", "Work") && read("", "GEZDGNBVGY3TQOJQ", "Work"), "one of the two is enough")
        try check(!read("", "", "Work"), "nothing typed")
        try check(!read("hunter2", "", "my hunter2"), "the name must not hold the password")
        try check(!read("hunter2", "not a key", "Work"), "a wrong key is told before anything is kept")
        try check(try Self.read(password: "x", code: "", name: " ", at: site).name == "a.com", "a name is made when there is none")
        for error in [VaultRefusal.locked, .unsigned, .missing] {
            try check(!words(for: error).contains("hands_"), "the owner reads words, not codes")
        }

        let panel = makePanel(title: "t", delegate: shared, rows: placeRows(site))
        try check(panel.sharingType == .none && panel.canBecomeKey, "no picture shows the panel, and it takes keys")
        try check(shared.status("other")["state"] as? String == "closed", "an unknown panel is closed")

        // A clipboard of its own: the owner's is not touched.
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let mine = CodePanel.put(SecretBytes("123456".utf8), on: board)
        let types = (board.types ?? []).map(\.rawValue)
        try check(board.string(forType: .string) == "123456" && types.contains("org.nspasteboard.ConcealedType"), "a marked copy")
        CodePanel.clear(board, ifStill: mine)
        try check(board.string(forType: .string) == nil, "it is cleared")
        let again = CodePanel.put(SecretBytes("123456".utf8), on: board)
        board.clearContents()
        board.setString("mine", forType: .string)
        CodePanel.clear(board, ifStill: again)
        try check(board.string(forType: .string) == "mine", "what the owner copied since stays")
    }
}
