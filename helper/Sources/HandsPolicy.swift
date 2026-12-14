import AppKit
import Darwin
import Foundation
import Security

/// Process start timestamp used with PID to defeat PID-reuse TOCTOU races.
struct ProcStartStamp: Equatable {
    let sec: UInt64
    let usec: UInt64
}

/// Verified identity of a live running macOS process.
struct VerifiedTargetProcess {
    let pid: pid_t
    let startStamp: ProcStartStamp
    let bundleId: String
    let teamId: String
    let isApplePlatform: Bool
    let isElectron: Bool
    let localizedName: String
    let executableName: String
}

/// Allowlist entry supplied by `nunchiro-core` for `apps` enumeration.
struct AllowlistSpec {
    let bundleId: String
    let teamId: String
    let electron: Bool
    let allowBrowser: Bool
}

/// Defense-in-depth policy enforcer inside `Nunchiro Hands.app`.
///
/// Mirrors `crates/nunchiro-safety/src/hands.rs` and verifies live process code signatures via
/// Security.framework (`SecCodeCopyGuestWithAttributes` + `SecCodeCopySigningInformation` +
/// `SecCodeCheckValidity`) immediately before any AX call.
enum HandsPolicy {
    static let applePlatformTeamId = "APPLE"

    private static let nunchiroBundles = [
        "dev.nunchiro.app",
        "dev.nunchiro.hands",
    ]
    private static let passwordBundles = [
        "com.apple.passwords",
        "com.1password.1password",
        "com.1password",
        "com.agilebits.onepassword",
        "com.agilebits.onepassword4",
        "com.agilebits.onepassword7",
        "com.agilebits.onepassword-osx",
        "2bua8c4s2c.com.agilebits.onepassword",
        "2bua8c4s2c.com.agilebits.onepassword7",
        "2bua8c4s2c.com.agilebits.onepassword-osx",
        "com.bitwarden.desktop",
        "com.bitwarden",
        "org.keepassxc.keepassxc",
        "org.keepassxc",
        "com.dashlane.dashlane",
        "com.dashlane",
        "com.lastpass.lastpass",
        "com.lastpass",
        "in.sinew.enpass",
        "in.sinew.enpass-desktop",
        "me.proton.pass",
        "ch.protonmail.pass",
        "com.hicknhacksoftware.macpass",
        "com.strongboxsafe.strongbox",
        "com.strongboxsafe",
        "com.markmcguill.strongbox",
    ]
    private static let keychainBundles = ["com.apple.keychainaccess"]
    private static let settingsBundles = ["com.apple.systempreferences"]
    private static let terminalBundles = [
        "com.apple.terminal",
        "com.googlecode.iterm2",
        "com.mitchellh.ghostty",
        "com.github.wez.wezterm",
        "org.alacritty",
        "io.alacritty",
        "net.kovidgoyal.kitty",
        "dev.warp.warp",
        "co.zeit.hyper",
        "org.tabby",
        "org.eugeny.tabby",
        "com.raphaelamorim.rio",
        "com.rio.terminal",
    ]
    private static let systemDialogBundles = [
        "com.apple.securityagent",
        "com.apple.coreservices.uiagent",
        "com.apple.usernotificationcenter",
        "com.apple.tcc",
        "com.apple.systemuiserver",
        "com.apple.loginwindow",
        "com.apple.authorizationhosthelper",
        "com.apple.localauthentication.remoteui",
        "com.apple.localauthenticationremoteui",
        "com.apple.osduihelper",
        "com.apple.universalaccessauthwarn",
        "com.apple.security.authtrampoline",
    ]
    private static let tailscaleBundles = [
        "io.tailscale.ipn.macsys",
        "io.tailscale.ipn.macos",
    ]

    private static let nunchiroNames: Set<String> = [
        "nunchiro", "nunchiro rc", "nunchiro hands", "nunchiro-hands",
    ]
    private static let passwordNames: Set<String> = [
        "passwords", "1password", "1password 7", "1password 8", "bitwarden",
        "keepassxc", "keepassx", "dashlane", "lastpass", "enpass",
        "proton pass", "protonpass", "macpass", "strongbox",
    ]
    private static let keychainNames: Set<String> = ["keychain access", "keychainaccess"]
    private static let settingsNames: Set<String> = [
        "system settings", "system preferences", "systempreferences",
    ]
    private static let terminalNames: Set<String> = [
        "terminal", "iterm", "iterm2", "ghostty", "wezterm", "wezterm-gui",
        "alacritty", "kitty", "warp", "hyper", "tabby", "rio",
    ]
    private static let systemDialogNames: Set<String> = [
        "securityagent", "coreservicesuiagent", "usernotificationcenter", "tcc", "tccd",
        "systemuiserver", "loginwindow", "authorizationhosthelper",
        "localauthenticationremoteui", "osduihelper", "universalaccessauthwarn", "authtrampoline",
    ]
    private static let tailscaleNames: Set<String> = [
        "tailscale", "tailscaled", "io.tailscale.ipn.macsys", "io.tailscale.ipn.macos",
    ]

    private static let browserBundles = [
        "com.apple.safari",
        "com.apple.safaritechnologypreview",
        "com.google.chrome",
        "org.mozilla.firefox",
        "org.mozilla.firefoxdeveloperedition",
        "org.mozilla.nightly",
        "company.thebrowser.browser",
        "com.brave.browser",
        "com.microsoft.edgemac",
        "company.thebrowser.dia",
        "com.kagi.kagimacos",
        "com.vivaldi.vivaldi",
        "com.operasoftware.opera",
        "com.operasoftware.operagx",
        "app.zen-browser.zen",
        "app.zen-browser",
        "io.github.zen-browser.zen",
        "org.chromium.chromium",
    ]
    private static let browserNames: Set<String> = [
        "safari", "safari technology preview", "google chrome", "google chrome canary",
        "google chrome beta", "google chrome dev", "chrome", "firefox", "firefox nightly",
        "firefox developer edition", "arc", "brave", "brave browser", "microsoft edge",
        "edge", "dia", "orion", "vivaldi", "opera", "opera gx", "zen", "zen browser", "chromium",
    ]

    static func isValidBundleId(_ bundleId: String) -> Bool {
        let bytes = Array(bundleId.utf8)
        if bytes.isEmpty || bytes.count > 255 || !bytes.contains(UInt8(ascii: ".")) {
            return false
        }
        if bytes.first == UInt8(ascii: ".") || bytes.last == UInt8(ascii: ".") || bundleId.contains("..") {
            return false
        }
        return bytes.allSatisfy { b in
            (b >= UInt8(ascii: "A") && b <= UInt8(ascii: "Z"))
                || (b >= UInt8(ascii: "a") && b <= UInt8(ascii: "z"))
                || (b >= UInt8(ascii: "0") && b <= UInt8(ascii: "9"))
                || b == UInt8(ascii: ".") || b == UInt8(ascii: "-") || b == UInt8(ascii: "_")
        }
    }

    static func isValidTeamId(_ teamId: String) -> Bool {
        if teamId == applePlatformTeamId {
            return true
        }
        let bytes = Array(teamId.utf8)
        guard bytes.count == 10 else { return false }
        return bytes.allSatisfy { b in
            (b >= UInt8(ascii: "A") && b <= UInt8(ascii: "Z"))
                || (b >= UInt8(ascii: "0") && b <= UInt8(ascii: "9"))
        }
    }

    static func normalizeName(_ raw: String) -> String {
        let lastComponent = raw.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? raw
        var lowered = lastComponent.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if lowered.hasSuffix(".app") {
            lowered = String(lowered.dropLast(4)).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let range = lowered.range(of: " helper") {
            return String(lowered[..<range.lowerBound]).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if lowered.hasSuffix("-helper") {
            return String(lowered.dropLast(7)).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return lowered
    }

    private static func bundleMatches(_ lowerBundle: String, pattern: String) -> Bool {
        if lowerBundle == pattern { return true }
        guard lowerBundle.hasPrefix(pattern) else { return false }
        let idx = lowerBundle.index(lowerBundle.startIndex, offsetBy: pattern.count)
        let ch = lowerBundle[idx]
        return ch == "." || ch == "-"
    }

    static func hardDenylistCategory(bundleId: String?, names: [String]) -> String? {
        if let bundle = bundleId {
            let lower = bundle.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            let groups: [([String], String)] = [
                (nunchiroBundles, "nunchiro_self"),
                (passwordBundles, "password_manager"),
                (keychainBundles, "keychain_access"),
                (settingsBundles, "system_settings"),
                (terminalBundles, "terminal_emulator"),
                (systemDialogBundles, "system_security_dialog"),
                (tailscaleBundles, "tailscale"),
            ]
            for (patterns, cat) in groups {
                if patterns.contains(where: { bundleMatches(lower, pattern: $0) }) {
                    return cat
                }
            }
            if let tail = lower.split(separator: ".").last.map(String.init),
               systemDialogNames.contains(tail) {
                return "system_security_dialog"
            }
        }
        let nameGroups: [(Set<String>, String)] = [
            (nunchiroNames, "nunchiro_self"),
            (passwordNames, "password_manager"),
            (keychainNames, "keychain_access"),
            (settingsNames, "system_settings"),
            (terminalNames, "terminal_emulator"),
            (systemDialogNames, "system_security_dialog"),
            (tailscaleNames, "tailscale"),
        ]
        for raw in names {
            let norm = normalizeName(raw)
            if norm.isEmpty { continue }
            for (set, cat) in nameGroups {
                if set.contains(norm) {
                    return cat
                }
            }
        }
        return nil
    }

    static func isPersonalBrowser(bundleId: String?, names: [String]) -> Bool {
        if let bundle = bundleId {
            let lower = bundle.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if browserBundles.contains(where: { bundleMatches(lower, pattern: $0) }) {
                return true
            }
        }
        for raw in names {
            let norm = normalizeName(raw)
            if !norm.isEmpty && browserNames.contains(norm) {
                return true
            }
        }
        return false
    }

    static func processStartStamp(pid: pid_t) -> ProcStartStamp? {
        var bsdInfo = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.stride)
        let rc = proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &bsdInfo, size)
        guard rc == size else { return nil }
        return ProcStartStamp(sec: bsdInfo.pbi_start_tvsec, usec: bsdInfo.pbi_start_tvusec)
    }

    static func isElectronBundle(bundleURL: URL?) -> Bool {
        guard let resolved = bundleURL?.resolvingSymlinksInPath() else { return false }
        let frameworkPath = resolved
            .appendingPathComponent("Contents/Frameworks/Electron Framework.framework")
            .path
        return FileManager.default.fileExists(atPath: frameworkPath)
    }

    /// Verifies a live running process against both the immutable hard denylist and its
    /// code-signed `(expectedBundleId, expectedTeamId)` identity via macOS Security.framework.
    /// When `expectedStartStamp` is provided, also verifies the PID was not reused since snapshot.
    static func verifyLiveProcess(
        pid: pid_t,
        expectedBundleId: String,
        expectedTeamId: String,
        electronHint: Bool,
        allowBrowser: Bool,
        expectedStartStamp: ProcStartStamp? = nil
    ) throws -> VerifiedTargetProcess {
        guard isValidBundleId(expectedBundleId) else {
            throw HelperError.message("hands_app_not_allowed: invalid expected bundle_id")
        }
        guard isValidTeamId(expectedTeamId) else {
            throw HelperError.message("hands_app_not_allowed: invalid expected team_id")
        }
        if let cat = hardDenylistCategory(bundleId: expectedBundleId, names: []) {
            throw HelperError.message("hands_app_denied: app is on the immutable hard denylist (\(cat))")
        }
        guard let stamp = processStartStamp(pid: pid) else {
            throw HelperError.message("hands_handoff: ref_stale: target process \(pid) is no longer running")
        }
        if let wanted = expectedStartStamp, wanted != stamp {
            throw HelperError.message("hands_handoff: ref_stale: target pid \(pid) was reused by a new process")
        }
        guard let app = NSRunningApplication(processIdentifier: pid), !app.isTerminated else {
            throw HelperError.message("hands_app_not_allowed: target application pid \(pid) is unavailable")
        }

        let resolvedBundleURL = app.bundleURL?.resolvingSymlinksInPath()
        let resolvedExecURL = app.executableURL?.resolvingSymlinksInPath()
        let localizedName = app.localizedName ?? ""
        let execName = resolvedExecURL?.lastPathComponent ?? ""
        let bundleFolderName = resolvedBundleURL?.lastPathComponent ?? ""
        let allNames = [localizedName, execName, bundleFolderName].filter { !$0.isEmpty }

        if let cat = hardDenylistCategory(bundleId: app.bundleIdentifier, names: allNames) {
            throw HelperError.message("hands_app_denied: target process is on the immutable hard denylist (\(cat))")
        }
        guard let liveBid = app.bundleIdentifier,
              liveBid.caseInsensitiveCompare(expectedBundleId) == .orderedSame else {
            throw HelperError.message("hands_app_not_allowed: running process bundle_id is missing or mismatches expected target")
        }
        if isPersonalBrowser(bundleId: app.bundleIdentifier, names: allNames) && !allowBrowser {
            throw HelperError.message("hands_app_not_allowed: personal browser requires explicit allow_browser opt-in")
        }

        // Dynamic code-signature verification via Security.framework (fail-closed).
        let attrs: NSDictionary = [kSecGuestAttributePid: NSNumber(value: pid)]
        var guestCode: SecCode?
        let guestSt = SecCodeCopyGuestWithAttributes(nil, attrs, [], &guestCode)
        guard guestSt == errSecSuccess, let guest = guestCode else {
            throw HelperError.message("hands_app_not_allowed: target process has no verifiable code signature (OSStatus=\(guestSt))")
        }
        var staticCodeRef: SecStaticCode?
        let staticSt = SecCodeCopyStaticCode(guest, [], &staticCodeRef)
        guard staticSt == errSecSuccess, let staticCode = staticCodeRef else {
            throw HelperError.message("hands_app_not_allowed: unable to inspect static code signature (OSStatus=\(staticSt))")
        }
        var infoRef: CFDictionary?
        let infoFlags = SecCSFlags(rawValue: kSecCSSigningInformation)
        let infoSt = SecCodeCopySigningInformation(staticCode, infoFlags, &infoRef)
        guard infoSt == errSecSuccess, let info = infoRef as? [String: Any] else {
            throw HelperError.message("hands_app_not_allowed: unable to read signing information (OSStatus=\(infoSt))")
        }

        let signingId = (info[kSecCodeInfoIdentifier as String] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let plist = info[kSecCodeInfoPList as String] as? [String: Any]
        let plistBundleId = (plist?["CFBundleIdentifier"] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let actualTeamId = (info[kSecCodeInfoTeamIdentifier as String] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""

        if let cat = hardDenylistCategory(bundleId: signingId, names: allNames) {
            throw HelperError.message("hands_app_denied: signed identifier is on the immutable hard denylist (\(cat))")
        }
        if let pb = plistBundleId, let cat = hardDenylistCategory(bundleId: pb, names: []) {
            throw HelperError.message("hands_app_denied: Info.plist bundle identifier is on the immutable hard denylist (\(cat))")
        }
        if isPersonalBrowser(bundleId: signingId, names: []) && !allowBrowser {
            throw HelperError.message("hands_app_not_allowed: signed personal browser requires explicit allow_browser opt-in")
        }

        guard !signingId.isEmpty, signingId.caseInsensitiveCompare(expectedBundleId) == .orderedSame else {
            throw HelperError.message("hands_app_not_allowed: code-signed bundle_id mismatch (got `\(signingId)`)")
        }
        if let pb = plistBundleId, !pb.isEmpty, pb.caseInsensitiveCompare(expectedBundleId) != .orderedSame {
            throw HelperError.message("hands_app_not_allowed: signed Info.plist bundle_id mismatch (got `\(pb)`)")
        }

        let isAppleExpected = expectedTeamId == applePlatformTeamId
        let reqString: String
        if isAppleExpected {
            guard actualTeamId.isEmpty else {
                throw HelperError.message("hands_app_not_allowed: expected Apple platform signature without third-party team_id")
            }
            reqString = "identifier \"\(signingId)\" and anchor apple"
        } else {
            guard actualTeamId == expectedTeamId else {
                throw HelperError.message("hands_app_not_allowed: code-signed team_id mismatch")
            }
            reqString = "identifier \"\(signingId)\" and anchor apple generic and certificate leaf[subject.OU] = \"\(expectedTeamId)\""
        }

        var reqRef: SecRequirement?
        let reqSt = SecRequirementCreateWithString(reqString as CFString, [], &reqRef)
        guard reqSt == errSecSuccess, let requirement = reqRef else {
            throw HelperError.message("hands_app_not_allowed: failed to build SecRequirement (OSStatus=\(reqSt))")
        }
        let validSt = SecCodeCheckValidity(guest, [], requirement)
        guard validSt == errSecSuccess else {
            throw HelperError.message("hands_app_not_allowed: live code signature validity check failed (OSStatus=\(validSt))")
        }

        // Re-check process start timestamp AFTER SecCodeCheckValidity to close PID-reuse window.
        guard let stampAfter = processStartStamp(pid: pid), stampAfter == stamp else {
            throw HelperError.message("hands_handoff: ref_stale: target pid \(pid) changed during signature check")
        }

        let detectedElectron = electronHint || isElectronBundle(bundleURL: resolvedBundleURL)
        return VerifiedTargetProcess(
            pid: pid,
            startStamp: stamp,
            bundleId: signingId,
            teamId: isAppleExpected ? applePlatformTeamId : actualTeamId,
            isApplePlatform: isAppleExpected,
            isElectron: detectedElectron,
            localizedName: localizedName,
            executableName: execName
        )
    }

    /// Finds a running GUI application matching `bundleId` and verifies its live code signature.
    static func findAndVerifyApp(
        bundleId: String,
        expectedTeamId: String,
        electronHint: Bool,
        allowBrowser: Bool
    ) throws -> VerifiedTargetProcess {
        if let cat = hardDenylistCategory(bundleId: bundleId, names: []) {
            throw HelperError.message("hands_app_denied: app is on the immutable hard denylist (\(cat))")
        }
        let candidates = NSWorkspace.shared.runningApplications.filter { app in
            !app.isTerminated
                && app.bundleIdentifier?.caseInsensitiveCompare(bundleId) == .orderedSame
        }
        guard !candidates.isEmpty else {
            throw HelperError.message("hands_app_not_allowed: target app `\(bundleId)` is not running")
        }
        var lastErr: Error?
        for candidate in candidates {
            do {
                return try verifyLiveProcess(
                    pid: candidate.processIdentifier,
                    expectedBundleId: bundleId,
                    expectedTeamId: expectedTeamId,
                    electronHint: electronHint,
                    allowBrowser: allowBrowser
                )
            } catch {
                lastErr = error
            }
        }
        throw lastErr ?? HelperError.message("hands_app_not_allowed: target app `\(bundleId)` failed code-sign verification")
    }
}
