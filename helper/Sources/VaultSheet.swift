import AppKit
import Foundation

/// What the owner is told about a place, read by this app and by nobody else.
struct SheetPlace {
    let place: VaultPlace
    let appName: String
    let maker: String?

    /// The site when there is one, or the app.
    var name: String { place.origin.map { $0.replacingOccurrences(of: "https://", with: "") } ?? appName }

    /// The words of `hands.place.idnWhy`, when the address has letters of another alphabet.
    var lookAlike: String? {
        let host = place.origin?.components(separatedBy: "://").last ?? ""
        guard host.components(separatedBy: ".").contains(where: { $0.hasPrefix("xn--") }) else { return nil }
        return "This address has letters that can look like other letters. Check that it is the site you expect."
    }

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
    if let warning = at.lookAlike {
        let row = label(warning)
        row.textColor = .systemOrange
        rows.insert(row, at: 1)
    }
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
        case .damaged: "A saved sign-in is damaged. Delete all saved sign-ins in the settings, or choose Use once."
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
        let key = code.isEmpty ? nil : try OneTimeCode(parsing: code)
        let whole = name.trimmingCharacters(in: .whitespacesAndNewlines)
        // The name is shown in Nunchiro's window. All of what was typed counts, also what the cut below takes off.
        guard !tells(whole, password: password, code: code) else {
            throw HelperError.message("The name must not hold the password or the key.")
        }
        let label = String(whole.prefix(60))
        return (password.isEmpty ? nil : SecretBytes(password.utf8), key, label.isEmpty ? at.name : label)
    }

    /// Whether a name holds a secret, or is a good part of one, in any way the owner could have typed it.
    static func tells(_ name: String, password: String, code: String) -> Bool {
        func overlap(_ name: String, _ secret: String) -> Bool {
            guard !name.isEmpty, !secret.isEmpty else { return false }
            return name.contains(secret) || (name.count >= 6 && secret.contains(name))
        }
        let letters = name.uppercased().filter { !" -=".contains($0) }
        return overlap(name.lowercased(), password.lowercased())
            || overlap(name.lowercased(), code.trimmingCharacters(in: .whitespacesAndNewlines).lowercased())
            || overlap(letters, OneTimeCode.letters(of: code))
    }
}

/// The last code this app copied. Every way this app ends clears it: nothing else would, once the app is gone.
final class CopiedCode: @unchecked Sendable {
    static let shared = CopiedCode()

    private let lock = NSLock()
    private var mine: (board: NSPasteboard, change: Int)?

    /// Copies for this Mac only, marked so that clipboard history tools leave it out. Returns the state to clear.
    @discardableResult
    func put(_ code: SecretBytes, on board: NSPasteboard, beforeWrite: () -> Void = {}) throws -> Int {
        // Construct the item before taking CopiedCode.lock / ActGate.lock so ActGate.lock is held
        // only across the fast non-blocking pasteboard write + changeCount recording.
        let item: NSPasteboardItem = try ActGate.shared.write("code_copy") {
            let item = NSPasteboardItem()
            item.setString(code.withBytes { String(decoding: $0, as: UTF8.self) }, forType: .string)
            for mark in ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"] {
                item.setString("", forType: NSPasteboard.PasteboardType(mark))
            }
            return item
        }
        beforeWrite()
        return try lock.withLock {
            try ActGate.shared.writeLocked("code_copy") {
                board.prepareForNewContents(with: .currentHostOnly)
                board.writeObjects([item])
                let change = board.changeCount
                mine = (board, change)
                return change
            }
        }
    }

    /// What the owner copied since then stays. `only`: the copy whose time is over; nil for whichever is there.
    func clear(only change: Int? = nil) {
        lock.withLock {
            guard let held = mine, change == nil || change == held.change else { return }
            if held.board.changeCount == held.change { held.board.clearContents() }
            mine = nil
        }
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
        guard !ActGate.shared.isClosed else { return }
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
        guard let code, let mine = try? CopiedCode.shared.put(code, on: .general) else { return }
        Task {
            try? await Task.sleep(nanoseconds: UInt64(Self.clearSeconds * 1_000_000_000))
            CopiedCode.shared.clear(only: mine)
        }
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
            try ActGate.shared.write("code_panel") {}
            // Never asks for Touch ID: the core asked for it first, and then looked again whether the owner still has the app.
            let (item, session) = (try text("item"), try text("session"))
            let at = try SheetPlace(try await AXEngine.shared.executeSignIn(op: "sign_in_place", args: args))
            let taken = try await take(item, at: at.place, session: session)
            guard case .ready(let ready) = taken else {
                if case .later(let seconds) = taken { return later(seconds) }
                throw VaultRefusal.missing
            }
            try ActGate.shared.write("code_panel") { Vault.shared.spend(ready) }
            try await MainActor.run {
                try ActGate.shared.write("code_panel") { CodePanel.shared.show(ready.value, at: at) }
            }
            return ["shown": true]
        default:
            throw HelperError.message("hands_unsupported_op: unsupported bridge op `\(op)`")
        }
    }

    /// Stop-aware wait for the next TOTP step: wakes promptly if `ActGate.shared` closes.
    static func waitStopAware(_ seconds: Double) throws {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if ActGate.shared.isClosed {
                throw HelperError.message("hands_handoff: kill-switch active: code_panel stopped; nothing ran")
            }
            let left = end.timeIntervalSinceNow
            if left <= 0 { break }
            Thread.sleep(forTimeInterval: min(0.05, left))
        }
        if ActGate.shared.isClosed {
            throw HelperError.message("hands_handoff: kill-switch active: code_panel stopped; nothing ran")
        }
    }

    /// Off the cooperative threads: it can wait some seconds for the next code.
    private static func take(_ item: String, at place: VaultPlace, session: String) async throws -> Vault.Take {
        try await withCheckedThrowingContinuation { cont in
            AXEngine.shared.workerQueue.async {
                cont.resume(with: Result {
                    try Vault.shared.take(item, code: true, place: place, session: session) { try waitStopAware($0) }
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
        let long = String(repeating: "longsecret", count: 7)
        let sample = "GEZDGNBV" + "GY3TQOJQ"
        let dashed = ["gezd", "gnbv", "gy3t", "qojq"].joined(separator: "-")
        let link = "otpauth://totp/Example:me?secret=gezdgnbvgy3tqojq&issuer=Example"
        for (password, code, name, what) in [
            (long, "", long, "a password that is longer than a name may be"),
            (long, "", String(long.prefix(60)), "its first 60 letters"),
            ("Hunter2!", "", "HUNTER2!", "the password in capitals"), ("correct horse", "", "correct", "a part of the password"),
            ("", sample, "Key \(sample)", "the key"), ("", "gezd gnbv gy3t qojq", sample, "the key without its spaces"),
            ("", sample, dashed, "the key with dashes"), ("", "GEZDGNBVGY3TQOJQGEZA====", "GEZDGNBVGY3TQOJQGEZA", "a key without its padding"),
            ("", link, sample, "the key out of its address"), ("", link, "my " + link, "the whole address"),
            ("", link, "GEZD GNBV GY", "a part of the key"),
            ("", sample, String(repeating: "x", count: 60) + sample, "the key behind the 60th letter"),
        ] { try check(!read(password, code, name), "a name must not hold \(what)") }
        for name in ["Work", "a.com", "My bank", "Kim"] {
            try check(read("correct horse battery", link, name), "`\(name)` is a name like any other")
        }
        try check(try Self.read(password: "x", code: "", name: " ", at: site).name == "a.com", "a name is made when there is none")
        for error in [VaultRefusal.locked, .unsigned, .missing, .damaged] {
            try check(!words(for: error).contains("hands_"), "the owner reads words, not codes")
        }

        func rowText(_ at: SheetPlace) -> String {
            placeRows(at).compactMap { ($0 as? NSTextField)?.stringValue }.joined(separator: "\n")
        }
        for (host, warns) in [("xn--pple-43d.com", true), ("login.xn--bcher-kva.de:8443", true), ("a.com", false), ("axn--b.com", false)] {
            let named = try SheetPlace(place(page.merging(["nearest": "https://\(host)", "outermost": "https://\(host)"]) { _, new in new }))
            try check(rowText(named).contains("look like other letters") == warns, "\(host) has a warning: \(warns)")
        }
        try check(!rowText(app).contains("look like other letters"), "a screen of the app itself has no address")

        let panel = makePanel(title: "t", delegate: shared, rows: placeRows(site))
        try check(panel.sharingType == .none && panel.canBecomeKey, "no picture shows the panel, and it takes keys")
        try check(shared.status("other")["state"] as? String == "closed", "an unknown panel is closed")

        // A clipboard of its own: the owner's is not touched.
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let copied = CopiedCode.shared
        let code = SecretBytes("123456".utf8)
        let mine = try copied.put(code, on: board)
        let types = (board.types ?? []).map(\.rawValue)
        try check(board.string(forType: .string) == "123456" && types.contains("org.nspasteboard.ConcealedType"), "a marked copy")
        copied.clear(only: mine)
        try check(board.string(forType: .string) == nil, "it is cleared")
        let first = try copied.put(code, on: board)
        try copied.put(code, on: board)
        copied.clear(only: first)
        try check(board.string(forType: .string) == "123456", "the time of an earlier copy does not end a later one")
        HandsAppDelegate.leaveNothing()
        try check(board.string(forType: .string) == nil, "an app that ends before the 30 seconds clears it too")
        try copied.put(code, on: board)
        board.clearContents()
        _ = try ActGate.shared.write("self_test") { board.setString("mine", forType: .string) }
        HandsAppDelegate.leaveNothing()
        try check(board.string(forType: .string) == "mine", "what the owner copied since stays")
    }

    /// Proves that closing `ActGate.shared` during pasteboard item preparation prevents
    /// `CopiedCode.put` from publishing to the pasteboard and serializes cleanly with
    /// `CopiedCode.clear()` without deadlock.
    static func runPasteboardStopRaceSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("VaultSheet pasteboard-stop-race self-test failed: \(what)") }
        }
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        let clearGroup = DispatchGroup()
        var putFailed = false
        do {
            _ = try CopiedCode.shared.put(SecretBytes("654321".utf8), on: board) {
                ActGate.shared.close()
                clearGroup.enter()
                DispatchQueue.global(qos: .userInteractive).async {
                    defer { clearGroup.leave() }
                    CopiedCode.shared.clear()
                }
            }
        } catch {
            putFailed = true
        }
        try check(clearGroup.wait(timeout: .now() + 2.0) == .success, "CopiedCode.clear must not deadlock with ActGate.close + put")
        try check(putFailed, "CopiedCode.put must refuse once ActGate.shared closes before writeObjects")
        try check(board.string(forType: .string) == nil, "pasteboard must remain empty after mid-put ActGate.close")
    }

    static func runClosedGateSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("VaultSheet closed-gate self-test failed: \(what)") }
        }
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        var putFailed = false
        do {
            _ = try CopiedCode.shared.put(SecretBytes("654321".utf8), on: board)
        } catch {
            putFailed = true
        }
        try check(putFailed && board.string(forType: .string) == nil, "CopiedCode.put must not write pasteboard after close")

        let began = Date()
        var waitFailed = false
        do {
            try VaultJobs.waitStopAware(2.0)
        } catch {
            waitFailed = true
        }
        try check(waitFailed && Date().timeIntervalSince(began) < 0.5, "code_panel waitStopAware must abort immediately after close")
    }
}
