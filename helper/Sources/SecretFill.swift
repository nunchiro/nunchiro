import AppKit
import ApplicationServices
import Foundation

/// The one way a secret gets from the vault into an app: `kAXValueAttribute` of one field, set once. Nothing here types
/// keys or uses the clipboard, and no reply says what was written or how long it is.
extension AXEngine {
    /// What the rule in the core needs to know of a field, and no more.
    struct FillField: Equatable {
        /// Read and secure. A field whose role could not be read is not.
        var secure = false
        var singleLine = false
        var empty = false
        var names = ""
        /// What the owner's card calls it.
        var label = ""

        var dict: [String: Any] {
            ["secure": secure, "single_line": singleLine, "empty": empty, "names": names, "label": label]
        }
    }

    func fillField(_ node: any AXNode, expectedPid: pid_t) -> FillField {
        let attrs = node.readBatchedAttrs()
        var field = FillField()
        guard attrs.role.status == .ok, attrs.subrole.status != .error else { return field }
        let (role, subrole) = (attrs.role.value ?? "", attrs.subrole.value ?? "")
        field.secure = role == "AXSecureTextField" || (role == "AXTextField" && subrole == "AXSecureTextField")
        field.singleLine = !field.secure && role == "AXTextField" && subrole != "AXSearchField"
        if !field.secure {
            // Only a value that was read and has nothing in it. No value at all can also be one the app does not tell.
            let (value, status, _) = node.rawValueWithStatus(role: role, maxBytes: 64)
            field.empty = status == .ok && value == ""
        }
        let words = [
            attrs.title.value, attrs.description.value, node.linkedLabelText(expectedPid: expectedPid),
            attrs.placeholder.value, attrs.help.value, attrs.identifier.value,
        ].map { Self.cleanAndRedactText($0 ?? "", maxLen: 120) }
        field.names = words.filter { !$0.isEmpty }.joined(separator: " ")
        field.label = words.dropLast().first { !$0.isEmpty } ?? ""
        return field
    }

    /// Why nothing can be filled at a place, whatever the field is; nil when it can. The same words as the core's rule
    /// (`secret.rs`), which decides. This one only keeps the helper from doing what that rule would never ask.
    static func placeRefusal(_ read: [String: Any]) -> String? {
        if read["browser"] as? Bool != false { return "browser_by_hand" }
        guard read["web"] as? Bool != false else { return nil }
        guard read["electron"] as? Bool == true else { return "embedded_page_by_hand" }
        guard let near = read["nearest"] as? String, let out = read["outermost"] as? String else { return "address_unread" }
        if near != out { return "frame_origin_mismatch" }
        return near.hasPrefix("https://") ? nil : "address_not_encrypted"
    }

    static func fieldRefusal(_ field: FillField, code: Bool, plain: Bool) -> String? {
        if field.secure { return plain ? "not_a_code_field" : nil }
        guard code else { return "not_a_secure_field" }
        // The owner's click was for a field that shows its text. Without one it gets nothing.
        guard plain else { return "not_a_secure_field" }
        return field.singleLine && field.empty && !takesOtherText(field.names) ? nil : "not_a_code_field"
    }

    /// Words of a field that takes free text, the list of the core's rule (`secret.rs`).
    private static let freeText = [
        "search", "find", "comment", "chat", "message", "reply", "subject", "note", "post", "title", "검색", "댓글",
        "채팅", "메시지", "답장", "제목", "메모", "検索", "コメント", "チャット", "メッセージ", "返信", "件名", "メモ", "搜索", "搜尋", "评论", "評論",
        "聊天", "消息", "訊息", "回复", "回覆", "suche", "kommentar", "nachricht", "antwort", "betreff", "recherche",
        "commentaire", "répondre", "objet", "buscar", "comentario", "mensaje", "responder", "asunto",
    ]
    /// The payment words of the core's rule that `isPaymentSensitiveField` does not have.
    private static let payment = [
        "credit card", "debit card", "expiry", "expiration", "valid thru", "exp date", "mm / yy", "iban",
        "routing number", "routing_number", "routing-number", "bank account", "bank_account", "bank-account",
        "numero de carte", "numero de tarjeta", "numero do cartao", "kartennummer", "kontonummer", "sicherheitscode",
        "code de securite", "codigo de seguridad", "계좌번호", "계좌 번호", "口座番号", "银行账号", "銀行帳號", "有效期",
    ]

    /// Whether a code could be sent to somebody from here, or the field is one of a payment.
    /// `Fixtures/code-fields.tsv` holds this and the core's rule to the same answers.
    static func takesOtherText(_ names: String) -> Bool {
        let lower = names.lowercased()
        let folded = lower.folding(options: [.diacriticInsensitive, .widthInsensitive], locale: nil)
        return (freeText + payment).contains { lower.contains($0) || folded.contains($0) }
            || isPaymentSensitiveField(label: folded, id: lower, placeholder: "")
    }

    /// What the owner's click and the core's rule were about.
    struct FillOrder {
        let code: Bool
        let plain: Bool
        let witness: String
        let origin: String?
        /// The names the rule judged. A field that shows its text gets nothing under any other name.
        let names: String
        /// When the owner's click is over, whatever the fill still waits for.
        let untilMs: UInt64
    }

    /// The field, its place and the moment, read from the app right before the write.
    struct FillNow {
        var place: [String: Any]
        var field: FillField
        var witness: String
        var sameProcess = true
        var focused: Bool? = true
        var atMs: UInt64
    }

    /// Why nothing is written now; nil when all still holds.
    static func fillRefusal(_ now: FillNow, _ order: FillOrder) -> String? {
        if now.atMs >= order.untilMs { return "click_expired" }
        guard now.sameProcess, now.witness == order.witness else { return "ref_stale" }
        if let why = placeRefusal(now.place) ?? fieldRefusal(now.field, code: order.code, plain: order.plain) { return why }
        guard now.place["nearest"] as? String == order.origin else { return "address_changed" }
        guard !order.plain || now.field.names == order.names else { return "not_a_code_field" }
        return now.focused == true ? nil : "field_not_focused"
    }

    /// The order of the last steps. Nothing that asks the app for anything may come between the check and the write.
    static func aimCheckWrite<T>(aim: () -> Void, check: () -> [String: Any]?, write: () throws -> T) rethrows
        -> (refused: [String: Any]?, wrote: T?)
    {
        aim()
        if let why = check() { return (why, nil) }
        return (nil, try write())
    }

    /// Whether the proof that this form is gone can end the lock of the app. Only a password field, in a window that was
    /// read to its end and has no tabs, is such a form: a code that was shown can stay on the screen as plain text when its
    /// field goes.
    static func namesForm(_ field: FillField, _ window: PageScan) -> Bool {
        field.secure && window.complete && window.tabs <= 1
    }

    private func readFillTarget(_ proc: VerifiedTargetProcess, _ stored: StoredSnapshot, _ item: IndexedElement)
        -> (place: [String: Any], field: FillField)
    {
        let node = RealAXNode(element: item.element, timeoutSeconds: axTimeoutSeconds)
        var place = Self.namedIdentity(proc)
        let frames = framesAround(node)
        place["web"] = proc.isElectron || frames != nil
        if let near = frames?.near { place["nearest"] = near }
        if let out = frames?.out { place["outermost"] = out }
        return (place, fillField(node, expectedPid: proc.pid))
    }

    func executeFill(op: String, args: [String: Any]) async throws -> [String: Any] {
        try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                cont.resume(with: Result { op == "fill_look" ? try self.runFillLook(args) : try self.runFill(args) })
            }
        }
    }

    private enum FillTarget {
        case ok(StoredSnapshot, IndexedElement, VerifiedTargetProcess, witness: String)
        case refused([String: Any])
    }

    /// The field behind the agent's number, the same one it saw. The state of the rest of the window is left out of the
    /// witness: the owner may type their name beside it while the card is open.
    private func resolveFillTarget(_ args: [String: Any]) throws -> FillTarget {
        let index = try requireUInt32(args["index"], field: "index")
        func stale(_ reason: String) -> FillTarget { .refused(["handoff": true, "reason": reason, "index": Int(index)]) }
        if let handoff = preflightActiveDisplay() { return .refused(handoff) }
        try requireAccessibilityTrust()
        let spec = try parseTargetSpec(args: args)
        let stored: StoredSnapshot, item: IndexedElement, proc: VerifiedTargetProcess
        switch try resolveVerifiedElement(
            spec: spec, callerKey: args["caller_key"] as? String ?? "", snapshotId: args["snapshot_id"] as? String,
            index: index)
        {
        case .ok(let s, let i, let p): (stored, item, proc) = (s, i, p)
        case .evicted: return stale("snapshot_evicted")
        case .stale: return stale("ref_stale")
        }
        let app = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(app)
        if let yield = ensureElectronManualAX(proc: proc, appElement: app, waitForTree: true) { return .refused(yield) }
        switch checkElementPreconditions(stored: stored, item: item, secureAllowed: true) {
        case .refusal(let why): return .refused(why)
        case .ok(let title, let witness, _, _):
            let hash = witness.witnessHash(bundleId: stored.bundleId, teamId: stored.teamId, windowTitle: title)
            return .ok(stored, item, proc, witness: hash)
        }
    }

    private func runFillLook(_ args: [String: Any]) throws -> [String: Any] {
        let stored: StoredSnapshot, item: IndexedElement, proc: VerifiedTargetProcess, witness: String
        switch try resolveFillTarget(args) {
        case .refused(let why): return why
        case .ok(let s, let i, let p, let live): (stored, item, proc, witness) = (s, i, p, live)
        }
        var (out, field) = readFillTarget(proc, stored, item)
        out["field"] = field.dict
        out["witness_hash"] = witness
        let node = RealAXNode(element: item.element, timeoutSeconds: axTimeoutSeconds)
        let window = RealAXNode(element: stored.windowElement, timeoutSeconds: axTimeoutSeconds)
        if Self.namesForm(field, scan(window)), let form = formFingerprint(node, key: Self.processKey(proc)),
           let (number, _) = resolveWindowID(
               pid: proc.pid, windowElement: stored.windowElement, windowTitle: stored.windowTitle)
        {
            out["form"] = form
            out["form_window"] = Int(number)
        }
        return out
    }

    private func runFill(_ args: [String: Any]) throws -> [String: Any] {
        let job = ActGate.shared.open(verb: "fill", args: args)
        return try asJob(job) {
            if let locked = ActGate.lockRefusal(Self.currentScreenState()) { return locked }
            EscapeWatch.shared.begin(job, bundleId: args["expected_bundle_id"] as? String ?? "")
            defer { EscapeWatch.shared.end(job, after: 1) }
            return try fill(args, job)
        }
    }

    private func fill(_ args: [String: Any], _ job: ActGate.Job) throws -> [String: Any] {
        guard let id = args["item"] as? String, let session = args["session"] as? String,
              let kind = args["kind"] as? String, ["password", "code"].contains(kind),
              let witness = args["expected_witness_hash"] as? String, let plain = args["plain"] as? Bool,
              let names = args["field_names"] as? String, let until = (args["until_ms"] as? NSNumber)?.uint64Value
        else {
            throw HelperError.message("hands_unsupported_op: fill_secret needs its item, kind and field")
        }
        let code = kind == "code"
        let order = FillOrder(
            code: code, plain: plain, witness: witness, origin: args["origin"] as? String, names: names, untilMs: until)
        guard !plain || job.approved else {
            throw HelperError.message("hands_permission_denied: a field that shows its text needs the owner's click")
        }
        func refuse(_ reason: String) -> [String: Any] { ["handoff": true, "reason": reason] }
        let stored: StoredSnapshot, item: IndexedElement, proc: VerifiedTargetProcess
        switch try resolveFillTarget(args) {
        case .refused(let why): return why
        case .ok(let s, let i, let p, let live):
            guard live == witness else { return refuse("ref_stale") }
            (stored, item, proc) = (s, i, p)
        }
        // The lock the core wrote is for one process.
        let locked = ProcessKey(
            pid: (args["pid"] as? NSNumber)?.int32Value ?? 0,
            startStamp: ProcStartStamp(
                sec: (args["start_sec"] as? NSNumber)?.uint64Value ?? 0,
                usec: (args["start_usec"] as? NSNumber)?.uint64Value ?? 0))
        guard locked == ProcessKey(pid: proc.pid, startStamp: proc.startStamp) else { return refuse("ref_stale") }

        /// Everything that must hold at the write, read from the app now. The focus counts from the time it was set.
        func stillRight(focused: Bool) -> [String: Any]? {
            guard case .ok(let title, let live, _, _) = checkElementPreconditions(
                stored: stored, item: item, secureAllowed: true)
            else { return refuse("ref_stale") }
            let (place, field) = readFillTarget(proc, stored, item)
            let now = FillNow(
                place: place, field: field,
                witness: live.witnessHash(bundleId: stored.bundleId, teamId: stored.teamId, windowTitle: title),
                sameProcess: HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp,
                focused: !focused || axBool(item.element, kAXFocusedAttribute) == true,
                atMs: VaultHeader.ms(Date().timeIntervalSince1970))
            return Self.fillRefusal(now, order).map(refuse)
        }
        if let why = stillRight(focused: false) ?? checkOwnerActivityYield(targetPid: proc.pid) { return why }
        let ready: Vault.Ready
        let place = VaultPlace(bundleId: proc.bundleId, teamId: proc.teamId, origin: args["origin"] as? String)
        switch try Vault.shared.take(id, code: code, place: place, session: session, job: job, wait: { try self.waitOut($0, job) }) {
        case .later(let seconds): return VaultJobs.later(seconds)
        case .ready(let taken): ready = taken
        }
        guard let value = ready.value.cfString() else { throw VaultRefusal.missing }
        // SwiftUI drops a value that is set while its field does not have the keyboard.
        if let why = try focusField(item.element, in: proc.pid, job) { return why }
        let last = try Self.aimCheckWrite(
            aim: { aimCursor(at: item.element, in: stored.windowElement, pid: proc.pid) },
            check: { stillRight(focused: true) },
            write: {
                try writeOnce(in: proc.pid) {
                    Vault.shared.spend(ready)
                    return AXUIElementSetAttributeValue(item.element, kAXValueAttribute as CFString, value)
                }
            })
        let err: AXError
        switch last.wrote {
        case nil: return last.refused ?? refuse("ref_stale")
        case .refused(let why): return why
        case .wrote(let result): err = result
        }
        if err != .success { return Self.writeFailed(err) }
        var out = Self.identity(proc)
        out["ok"] = true
        out["kept"] = keeps(item.element, count: CFStringGetLength(value))
        return out
    }

    /// Until the next code, and not a moment longer than the owner lets it.
    private func waitOut(_ seconds: Double, _ job: ActGate.Job) throws {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            try ensureNotKilled()
            if ActGate.shared.isStopped(job) { throw HelperError.message("hands_handoff: step_superseded: the owner stopped it") }
            Thread.sleep(forTimeInterval: 0.1)
        }
    }

    private func focusField(_ element: AXUIElement, in pid: pid_t, _ job: ActGate.Job) throws -> [String: Any]? {
        if axBool(element, kAXFocusedAttribute) == true { return nil }
        switch try writeOnce(in: pid, {
            AXUIElementSetAttributeValue(element, kAXFocusedAttribute as CFString, kCFBooleanTrue)
        }) {
        case .refused(let why): return why
        case .wrote: break
        }
        for _ in 0..<10 {
            if axBool(element, kAXFocusedAttribute) == true { return nil }
            Thread.sleep(forTimeInterval: 0.05)
        }
        return ["handoff": true, "reason": "field_not_focused"]
    }

    /// Whether the field still holds something of the right length after the app had its turn. A secure field shows dots,
    /// so this reads no secret.
    private func keeps(_ element: AXUIElement, count: Int) -> Bool {
        Thread.sleep(forTimeInterval: 0.3)
        return axString(element, kAXValueAttribute).map { ($0 as NSString).length == count } ?? false
    }
}

extension AXEngine {
    static func runFillSelfTest(fixturesDir: String?) throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("SecretFill self-test failed: \(what)") }
        }
        func field(_ body: String) throws -> FillField {
            let data = try JSONDecoder().decode(JSONAXNodeData.self, from: Data(body.utf8))
            return shared.fillField(JSONAXNode(data: data, inheritedPid: 1), expectedPid: 1)
        }
        let secure = try field(#"{"role":"AXTextField","subrole":"AXSecureTextField","title":"Password","value":"CANARY"}"#)
        try check(secure.secure && !secure.singleLine && secure.label == "Password", "a password field")
        try check(!String(describing: secure).contains("CANARY"), "what a field holds is not read into the reply")
        let unread = try field(#"{"role":"AXTextField","subrole":"AXSecureTextField","ax_error":true}"#)
        try check(!unread.secure && !unread.singleLine, "a field that was not read is no field")
        let plain = try field(#"{"role":"AXTextField","placeholder":"Code","identifier":"otp","value":""}"#)
        try check(plain == FillField(secure: false, singleLine: true, empty: true, names: "Code otp", label: "Code"), "a code field")
        for (value, what) in [
            (#","value":"12""#, "a field with text in it"), ("", "a field that tells no value"),
            (#","attr_errors":["value"]"#, "a value that was not read"),
        ] {
            let other = try field(#"{"role":"AXTextField"\#(value)}"#)
            try check(!other.empty && fieldRefusal(other, code: true, plain: true) == "not_a_code_field", "\(what) is not empty")
        }
        for role in ["AXTextArea", "AXComboBox", "AXSearchField"] {
            try check(try !field(#"{"role":"\#(role)"}"#).singleLine, "\(role) is no code field")
        }
        try check(try !field(#"{"role":"AXTextField","subrole":"AXSearchField"}"#).singleLine, "nor is a search field")

        try check(fieldRefusal(secure, code: false, plain: false) == nil, "a password goes into a password field")
        try check(fieldRefusal(secure, code: true, plain: false) == nil, "and so does a code")
        try check(fieldRefusal(plain, code: false, plain: false) == "not_a_secure_field", "a password never goes elsewhere")
        try check(fieldRefusal(plain, code: false, plain: true) == "not_a_secure_field", "whatever the core says")
        try check(fieldRefusal(plain, code: true, plain: false) == "not_a_secure_field", "a plain field is never filled by itself")
        try check(fieldRefusal(plain, code: true, plain: true) == nil, "only with the owner's click for it")
        try check(fieldRefusal(secure, code: true, plain: true) != nil, "a field that changed since the click")
        for (singleLine, empty) in [(false, true), (true, false)] {
            let other = FillField(secure: false, singleLine: singleLine, empty: empty)
            try check(fieldRefusal(other, code: true, plain: true) == "not_a_code_field", "more than one line, or not empty")
        }
        let names = try fixtureRows("code-fields.tsv", fixturesDir)
        try check(names.count > 60, "the names of both sides are there")
        for (kind, name) in names {
            let named = FillField(secure: false, singleLine: true, empty: true, names: name)
            try check(fieldRefusal(named, code: true, plain: true) == (kind == "fine" ? nil : "not_a_code_field"), "a field `\(name)`")
        }
        try runFillCheckSelfTest(check, secure: secure, plain: plain)
        try check(VaultJobs.later(20.2)["retry_after_ms"] as? Int == 20_200, "a used code names the time of the next one")
    }

    private static func runFillCheckSelfTest(
        _ check: (Bool, String) throws -> Void, secure: FillField, plain: FillField
    ) throws {
        // Everything can change while the owner confirms, a code is waited for and the field gets the keyboard.
        let page: [String: Any] = [
            "browser": false, "electron": true, "web": true, "nearest": "https://a.com", "outermost": "https://a.com",
        ]
        let order = FillOrder(code: false, plain: false, witness: "w", origin: "https://a.com", names: "Password", untilMs: 100)
        let right = FillNow(place: page, field: secure, witness: "w", atMs: 99)
        try check(fillRefusal(right, order) == nil, "nothing changed")
        for (change, why, what) in [
            ({ $0.witness = "other" }, "ref_stale", "another field or window title"),
            ({ $0.sameProcess = false }, "ref_stale", "another process"),
            ({ $0.focused = false }, "field_not_focused", "the keyboard went elsewhere"),
            ({ $0.focused = nil }, "field_not_focused", "a focus that was not read"),
            ({ $0.field = plain }, "not_a_secure_field", "a password that shows"),
            ({ $0.place["nearest"] = "https://b.com"; $0.place["outermost"] = "https://b.com" }, "address_changed", "another page"),
            ({ $0.place["nearest"] = "https://b.com" }, "frame_origin_mismatch", "a frame from elsewhere"),
            ({ $0.place["electron"] = false }, "embedded_page_by_hand", "a page in an app that is not Electron"),
            ({ $0.atMs = 100 }, "click_expired", "the owner's click is too old"),
        ] as [((inout FillNow) -> Void, String, String)] {
            var now = right
            change(&now)
            let told = fillRefusal(now, order)
            try check(told == why, "\(what) must be \(why), not \(told ?? "a write")")
        }
        let click = FillOrder(code: true, plain: true, witness: "w", origin: "https://a.com", names: plain.names, untilMs: 100)
        var now = FillNow(place: page, field: plain, witness: "w", atMs: 99)
        try check(fillRefusal(now, click) == nil, "a code field that shows its text")
        now.field.names = "Code of your order"
        try check(fillRefusal(now, click) == "not_a_code_field", "a field that has another name now")
        now.field = plain
        now.field.empty = false
        try check(fillRefusal(now, click) == "not_a_code_field", "somebody typed into it")

        var order2: [String] = []
        func last(_ refusal: [String: Any]?) -> Bool {
            order2 = []
            let done = aimCheckWrite(
                aim: { order2.append("aim") }, check: { order2.append("check"); return refusal }, write: { order2.append("write") })
            return done.wrote != nil
        }
        try check(last(nil) && order2 == ["aim", "check", "write"], "the check is the last thing before the write: \(order2)")
        try check(!last(["handoff": true]) && order2 == ["aim", "check"], "and without it nothing is written: \(order2)")

        // An app that had Electron in it when it was added, and is another kind of app now.
        func app(hint: Bool, now: Bool) -> VerifiedTargetProcess {
            VerifiedTargetProcess(
                pid: 1, startStamp: ProcStartStamp(sec: 1, usec: 1), bundleId: "com.example.app", teamId: "ABCDE12345",
                isApplePlatform: false, isElectron: hint || now, hasElectronNow: now, localizedName: "Example",
                executableName: "Example", certificateName: nil)
        }
        for (hint, isNow, why) in [(true, false, "embedded_page_by_hand"), (false, true, nil), (true, true, nil)] as [(Bool, Bool, String?)] {
            let read = page.merging(namedIdentity(app(hint: hint, now: isNow))) { _, new in new }
            try check(placeRefusal(read) == why, "added as Electron: \(hint), Electron now: \(isNow)")
        }

        // What ends the lock of the app by itself.
        for (field, window, names, what) in [
            (secure, PageScan(), true, "a password field in a window that was read"),
            (plain, PageScan(), false, "a code field that shows its text"),
            (secure, PageScan(complete: false), false, "a window that was not read to its end"),
            (secure, PageScan(tabs: 2), false, "a window with tabs"),
        ] {
            try check(namesForm(field, window) == names, "\(what) names a form: \(names)")
        }
    }
}
