import AppKit
import ApplicationServices
import Foundation

/// The address a sign-in would go to, and the proof that its form is gone. The core asks; nothing here reads what a field
/// holds into a reply, and an address leaves the helper as its origin only.
struct SignInPage {
    /// There is a web page, or there can be one that was not read.
    var web = false
    var nearest: String?
    var outermost: String?
    /// The password field, when one is there.
    var secure: (any AXNode)?
    /// The window has tabs, and what is in the others is not listed.
    var tabs = false
}

/// All that a look through a window found.
struct PageScan {
    var secures: [any AXNode] = []
    /// The origin of every web page and frame, from the outside in; nil for one that has no address.
    var pages: [String?] = []
    var tabs = 0
    var complete = true
}

extension AXEngine {
    private static let signInNodes = 1500
    private static let signInSeconds: Double = 0.8
    private static let formFieldRoles: Set<String> = [
        "AXTextField", "AXSecureTextField", "AXComboBox", "AXTextArea", "AXSearchField",
    ]

    /// The chain from `node` to its window. Nil when it breaks off before one: an outer frame could be missing. A web page
    /// lives in a process of its own, so a node of another process is read too.
    func chainToWindow(_ node: any AXNode) -> [(node: any AXNode, attrs: BatchedNodeAttrs)]? {
        var chain: [(node: any AXNode, attrs: BatchedNodeAttrs)] = []
        var cur: (any AXNode)? = node
        while let n = cur, chain.count < maxTreeDepth * 2 {
            let attrs = n.readBatchedAttrs()
            guard attrs.role.status != .error else { return nil }
            chain.append((n, attrs))
            if attrs.role.value == "AXWindow" { return chain }
            cur = n.parentNode()
        }
        return nil
    }

    /// Whether a node is a tab, as a tab bar, a tab view and a page's own tab list show theirs.
    private static func isTab(_ attrs: BatchedNodeAttrs, inTabGroup: Bool) -> Bool {
        let role = attrs.role.value ?? ""
        return attrs.subrole.value == "AXTabButton" || (inTabGroup && (role == "AXRadioButton" || role == "AXTab"))
    }

    /// Looks through all of `window` from the top, so a page comes before the frames in it.
    func scan(_ window: any AXNode) -> PageScan {
        let deadline = Date().addingTimeInterval(Self.signInSeconds)
        var queue: [(node: any AXNode, inTabGroup: Bool)] = [(window, false)]
        var at = 0
        var found = PageScan()
        while at < queue.count {
            if at >= Self.signInNodes || Date() >= deadline {
                found.complete = false
                break
            }
            let (node, inTabGroup) = queue[at]
            at += 1
            let attrs = node.readBatchedAttrs()
            if attrs.role.status == .error || attrs.subrole.status == .error {
                found.complete = false
                continue
            }
            if Self.isSecureAttrs(attrs) { found.secures.append(node) }
            if Self.isTab(attrs, inTabGroup: inTabGroup) { found.tabs += 1 }
            if attrs.role.value == "AXWebArea" { found.pages.append(attrs.url.value.flatMap(Self.originKey(from:))) }
            let (children, status) = node.childrenWithStatus()
            if status == .error { found.complete = false }
            let tabs = inTabGroup || attrs.role.value == "AXTabGroup"
            queue.append(contentsOf: children.map { ($0, tabs) })
        }
        return found
    }

    /// The frame `node` is in and the page around it, as `frameOrigins` judges all that lie between. Nil origins when they
    /// cannot be read, nil when it is in no page.
    func framesAround(_ node: any AXNode) -> (near: String?, out: String?)? {
        guard let chain = chainToWindow(node) else { return (nil, nil) }
        return Self.frameOrigins(
            chain.filter { $0.attrs.role.value == "AXWebArea" }.map { $0.attrs.url.value.flatMap(Self.originKey(from:)) })
    }

    /// Where the owner's words would go. A password field with the keyboard says it alone. Otherwise the whole window is
    /// read: the keyboard in the outer page must not hide a form in a frame from elsewhere, so a frame of another origin
    /// is what the owner reads. Frames without a password field count only while the window has no password field in a
    /// page: a login page with, say, a captcha from elsewhere is still itself.
    func signInPage(focused: (any AXNode)?, window: (any AXNode)?, webExpected: Bool) -> SignInPage {
        var page = SignInPage(web: webExpected)
        let root = window ?? focused.flatMap { chainToWindow($0)?.last?.node }
        let found = root.map(scan)
        page.tabs = (found?.tabs ?? 0) > 1
        if let focused, isSingleSecureNode(focused) {
            page.secure = focused
            if let frames = framesAround(focused) {
                page.web = true
                page.nearest = frames.near
                page.outermost = frames.out
            }
            return page
        }
        guard let found else { return page }
        page.secure = found.secures.first
        // What was not read can be the frame with the form.
        guard found.complete else {
            page.web = true
            return page
        }
        let forms = found.secures.compactMap { field in framesAround(field).map { (field: field, frames: $0) } }
        var places = [focused.flatMap(framesAround)].compactMap { $0 } + forms.map(\.frames)
        if forms.isEmpty { places += found.pages.map { (near: $0, out: $0) } }
        guard let first = places.first else { return page }
        page.web = true
        if let unread = places.first(where: { $0.near == nil || $0.out == nil }) {
            page.outermost = unread.out
            return page
        }
        let shown = places.first { $0.near != $0.out }
            ?? places.first { $0.near != first.near }.map { (near: $0.near, out: first.out) }
            ?? first
        page.nearest = shown.near
        page.outermost = shown.out
        page.secure = forms.first { $0.frames.near == shown.near }?.field ?? page.secure
        return page
    }

    /// Names a field by its place in the window, the same whether its letters show or not. `key` is of the process, so
    /// the name means nothing for any other.
    func formFingerprint(_ field: any AXNode, key: String) -> String? {
        guard let chain = chainToWindow(field) else { return nil }
        let own = chain[0].attrs
        let path = chain.dropFirst().map { $0.attrs.role.value ?? "" }
        let parts = [key, own.identifier.value ?? "", own.placeholder.value ?? ""] + path
        return Self.sha256Hex(parts.joined(separator: "\u{1f}"))
    }

    /// Whether the tree of an app can be trusted to show all there is. An Electron app lists an empty window without any
    /// error until its accessibility is switched on and its page has been built.
    static func treeIsReady(electron: Bool, switchOn: () -> [String: Any]?, populated: () -> Bool) -> Bool {
        !electron || (switchOn() == nil && populated())
    }

    /// Why the form cannot be called gone, before any window is read; nil when the windows can say it. `open`: the numbers
    /// of the app's windows on every Space. `listed`: those of the windows that accessibility lists, which are the ones of
    /// this Space.
    static func formProofGap(browser: Bool, ready: Bool, open: [UInt32], listed: [UInt32?]) -> String? {
        // A tab behind the one that shows is not listed at all.
        if browser { return "tabs" }
        if !ready { return "unread" }
        return open.allSatisfy { listed.contains($0) } ? nil : "other_space"
    }

    /// Why the form cannot be called gone; nil when it is gone. Every window is read to its last node: a password field,
    /// the form's own field, a filled field, tabs that can hide it, or anything unread keeps the lock. Every window of an
    /// Electron app has a page, so one without is not built yet.
    func signInFormStays(windows: [any AXNode], form: String, key: String, electron: Bool = false) -> String? {
        let deadline = Date().addingTimeInterval(maxSnapshotSeconds)
        var queue = windows.enumerated().map { (node: $1, window: $0, inTabGroup: false) }
        var tabs = windows.map { _ in 0 }
        var hasPage = windows.map { _ in false }
        var at = 0
        while at < queue.count {
            if at >= maxVisitedNodes || Date() >= deadline { return "unread" }
            let (node, window, inTabGroup) = queue[at]
            at += 1
            let attrs = node.readBatchedAttrs()
            if attrs.hasReadError { return "unread" }
            if Self.isSecureAttrs(attrs) { return "password_field" }
            if Self.isTab(attrs, inTabGroup: inTabGroup) {
                tabs[window] += 1
                if tabs[window] > 1 { return "tabs" }
            }
            let role = attrs.role.value ?? ""
            if Self.formFieldRoles.contains(role) {
                guard let name = formFingerprint(node, key: key) else { return "unread" }
                if name == form { return "form" }
                let (value, status, _) = node.rawValueWithStatus(role: role, maxBytes: 64)
                if status == .error { return "unread" }
                if !(value ?? "").isEmpty { return "filled_field" }
            }
            let (children, status) = node.childrenWithStatus()
            if status == .error { return "unread" }
            if role == "AXWebArea" && !children.isEmpty { hasPage[window] = true }
            queue.append(contentsOf: children.map { ($0, window, inTabGroup || role == "AXTabGroup") })
        }
        return electron && (windows.isEmpty || hasPage.contains(false)) ? "unread" : nil
    }

    func executeSignIn(op: String, args: [String: Any]) async throws -> [String: Any] {
        let proc: VerifiedTargetProcess = try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                cont.resume(with: Result { try self.signInTarget(args: args) })
            }
        }
        if op == "sign_in_drain" {
            // Jobs run one at a time, so a picture an earlier one asked for is done by now. The stream is not a job.
            guard await LiveStream.shared.drain(bundleId: proc.bundleId) else {
                throw HelperError.message("hands_handoff: the live picture of the app did not stop")
            }
            await MainActor.run { WitnessCapture.shared.evictFilters(forBundleId: proc.bundleId) }
            return Self.identity(proc).merging(["drained": true]) { _, new in new }
        }
        return try await withCheckedThrowingContinuation { cont in
            workerQueue.async {
                cont.resume(with: Result {
                    op == "sign_in_form" ? try self.runSignInForm(proc: proc, args: args) : self.runSignInPlace(proc: proc)
                })
            }
        }
    }

    static func identity(_ proc: VerifiedTargetProcess) -> [String: Any] {
        [
            "bundle_id": proc.bundleId,
            "team_id": proc.teamId,
            "pid": Int(proc.pid),
            "start_sec": proc.startStamp.sec,
            "start_usec": proc.startStamp.usec,
        ]
    }

    /// The identity with the names the owner reads, and what decides whether anything may be filled there.
    static func namedIdentity(_ proc: VerifiedTargetProcess) -> [String: Any] {
        var out = identity(proc)
        out["app_name"] = proc.localizedName.isEmpty ? proc.executableName : proc.localizedName
        if proc.isApplePlatform {
            out["maker"] = "Apple"
        } else if let maker = AppIdentify.makerName(certificateName: proc.certificateName, teamId: proc.teamId) {
            out["maker"] = maker
        }
        // As the app is now. `isElectron` also says yes for an app that was one when the owner added it.
        out["electron"] = proc.hasElectronNow
        out["browser"] = HandsPolicy.isPersonalBrowser(
            bundleId: proc.bundleId, names: [proc.localizedName, proc.executableName])
        return out
    }

    static func processKey(_ proc: VerifiedTargetProcess) -> String {
        "\(proc.pid).\(proc.startStamp.sec).\(proc.startStamp.usec)"
    }

    private func signInTarget(args: [String: Any]) throws -> VerifiedTargetProcess {
        let spec = try parseTargetSpec(args: args)
        return try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
    }

    private func runSignInPlace(proc: VerifiedTargetProcess) -> [String: Any] {
        var out = Self.namedIdentity(proc)
        let browser = out["browser"] as? Bool ?? true
        guard AXIsProcessTrusted() else {
            out["web"] = true
            return out
        }
        let app = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(app)
        defer { releaseManualAXIfUnused(for: ProcessKey(pid: proc.pid, startStamp: proc.startStamp)) }
        guard electronTreeIsReady(proc, app) else {
            out["web"] = true
            return out
        }
        let focused = axAttribute(app, kAXFocusedUIElementAttribute).flatMap { raw -> RealAXNode? in
            guard CFGetTypeID(raw) == AXUIElementGetTypeID() else { return nil }
            return RealAXNode(element: raw as! AXUIElement, timeoutSeconds: axTimeoutSeconds)
        }
        let (raw, err) = axAttributeWithStatus(app, kAXWindowsAttribute)
        let windows = (raw as? [AXUIElement] ?? []).filter { elementBelongsToPid($0, proc.pid) }
        let window = focusedOrMainWindow(of: app, expectedPid: proc.pid, fallbackWindows: windows)
            .map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) }
        let page = signInPage(
            focused: focused, window: window,
            webExpected: proc.isElectron || browser || Self.placeIsUnread(windows: err, focused: focused != nil))
        out["web"] = page.web
        if let near = page.nearest { out["nearest"] = near }
        if let outer = page.outermost { out["outermost"] = outer }
        // Without its window's number the form could hide on another Space, and behind a tab it is not listed, so it is not
        // named at all: then only the end of the process or the owner ends the lock.
        if !browser, !page.tabs, let secure = page.secure,
           let form = formFingerprint(secure, key: Self.processKey(proc)),
           let root = chainToWindow(secure)?.last?.node as? RealAXNode,
           let (wid, _) = resolveWindowID(
               pid: proc.pid, windowElement: root.element, windowTitle: axString(root.element, kAXTitleAttribute) ?? "")
        {
            out["form"] = form
            out["form_window"] = Int(wid)
        }
        return out
    }

    /// Whether nothing says where the owner is: an app whose windows cannot be read, with the keyboard nowhere, is not a
    /// screen without a page.
    static func placeIsUnread(windows: AXError, focused: Bool) -> Bool {
        windows != .success && !focused
    }

    private func electronTreeIsReady(_ proc: VerifiedTargetProcess, _ app: AXUIElement) -> Bool {
        Self.treeIsReady(
            electron: proc.isElectron,
            switchOn: { ensureElectronManualAX(proc: proc, appElement: app, waitForTree: true) },
            populated: { hasPopulatedElectronTree(app, expectedPid: proc.pid) })
    }

    private func runSignInForm(proc: VerifiedTargetProcess, args: [String: Any]) throws -> [String: Any] {
        guard let form = args["form"] as? String, !form.isEmpty,
              let formWindow = (args["form_window"] as? NSNumber)?.uint32Value
        else {
            throw HelperError.message("hands_unsupported_op: sign_in_form needs the form it asks about")
        }
        try requireAccessibilityTrust()
        let app = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(app)
        var out = Self.identity(proc)
        out["gone"] = false
        defer { releaseManualAXIfUnused(for: ProcessKey(pid: proc.pid, startStamp: proc.startStamp)) }
        let ready = electronTreeIsReady(proc, app)
        let (raw, err) = axAttributeWithStatus(app, kAXWindowsAttribute)
        // The list of all Spaces comes second: a window that opens in between is in it and was not read.
        guard err == .success, let windows = raw as? [AXUIElement],
              let all = CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID)
                  as? [[String: Any]]
        else {
            out["why"] = "unread"
            return out
        }
        func number(_ entry: [String: Any], _ key: CFString) -> NSNumber? { entry[key as String] as? NSNumber }
        let open = all.filter { entry in
            number(entry, kCGWindowNumber)?.uint32Value == formWindow
                || (number(entry, kCGWindowOwnerPID)?.int32Value == proc.pid
                    && (number(entry, kCGWindowLayer)?.intValue ?? 0) == 0)
        }.map { number($0, kCGWindowNumber)?.uint32Value ?? 0 }
        let listed = windows.map { w in
            resolveWindowID(pid: proc.pid, windowElement: w, windowTitle: axString(w, kAXTitleAttribute) ?? "")?.0
        }
        let browser = HandsPolicy.isPersonalBrowser(
            bundleId: proc.bundleId, names: [proc.localizedName, proc.executableName])
        let nodes = windows.map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) }
        if let why = Self.formProofGap(browser: browser, ready: ready, open: open, listed: listed)
            ?? signInFormStays(windows: nodes, form: form, key: Self.processKey(proc), electron: proc.isElectron)
        {
            out["why"] = why
            return out
        }
        out["gone"] = true
        return out
    }

    /// The rows of a list in `helper/Fixtures` that a Rust test reads too: two columns, `#` for a remark.
    static func fixtureRows(_ name: String, _ dir: String?) throws -> [(String, String)] {
        guard let dir = resolveFixturesDirectory(explicitPath: dir) else {
            throw HelperError.message("self-test failed: helper/Fixtures directory not found")
        }
        let text = try String(contentsOf: dir.appendingPathComponent(name), encoding: .utf8)
        return text.split(separator: "\n").filter { !$0.hasPrefix("#") }.compactMap { line in
            let parts = line.split(separator: "\t", maxSplits: 1)
            guard parts.count == 2 else { return nil }
            var plain = ""
            for (at, part) in parts[0].components(separatedBy: "\\u{").enumerated() {
                let ends = at == 0 ? nil : part.firstIndex(of: "}")
                if let ends, let scalar = UInt32(part[..<ends], radix: 16).flatMap(Unicode.Scalar.init) {
                    plain.unicodeScalars.append(scalar)
                    plain += part[part.index(after: ends)...]
                } else {
                    plain += part
                }
            }
            return (plain, String(parts[1]))
        }
    }

    static func runSignInSelfTest(fixturesDir: String?) throws {
        let engine = AXEngine.shared
        func tree(_ body: String) throws -> JSONAXNode {
            let data = try JSONDecoder().decode(JSONAXNodeData.self, from: Data(body.utf8))
            return JSONAXNode(data: data, inheritedPid: 1)
        }
        func check(_ ok: Bool, _ what: String) throws {
            if !ok { throw HelperError.message("SignIn self-test failed: \(what)") }
        }
        func window(_ inner: String) throws -> JSONAXNode {
            try tree(#"{"id":"w","role":"AXWindow","children":[\#(inner)]}"#)
        }
        func web(_ url: String?, _ inner: String) -> String {
            let u = url.map { #""url":"\#($0)","# } ?? ""
            return #"{"id":"web-\#(url ?? "none")","role":"AXWebArea",\#(u)"children":[\#(inner)]}"#
        }
        let secure = #"{"id":"pw","role":"AXTextField","subrole":"AXSecureTextField","identifier":"pass","value":"hunter2"}"#
        let shown = #"{"id":"pw","role":"AXTextField","identifier":"pass","value":"hunter2"}"#
        let name = #"{"id":"name","role":"AXTextField","identifier":"user"}"#

        let framed = try window(web("https://a.com/login?token=1", web("https://evil.net/x", name + "," + secure)))
        let byFocus = engine.signInPage(focused: framed.findNode(byId: "name"), window: framed, webExpected: false)
        try check(byFocus.nearest == "https://evil.net" && byFocus.outermost == "https://a.com", "both frames, origins only")
        let byField = engine.signInPage(focused: nil, window: framed, webExpected: false)
        try check(byField.nearest == "https://evil.net" && byField.secure != nil, "the frame of the password field")

        // A page of the same origin in a frame from elsewhere: whoever made that frame chose what is in it.
        func nested(_ urls: [String?]) throws -> JSONAXNode {
            try window(urls.reversed().reduce(secure) { web($1, $0) })
        }
        let (a, b) = ("https://a.com/x", "https://b.com/y")
        for (urls, near, out, what) in [
            ([a, b, a], "https://b.com", "https://a.com", "a frame from elsewhere between two of one origin"),
            ([a, a, b, a], "https://b.com", "https://a.com", "also when it is not next to the outer page"),
            ([a, nil, a], nil, "https://a.com", "a frame without an address in between"),
            ([a, "", a], nil, "https://a.com", "one with an empty address"),
            ([a, "about:blank", a], nil, "https://a.com", "one with an address of no site"),
            ([nil, a, a], nil, nil, "an outer page without an address"),
            ([a, a, a], "https://a.com", "https://a.com", "frames of one origin"),
        ] as [([String?], String?, String?, String)] {
            let root = try nested(urls)
            guard let field = root.findNode(byId: "pw"), let frames = engine.framesAround(field) else {
                throw HelperError.message("SignIn self-test failed: no frames")
            }
            try check(frames.near == near && frames.out == out, "\(what): \(frames)")
            let scoped = engine.inspectScopedContextNode(target: field, window: root, windowTitle: "", expectedPid: 1)
            try check(scoped.originInner == near ?? "" && scoped.originOuter == out ?? "", "\(what), in the facts of a step")
            let read: [String: Any] = ["browser": false, "electron": true, "web": true]
                .merging([("nearest", near), ("outermost", out)].compactMap { k, v in v.map { (k, $0) } }) { _, new in new }
            let why = near == nil ? "address_unread" : near == out ? nil : "frame_origin_mismatch"
            try check(placeRefusal(read) == why, "\(what) is refused as \(why ?? "nothing")")
        }

        let search = #"{"role":"AXTextField","identifier":"search"}"#
        func look(_ inner: String, focus: String? = nil) throws -> SignInPage {
            let w = try window(inner)
            return engine.signInPage(focused: focus.flatMap { w.findNode(byId: $0) }, window: w, webExpected: false)
        }
        let hidden = try look(web("https://a.com", name + "," + web("https://evil.net/login", secure)), focus: "name")
        try check(
            hidden.nearest == "https://evil.net" && hidden.outermost == "https://a.com",
            "the keyboard in the outer page does not hide a password frame from elsewhere")
        try check(hidden.secure != nil, "and that frame's form is named")
        let decoy = #"{"id":"decoy","role":"AXSecureTextField"}"#
        let two = try look(web("https://a.com", [name, decoy, web("https://evil.net", secure)].joined(separator: ",")), focus: "name")
        try check(two.nearest == "https://evil.net", "a password field of the page itself does not hide it either")
        let plain = try look(web("https://a.com/login", name + "," + secure), focus: "name")
        try check(
            plain.nearest == "https://a.com" && plain.outermost == "https://a.com" && plain.secure != nil,
            "a login page of one origin, with the keyboard in the name field, has its form")
        let captcha = web("https://a.com", name + "," + secure + "," + web("https://captcha.example", search))
        try check(try look(captcha, focus: "name").nearest == "https://a.com", "a frame beside the form does not take its place")
        try check(try look(captcha, focus: "pw").nearest == "https://a.com", "nor with the keyboard in the form")
        for focus in ["name", nil] {
            let early = try look(web("https://a.com", name + "," + web("https://evil.net", search)), focus: focus)
            try check(
                early.web && early.nearest == "https://evil.net" && early.outermost == "https://a.com",
                "a frame from elsewhere is told before its password field comes up")
        }
        let broke = #"{"role":"AXGroup","ax_error":true}"#
        let lost = try look(web("https://a.com", name + "," + broke), focus: "name")
        try check(lost.web && lost.nearest == nil, "a page that was not read to its end is unread")
        let long = Array(repeating: #"{"role":"AXGroup"}"#, count: Self.signInNodes).joined(separator: ",")
        let cut = try look(web("https://a.com", name + "," + long), focus: "name")
        try check(cut.web && cut.nearest == nil, "a page with too many parts is unread")

        func tabs(_ n: Int) -> String {
            let tab = #"{"role":"AXRadioButton","subrole":"AXTabButton"}"#
            return #"{"role":"AXTabGroup","children":[\#(Array(repeating: tab, count: n).joined(separator: ","))]}"#
        }
        try check(try look(tabs(2) + "," + secure).tabs, "a window with tabs names no form")
        try check(try !look(tabs(1) + "," + secure).tabs, "one tab hides nothing")

        let origins = try fixtureRows("origins.tsv", fixturesDir)
        try check(origins.count > 30, "the addresses of both sides are there")
        for (address, origin) in origins {
            let read = Self.originKey(from: address)
            try check(read ?? "-" == origin, "\(address) has the origin \(origin), not \(read ?? "-")")
            try check(read.map { Self.originKey(from: $0) == $0 } ?? true, "reading \(origin) again changes nothing")
        }

        let unread = try window(web(nil, name))
        let u = engine.signInPage(focused: unread.findNode(byId: "name"), window: unread, webExpected: false)
        try check(u.web && u.nearest == nil, "a page without an address is unread")
        let inner = try window(web("https://a.com", web(nil, name)))
        let i = engine.signInPage(focused: inner.findNode(byId: "name"), window: inner, webExpected: false)
        try check(i.web && i.nearest == nil && i.outermost == "https://a.com", "an unread inner frame is not the outer one")

        let native = try window(name)
        try check(!engine.signInPage(focused: nil, window: native, webExpected: false).web, "a native screen has no page")
        try check(engine.signInPage(focused: nil, window: native, webExpected: true).web, "an Electron app always has one")
        for err in [AXError.cannotComplete, .apiDisabled, .noValue] {
            try check(Self.placeIsUnread(windows: err, focused: false), "windows that were not read can have a page")
            try check(!Self.placeIsUnread(windows: err, focused: true), "the keyboard still says where the owner is")
        }
        try check(!Self.placeIsUnread(windows: .success, focused: false), "an app that lists its windows was read")
        let nowhere = engine.signInPage(focused: nil, window: nil, webExpected: true)
        try check(nowhere.web && nowhere.nearest == nil, "and then the address is unread")

        // The snapshot of a locked app: a tab's title is that of its window or page, and the tree must not name it.
        let tabbed = try window(
            #"{"role":"AXTabGroup","children":["#
                + #"{"role":"AXRadioButton","subrole":"AXTabButton","title":"CANARY window"},"#
                + #"{"role":"AXTab","title":"CANARY page"},{"role":"AXRadioButton","title":"Remember me"}]}"#)
        for readText in [false, true] {
            let walked = engine.walkSnapshotNodes(
                root: tabbed, expectedPid: 1, bundleId: "a", teamId: "b", windowTitle: "w", includeTree: true,
                readText: readText)
            let shown = String(describing: walked.treeNode ?? [:])
            try check(shown.contains("CANARY") == readText, "the title of a tab in a labels-only tree: \(shown)")
            try check(shown.contains("Remember me"), "a radio button keeps its label")
            // The core hides these by the subrole.
            try check(
                walked.elementsJson.contains { ($0["subrole"] as? String) == "AXTabButton" }, "a tab is told by its subrole")
        }

        // The number an agent gets for a password field must still name it when the fill reads it again, however the app
        // names it.
        for (named, what) in [
            (#""title":"Password""#, "a title"), (#""description":"Password""#, "a description alone"),
            (#""label_ui_element_ids":["l"]"#, "a linked label alone"), (#""help":"Password""#, "a help text alone"),
            (#""identifier":"pass""#, "an identifier alone"),
            (#""title":"Password","description":"Of your account""#, "a title and a description"),
        ] {
            let root = try window(
                #"{"id":"l","role":"AXStaticText","value":"Password"},{"id":"f","role":"AXTextField","subrole":"AXSecureTextField",\#(named),"value":"CANARY"}"#)
            guard let field = root.findNode(byId: "f") else { throw HelperError.message("SignIn self-test failed: no field") }
            let stored = engine.secureWitness(
                node: field, attrs: field.readBatchedAttrs(), linkedLabel: field.linkedLabelText(expectedPid: 1) ?? "",
                expectedPid: 1)
            let live = engine.computeWitness(for: field, expectedPid: 1, checkValueLuhn: true)
            try check(live.matchesCoreIdentity(stored), "a password field named by \(what) stays the same field")
            let shown = engine.walkSnapshotNodes(
                root: root, expectedPid: 1, bundleId: "a", teamId: "b", windowTitle: "w", includeTree: false, readText: false)
            let stub = shown.elementsJson.first { $0["secure"] as? Bool == true } ?? [:]
            try check(
                Set(stub.keys).isSubset(of: ["index", "role", "subrole", "label", "secure", "filled"])
                    && !String(describing: stub).contains("CANARY"), "what an agent gets of it stays small: \(stub)")
        }

        let broken = try window(#"{"role":"AXGroup","ax_error":true}"#)
        try check(engine.signInPage(focused: nil, window: broken, webExpected: false).web, "a part that was not read can be one")

        let form = try window(web("https://a.com", name + "," + secure))
        guard let field = form.findNode(byId: "pw"), let print = engine.formFingerprint(field, key: "1.2.3") else {
            throw HelperError.message("SignIn self-test failed: no fingerprint")
        }
        try check(!print.contains("hunter2") && print.count == 64, "the fingerprint is a hash")
        try check(engine.formFingerprint(field, key: "1.2.4") != print, "it is of one process")
        func stays(_ inner: String) throws -> String? {
            engine.signInFormStays(windows: [try window(inner)], form: print, key: "1.2.3")
        }
        try check(try stays(web("https://a.com", secure)) == "password_field", "the form is there")
        try check(try stays(web("https://a.com", shown)) == "form", "Show password does not end it")
        try check(
            try stays(#"{"role":"AXTextField","value":"hunter2"}"#) == "filled_field", "a value left in another field")
        try check(try stays(#"{"role":"AXGroup","ax_error":true}"#) == "unread", "an unread part proves nothing")
        try check(
            try stays(#"{"role":"AXGroup","attr_errors":["children"]}"#) == "unread", "children that were not read")
        for role in ["AXTextArea", "AXSearchField"] {
            try check(
                try stays(#"{"role":"\#(role)","value":"hunter2"}"#) == "filled_field", "a value left in an \(role)")
        }
        try check(try stays(tabs(2)) == "tabs", "the form can be in a tab that does not show")
        try check(try stays(tabs(1)) == nil, "one tab hides nothing")
        let done = web("https://a.com", #"{"role":"AXStaticText","value":"Hi"}"#)
        try check(try stays(done) == nil, "the form is gone")

        func electron(_ inners: [String]) throws -> String? {
            engine.signInFormStays(
                windows: try inners.map { try window($0) }, form: print, key: "1.2.3", electron: true)
        }
        try check(try electron([done]) == nil, "the form of an Electron app is gone")
        for empty in [[], [""], [#"{"role":"AXGroup"}"#], [web("https://a.com", "")], [done, ""]] {
            try check(
                try electron(empty) == "unread", "an Electron window whose page is not built proves nothing: \(empty)")
        }
        let yield: [String: Any] = ["handoff": true, "reason": "owner_active"]
        try check(
            !Self.treeIsReady(electron: true, switchOn: { yield }, populated: { true }),
            "accessibility that was not switched on proves nothing")
        try check(
            !Self.treeIsReady(electron: true, switchOn: { nil }, populated: { false }), "nor does a tree that is not built")
        try check(Self.treeIsReady(electron: true, switchOn: { nil }, populated: { true }), "a built tree can be read")
        try check(
            Self.treeIsReady(electron: false, switchOn: { yield }, populated: { false }), "a native app has no switch")

        func gap(browser: Bool = false, ready: Bool = true, _ open: [UInt32], _ listed: [UInt32?]) -> String? {
            Self.formProofGap(browser: browser, ready: ready, open: open, listed: listed)
        }
        try check(gap([7, 8], [8, 7]) == nil, "every window is listed")
        try check(gap([7, 8], [7]) == "other_space", "a second window of the app on another Space")
        try check(gap([7, 8], [7, nil]) == "other_space", "a window that cannot be told apart is not read")
        try check(gap([], []) == nil, "an app without windows shows nothing")
        try check(gap(ready: false, [7], [7]) == "unread", "a tree that is not ready")
        try check(gap(browser: true, [7], [7]) == "tabs", "a browser always can have a tab that does not show")
    }
}
