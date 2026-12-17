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
            let (value, status, _) = node.rawValueWithStatus(role: role, maxBytes: 64)
            field.empty = status != .error && (value ?? "").isEmpty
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
        return field.singleLine && field.empty ? nil : "not_a_code_field"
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
        if scan(window).tabs <= 1, let form = formFingerprint(node, key: Self.processKey(proc)),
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
              let witness = args["expected_witness_hash"] as? String, let plain = args["plain"] as? Bool
        else {
            throw HelperError.message("hands_unsupported_op: fill_secret needs its item, kind and field")
        }
        let code = kind == "code"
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

        /// Everything that must hold at the write, read from the app now.
        func stillRight() -> [String: Any]? {
            let (place, field) = readFillTarget(proc, stored, item)
            if let why = Self.placeRefusal(place) ?? Self.fieldRefusal(field, code: code, plain: plain) { return refuse(why) }
            guard place["nearest"] as? String == args["origin"] as? String else { return refuse("address_changed") }
            guard HandsPolicy.processStartStamp(pid: proc.pid) == proc.startStamp else { return refuse("ref_stale") }
            return nil
        }
        if let why = stillRight() ?? checkOwnerActivityYield(targetPid: proc.pid) { return why }
        let ready: Vault.Ready
        let place = VaultPlace(bundleId: proc.bundleId, teamId: proc.teamId, origin: args["origin"] as? String)
        switch try Vault.shared.take(id, code: code, place: place, session: session, wait: { try self.waitOut($0, job) }) {
        case .later(let seconds): return VaultJobs.later(seconds)
        case .ready(let taken): ready = taken
        }
        guard let value = ready.value.cfString() else { throw VaultRefusal.missing }
        // SwiftUI drops a value that is set while its field does not have the keyboard.
        if let why = try focusField(item.element, in: proc.pid, job) ?? stillRight() { return why }
        aimCursor(at: item.element, in: stored.windowElement, pid: proc.pid)
        let err: AXError
        switch try writeOnce(in: proc.pid, {
            Vault.shared.spend(ready)
            return AXUIElementSetAttributeValue(item.element, kAXValueAttribute as CFString, value)
        }) {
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
    static func runFillSelfTest() throws {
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
        let plain = try field(#"{"role":"AXTextField","placeholder":"Code","identifier":"otp"}"#)
        try check(plain == FillField(secure: false, singleLine: true, empty: true, names: "Code otp", label: "Code"), "a code field")
        try check(try !field(#"{"role":"AXTextField","value":"12"}"#).empty, "a field with text in it")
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
        try check(VaultJobs.later(20.2)["retry_after_ms"] as? Int == 20_200, "a used code names the time of the next one")
    }
}
