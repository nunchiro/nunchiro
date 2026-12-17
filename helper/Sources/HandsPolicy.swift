import AppKit
import Darwin
import Foundation
import Security

/// Process start timestamp used with PID to defeat PID-reuse TOCTOU races.
struct ProcStartStamp: Equatable, Hashable {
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
    /// Electron now, or when the owner added the app. Good for a careful read, never for a fill.
    let isElectron: Bool
    /// The bundle of this very process has the Electron framework in it now.
    let hasElectronNow: Bool
    let localizedName: String
    let executableName: String
    /// The common name of the certificate that signed the verified process.
    let certificateName: String?
}

/// Allowlist entry supplied by `nunchiro-core` for `apps` enumeration.
struct AllowlistSpec {
    let bundleId: String
    let teamId: String
    let electron: Bool
    let allowBrowser: Bool
}

private struct StaticVerifyCacheKey: Hashable {
    let pid: pid_t
    let startStamp: ProcStartStamp
    let bundleIdLower: String
    let teamId: String
}

/// Defense-in-depth policy enforcer inside `Nunchiro Hands.app`.
///
/// Mirrors `crates/nunchiro-safety/src/hands.rs` and verifies live process code signatures via
/// Security.framework (`SecCodeCopyGuestWithAttributes` + `SecCodeCheckValidity` +
/// `SecCodeCopySigningInformation` on dynamic `SecCode` + strict multi-arch `SecStaticCodeCheckValidity`)
/// immediately before any AX call.
enum HandsPolicy {
    static let applePlatformTeamId = "APPLE"

    // Security.framework dynamic status bits (`<Security/CSCommon.h>`).
    private static let csStatusValid: UInt32 = 0x0000_0001
    private static let csStatusDebugged: UInt32 = 0x1000_0000

    private static let staticCacheLock = NSLock()
    private static var verifiedStaticKeys: Set<StaticVerifyCacheKey> = []
    private static let maxStaticCacheEntries = 64

    private static let nunchiroBundles = [
        "dev.nunchiro",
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
        "com.keepersecurity.passwordmanager",
        "com.nordpass.macos",
        "com.nordsec.nordpass",
        "com.siber.roboform",
        "com.sibersystems.roboformmac",
        "com.keepassium.mac",
        "com.keepassium",
        "com.outercorner.secrets",
        "com.mseven.msecuremac",
        "com.mseven.msecure",
    ]
    private static let keychainBundles = ["com.apple.keychainaccess"]
    private static let settingsBundles = [
        "com.apple.systempreferences",
        "com.apple.systemsettings",
        "com.apple.settings",
    ]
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
        "com.apple.coreauthui",
        "com.apple.authorizationpromptservice",
        "com.apple.authenticationservicescore",
    ]
    private static let tailscaleBundles = [
        "io.tailscale.ipn.macsys",
        "io.tailscale.ipn.macos",
    ]

    /// Bundle IDs excluded from `SCContentSharingPickerConfiguration.excludedBundleIDs`
    /// (hard-denied apps + Nunchiro app & Hands helper bundles, including canonical macOS casing).
    static var hardDeniedBundleIdsForPicker: [String] {
        var ids = Set<String>([
            "dev.nunchiro.app",
            "dev.nunchiro.app.rc",
            "dev.nunchiro.app.hands",
            "dev.nunchiro.app.rc.hands",
            "com.apple.Terminal",
            "com.apple.Passwords",
            "com.apple.SecurityAgent",
            "com.apple.UserNotificationCenter",
            "com.apple.SystemPreferences",
            "com.apple.SystemSettings",
            "com.1password.1password",
            "com.googlecode.iterm2",
        ])
        if let selfId = Bundle.main.bundleIdentifier, !selfId.isEmpty {
            ids.insert(selfId)
        }
        for group in [
            nunchiroBundles,
            passwordBundles,
            keychainBundles,
            settingsBundles,
            terminalBundles,
            systemDialogBundles,
            tailscaleBundles,
        ] {
            for b in group {
                ids.insert(b)
            }
        }
        return ids.sorted()
    }

    private static let nunchiroNames: Set<String> = [
        "nunchiro", "nunchiro rc", "nunchiro hands", "nunchiro-hands", "nunchiro-app",
    ]
    private static let passwordNames: Set<String> = [
        "passwords", "1password", "1password 7", "1password 8", "bitwarden",
        "keepassxc", "keepassx", "dashlane", "lastpass", "enpass",
        "proton pass", "protonpass", "macpass", "strongbox",
        "keeper", "keeper password manager", "nordpass", "roboform", "keepassium", "msecure",
    ]
    private static let keychainNames: Set<String> = ["keychain access", "keychainaccess"]
    private static let settingsNames: Set<String> = [
        "system settings", "system preferences", "systempreferences", "systemsettings",
    ]
    private static let terminalNames: Set<String> = [
        "terminal", "iterm", "iterm2", "ghostty", "wezterm", "wezterm-gui",
        "alacritty", "kitty", "warp", "hyper", "tabby", "rio",
    ]
    private static let systemDialogNames: Set<String> = [
        "securityagent", "coreservicesuiagent", "usernotificationcenter", "tcc", "tccd",
        "systemuiserver", "loginwindow", "authorizationhosthelper",
        "localauthenticationremoteui", "osduihelper", "universalaccessauthwarn", "authtrampoline",
        "coreauthui", "authorizationpromptservice", "authenticationservicesagent",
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
        "com.duckduckgo.macos.browser",
        "org.torproject.torbrowser",
        "org.mozilla.librewolf",
        "ai.perplexity.comet",
        "com.openai.atlas",
    ]
    private static let browserNames: Set<String> = [
        "safari", "safari technology preview", "google chrome", "google chrome canary",
        "google chrome beta", "google chrome dev", "chrome", "firefox", "firefox nightly",
        "firefox developer edition", "arc", "brave", "brave browser", "microsoft edge",
        "edge", "dia", "orion", "vivaldi", "opera", "opera gx", "zen", "zen browser", "chromium",
        "duckduckgo", "tor browser", "librewolf", "comet", "chatgpt atlas",
    ]

    /// Pure ASCII lowercase (immune to locale / Unicode case-folding quirks).
    static func asciiLower(_ s: String) -> String {
        String(decoding: s.utf8.map { b in
            (b >= UInt8(ascii: "A") && b <= UInt8(ascii: "Z")) ? (b + 32) : b
        }, as: UTF8.self)
    }

    static func asciiEqualIgnoreCase(_ a: String, _ b: String) -> Bool {
        asciiLower(a) == asciiLower(b)
    }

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
        var lowered = asciiLower(lastComponent.trimmingCharacters(in: .whitespacesAndNewlines))
        if lowered.hasSuffix(".app") {
            lowered = String(lowered.dropLast(4)).trimmingCharacters(in: .whitespacesAndNewlines)
        }
        for marker in [" browser helper", " login helper", " helper", " launcher"] {
            if let range = lowered.range(of: marker) {
                return String(lowered[..<range.lowerBound]).trimmingCharacters(in: .whitespacesAndNewlines)
            }
        }
        for suffix in ["-helper", "-launcher"] {
            if lowered.hasSuffix(suffix) {
                return String(lowered.dropLast(suffix.count)).trimmingCharacters(in: .whitespacesAndNewlines)
            }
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
            let lower = asciiLower(bundle.trimmingCharacters(in: .whitespacesAndNewlines))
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
            let lower = asciiLower(bundle.trimmingCharacters(in: .whitespacesAndNewlines))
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

    /// Builds a strict macOS Security.framework requirement string for a validated
    /// `(signingId, expectedTeamId)` pair. Accepts Apple platform (`anchor apple`), Developer ID,
    /// Apple Development, and Mac App Store leaf certs (paired with validated `actualTeamId`).
    static func buildRequirementString(signingId: String, expectedTeamId: String) throws -> String {
        guard isValidBundleId(signingId) else {
            throw HelperError.message("hands_app_not_allowed: invalid signed identifier")
        }
        guard isValidTeamId(expectedTeamId) else {
            throw HelperError.message("hands_app_not_allowed: invalid expected team_id")
        }
        if expectedTeamId == applePlatformTeamId {
            return "identifier \"\(signingId)\" and anchor apple"
        }
        return "identifier \"\(signingId)\" and anchor apple generic and ("
            + "(certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = \"\(expectedTeamId)\")"
            + " or (certificate 1[field.1.2.840.113635.100.6.2.1] and certificate leaf[subject.OU] = \"\(expectedTeamId)\")"
            + " or certificate leaf[field.1.2.840.113635.100.6.1.9]"
            + ")"
    }

    private static func isStaticCheckCached(_ key: StaticVerifyCacheKey) -> Bool {
        staticCacheLock.lock()
        defer { staticCacheLock.unlock() }
        return verifiedStaticKeys.contains(key)
    }

    private static func recordStaticCheckPassed(_ key: StaticVerifyCacheKey) {
        staticCacheLock.lock()
        defer { staticCacheLock.unlock() }
        if verifiedStaticKeys.count >= maxStaticCacheEntries {
            verifiedStaticKeys.removeAll(keepingCapacity: true)
        }
        verifiedStaticKeys.insert(key)
    }

    /// Verifies a live running process against both the immutable hard denylist and its
    /// code-signed `(expectedBundleId, expectedTeamId)` identity via macOS Security.framework.
    /// Without an `expectedTeamId` the team is the one the validated signature names, and the same checks prove it.
    /// When `expectedStartStamp` is provided, also verifies the PID was not reused since snapshot.
    static func verifyLiveProcess(
        pid: pid_t,
        expectedBundleId: String,
        expectedTeamId knownTeamId: String?,
        electronHint: Bool,
        allowBrowser: Bool,
        expectedStartStamp: ProcStartStamp? = nil
    ) throws -> VerifiedTargetProcess {
        guard isValidBundleId(expectedBundleId) else {
            throw HelperError.message("hands_app_not_allowed: invalid expected bundle_id")
        }
        guard knownTeamId.map(isValidTeamId) ?? true else {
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
              asciiEqualIgnoreCase(liveBid, expectedBundleId) else {
            throw HelperError.message("hands_app_not_allowed: running process bundle_id is missing or mismatches expected target")
        }
        if isPersonalBrowser(bundleId: app.bundleIdentifier, names: allNames) && !allowBrowser {
            throw HelperError.message("hands_app_not_allowed: personal browser requires explicit allow_browser opt-in")
        }

        // Dynamic code-signature verification via Security.framework (fail-closed):
        // 1. Acquire guest SecCode and validate it BEFORE reading any signing info.
        let attrs: NSDictionary = [kSecGuestAttributePid: NSNumber(value: pid)]
        var guestCode: SecCode?
        let guestSt = SecCodeCopyGuestWithAttributes(nil, attrs, [], &guestCode)
        guard guestSt == errSecSuccess, let guest = guestCode else {
            throw HelperError.message("hands_app_not_allowed: target process has no verifiable code signature (OSStatus=\(guestSt))")
        }
        let preValidSt = SecCodeCheckValidity(guest, [], nil)
        guard preValidSt == errSecSuccess else {
            throw HelperError.message("hands_app_not_allowed: target process failed dynamic code validity check (OSStatus=\(preValidSt))")
        }

        // 2. Read signing + dynamic status information directly from validated `guest`.
        var infoRef: CFDictionary?
        let infoFlags = SecCSFlags(rawValue: kSecCSSigningInformation | kSecCSDynamicInformation)
        let guestAsStatic = unsafeBitCast(guest, to: SecStaticCode.self)
        let infoSt = SecCodeCopySigningInformation(guestAsStatic, infoFlags, &infoRef)
        guard infoSt == errSecSuccess, let info = infoRef as? [String: Any] else {
            throw HelperError.message("hands_app_not_allowed: unable to read dynamic signing information (OSStatus=\(infoSt))")
        }

        // 3. Require CS_VALID and reject CS_DEBUGGED (debugged/injected processes).
        let rawStatus: UInt32? = (info[kSecCodeInfoStatus as String] as? UInt32)
            ?? (info[kSecCodeInfoStatus as String] as? NSNumber)?.uint32Value
        guard let status = rawStatus else {
            throw HelperError.message("hands_app_not_allowed: dynamic code-signing status missing")
        }
        guard (status & csStatusValid) != 0 else {
            throw HelperError.message("hands_app_not_allowed: target process code signature status is not valid")
        }
        guard (status & csStatusDebugged) == 0 else {
            throw HelperError.message("hands_app_denied: debugged or injected target process is forbidden")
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

        // 4. Require valid reverse-DNS bundle ID and pure ASCII case-insensitive equality before building SecRequirement.
        guard isValidBundleId(signingId), asciiEqualIgnoreCase(signingId, expectedBundleId) else {
            throw HelperError.message("hands_app_not_allowed: code-signed bundle_id mismatch (got `\(signingId)`)")
        }
        if let pb = plistBundleId, !pb.isEmpty, !asciiEqualIgnoreCase(pb, expectedBundleId) {
            throw HelperError.message("hands_app_not_allowed: signed Info.plist bundle_id mismatch (got `\(pb)`)")
        }

        // 5. Confirm team ID from validated guest info and verify against strict requirement.
        let expectedTeamId = knownTeamId ?? (actualTeamId.isEmpty ? applePlatformTeamId : actualTeamId)
        guard isValidTeamId(expectedTeamId) else {
            throw HelperError.message("hands_app_not_allowed: code-signed team_id is invalid")
        }
        let isAppleExpected = expectedTeamId == applePlatformTeamId
        if isAppleExpected {
            guard actualTeamId.isEmpty else {
                throw HelperError.message("hands_app_not_allowed: expected Apple platform signature without third-party team_id")
            }
        } else {
            guard actualTeamId == expectedTeamId else {
                throw HelperError.message("hands_app_not_allowed: code-signed team_id mismatch")
            }
        }

        let reqString = try buildRequirementString(signingId: signingId, expectedTeamId: expectedTeamId)
        var reqRef: SecRequirement?
        let reqSt = SecRequirementCreateWithString(reqString as CFString, [], &reqRef)
        guard reqSt == errSecSuccess, let requirement = reqRef else {
            throw HelperError.message("hands_app_not_allowed: failed to build SecRequirement (OSStatus=\(reqSt))")
        }
        let validSt = SecCodeCheckValidity(guest, [], requirement)
        guard validSt == errSecSuccess else {
            throw HelperError.message("hands_app_not_allowed: live code signature validity check failed (OSStatus=\(validSt))")
        }

        // 6. Verify full multi-arch & resource integrity via SecStaticCodeCheckValidity (cached per (pid, startStamp)).
        let cacheKey = StaticVerifyCacheKey(
            pid: pid,
            startStamp: stamp,
            bundleIdLower: asciiLower(expectedBundleId),
            teamId: expectedTeamId
        )
        if !isStaticCheckCached(cacheKey) {
            var staticCodeRef: SecStaticCode?
            let staticSt = SecCodeCopyStaticCode(guest, [], &staticCodeRef)
            guard staticSt == errSecSuccess, let staticCode = staticCodeRef else {
                throw HelperError.message("hands_app_not_allowed: unable to inspect static code signature (OSStatus=\(staticSt))")
            }
            let strictFlags = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSStrictValidate)
            let staticValidSt = SecStaticCodeCheckValidity(staticCode, strictFlags, requirement)
            guard staticValidSt == errSecSuccess else {
                throw HelperError.message("hands_app_not_allowed: strict multi-arch static code signature check failed (OSStatus=\(staticValidSt))")
            }
            // Every App Store app has the same Apple leaf certificate, so the requirement alone does not tell its team.
            var staticInfoRef: CFDictionary?
            let staticInfoSt = SecCodeCopySigningInformation(
                staticCode, SecCSFlags(rawValue: kSecCSSigningInformation), &staticInfoRef)
            let staticTeamId = (staticInfoRef as? [String: Any])?[kSecCodeInfoTeamIdentifier as String] as? String
            guard staticInfoSt == errSecSuccess, (staticTeamId ?? "") == actualTeamId else {
                throw HelperError.message("hands_app_not_allowed: static code-signed team_id mismatch")
            }
            recordStaticCheckPassed(cacheKey)
        }

        // Re-check process start timestamp AFTER signature validation to close PID-reuse window.
        guard let stampAfter = processStartStamp(pid: pid), stampAfter == stamp else {
            throw HelperError.message("hands_handoff: ref_stale: target pid \(pid) changed during signature check")
        }

        var certificateName: CFString?
        if let leaf = (info[kSecCodeInfoCertificates as String] as? [SecCertificate])?.first {
            SecCertificateCopyCommonName(leaf, &certificateName)
        }
        let hasElectron = isElectronBundle(bundleURL: resolvedBundleURL)
        return VerifiedTargetProcess(
            pid: pid,
            startStamp: stamp,
            bundleId: signingId,
            teamId: isAppleExpected ? applePlatformTeamId : actualTeamId,
            isApplePlatform: isAppleExpected,
            isElectron: electronHint || hasElectron,
            hasElectronNow: hasElectron,
            localizedName: localizedName,
            executableName: execName,
            certificateName: certificateName as String?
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
                && app.bundleIdentifier.map { asciiEqualIgnoreCase($0, bundleId) } == true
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
