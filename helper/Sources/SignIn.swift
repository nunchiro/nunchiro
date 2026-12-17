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
}

extension AXEngine {
    private static let signInNodes = 1500
    private static let signInSeconds: Double = 0.8
    private static let formFieldRoles: Set<String> = ["AXTextField", "AXSecureTextField", "AXComboBox"]

    /// The chain from `node` to its window. Nil when it breaks off before one: an outer frame could be missing. A web page
    /// lives in a process of its own, so a node of another process is read too.
    private func chainToWindow(_ node: any AXNode) -> [(node: any AXNode, attrs: BatchedNodeAttrs)]? {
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

    /// Looks through `window` from the top, so a page is found before what is in it.
    private func findPage(in window: any AXNode) -> (secure: (any AXNode)?, web: (any AXNode)?, complete: Bool) {
        let deadline = Date().addingTimeInterval(Self.signInSeconds)
        var queue: [any AXNode] = [window]
        var at = 0
        var web: (any AXNode)?
        var complete = true
        while at < queue.count {
            if at >= Self.signInNodes || Date() >= deadline { return (nil, web, false) }
            let node = queue[at]
            at += 1
            let attrs = node.readBatchedAttrs()
            if attrs.role.status == .error || attrs.subrole.status == .error {
                complete = false
                continue
            }
            if Self.isSecureAttrs(attrs) { return (node, web, complete) }
            if web == nil, attrs.role.value == "AXWebArea" { web = node }
            let (children, status) = node.childrenWithStatus()
            if status == .error { complete = false }
            queue.append(contentsOf: children)
        }
        return (nil, web, complete)
    }

    /// The page that has the keyboard, else the one with a password field, else the first one of the window.
    func signInPage(focused: (any AXNode)?, window: (any AXNode)?, webExpected: Bool) -> SignInPage {
        var page = SignInPage(web: webExpected)
        var start: (any AXNode)?
        if let focused {
            if isSingleSecureNode(focused) { page.secure = focused }
            let inPage = chainToWindow(focused)?.contains { $0.attrs.role.value == "AXWebArea" } ?? false
            if page.secure != nil || inPage { start = focused }
        }
        if start == nil, let window {
            let found = findPage(in: window)
            page.secure = found.secure
            start = found.secure ?? found.web
            if start == nil && !found.complete { page.web = true }
        }
        guard let start else { return page }
        guard let chain = chainToWindow(start) else {
            page.web = true
            return page
        }
        let pages = chain.filter { $0.attrs.role.value == "AXWebArea" }
        if let near = pages.first, let out = pages.last {
            page.web = true
            page.nearest = near.attrs.url.value.flatMap(Self.originKey(from:))
            page.outermost = out.attrs.url.value.flatMap(Self.originKey(from:))
        }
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

    /// Why the form cannot be called gone; nil when it is gone. Every window is read to its last node: a password field,
    /// the form's own field, a filled one-line field, or anything unread keeps the lock.
    func signInFormStays(windows: [any AXNode], form: String, key: String) -> String? {
        let deadline = Date().addingTimeInterval(maxSnapshotSeconds)
        var queue = windows
        var at = 0
        while at < queue.count {
            if at >= maxVisitedNodes || Date() >= deadline { return "unread" }
            let node = queue[at]
            at += 1
            let attrs = node.readBatchedAttrs()
            if attrs.hasReadError { return "unread" }
            if Self.isSecureAttrs(attrs) { return "password_field" }
            if Self.formFieldRoles.contains(attrs.role.value ?? "") {
                guard let name = formFingerprint(node, key: key) else { return "unread" }
                if name == form { return "form" }
                let (value, status, _) = node.rawValueWithStatus(role: attrs.role.value ?? "", maxBytes: 64)
                if status == .error { return "unread" }
                if !(value ?? "").isEmpty { return "filled_field" }
            }
            let (children, status) = node.childrenWithStatus()
            if status == .error { return "unread" }
            queue.append(contentsOf: children)
        }
        return nil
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

    private static func identity(_ proc: VerifiedTargetProcess) -> [String: Any] {
        [
            "bundle_id": proc.bundleId,
            "team_id": proc.teamId,
            "pid": Int(proc.pid),
            "start_sec": proc.startStamp.sec,
            "start_usec": proc.startStamp.usec,
        ]
    }

    private static func processKey(_ proc: VerifiedTargetProcess) -> String {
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
        var out = Self.identity(proc)
        out["app_name"] = proc.localizedName.isEmpty ? proc.executableName : proc.localizedName
        if proc.isApplePlatform {
            out["maker"] = "Apple"
        } else if let maker = AppIdentify.makerName(certificateName: proc.certificateName, teamId: proc.teamId) {
            out["maker"] = maker
        }
        let browser = HandsPolicy.isPersonalBrowser(
            bundleId: proc.bundleId, names: [proc.localizedName, proc.executableName])
        guard AXIsProcessTrusted() else {
            out["web"] = true
            return out
        }
        let app = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(app)
        _ = ensureElectronManualAX(proc: proc, appElement: app, waitForTree: true)
        let focused = axAttribute(app, kAXFocusedUIElementAttribute).flatMap { raw -> RealAXNode? in
            guard CFGetTypeID(raw) == AXUIElementGetTypeID() else { return nil }
            return RealAXNode(element: raw as! AXUIElement, timeoutSeconds: axTimeoutSeconds)
        }
        let windows = axWindows(of: app, expectedPid: proc.pid)
        let window = focusedOrMainWindow(of: app, expectedPid: proc.pid, fallbackWindows: windows)
            .map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) }
        let page = signInPage(focused: focused, window: window, webExpected: proc.isElectron || browser)
        out["web"] = page.web
        if let near = page.nearest { out["nearest"] = near }
        if let outer = page.outermost { out["outermost"] = outer }
        // Without its window's number the form could hide on another Space, so it is not named at all.
        if let secure = page.secure,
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
        let (raw, err) = axAttributeWithStatus(app, kAXWindowsAttribute)
        guard err == .success, let windows = raw as? [AXUIElement] else {
            out["why"] = "unread"
            return out
        }
        let list = CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]
        guard let list else {
            out["why"] = "unread"
            return out
        }
        // Accessibility lists the windows of this Space only: the form's own window has to be read or be closed.
        let open = list.contains { ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value == formWindow }
        let read = windows.contains { w in
            resolveWindowID(pid: proc.pid, windowElement: w, windowTitle: axString(w, kAXTitleAttribute) ?? "")?.0
                == formWindow
        }
        if open && !read {
            out["why"] = "other_space"
            return out
        }
        let nodes = windows.map { RealAXNode(element: $0, timeoutSeconds: axTimeoutSeconds) }
        if let why = signInFormStays(windows: nodes, form: form, key: Self.processKey(proc)) {
            out["why"] = why
            return out
        }
        out["gone"] = true
        return out
    }

    static func runSignInSelfTest() throws {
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

        let unread = try window(web(nil, name))
        let u = engine.signInPage(focused: unread.findNode(byId: "name"), window: unread, webExpected: false)
        try check(u.web && u.nearest == nil, "a page without an address is unread")
        let inner = try window(web("https://a.com", web(nil, name)))
        let i = engine.signInPage(focused: inner.findNode(byId: "name"), window: inner, webExpected: false)
        try check(i.web && i.nearest == nil && i.outermost == "https://a.com", "an unread inner frame is not the outer one")

        let native = try window(name)
        try check(!engine.signInPage(focused: nil, window: native, webExpected: false).web, "a native screen has no page")
        try check(engine.signInPage(focused: nil, window: native, webExpected: true).web, "an Electron app always has one")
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
        try check(try stays(web("https://a.com", #"{"role":"AXStaticText","value":"Hi"}"#)) == nil, "the form is gone")
    }
}
