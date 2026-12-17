import AppKit
import Foundation
import Security

/// Says who a running app is, for the owner's first card about it: the names and the signer come from the live
/// process's verified signature, never from the agent that asks.
enum AppIdentify {
    static func run(args: [String: Any]) throws -> [String: Any] {
        guard let bundleId = args["bundle_id"] as? String, HandsPolicy.isValidBundleId(bundleId) else {
            throw HelperError.message("hands_app_not_allowed: invalid bundle_id")
        }
        // Before the process lookup, so a forbidden app is refused the same way whether it runs or not.
        if let cat = HandsPolicy.hardDenylistCategory(bundleId: bundleId, names: []) {
            throw HelperError.message("hands_app_denied: app is on the immutable hard denylist (\(cat))")
        }
        let candidates = NSWorkspace.shared.runningApplications.filter { app in
            !app.isTerminated
                && app.bundleIdentifier.map { HandsPolicy.asciiEqualIgnoreCase($0, bundleId) } == true
        }
        var lastError: Error = HelperError.message(
            "hands_app_not_allowed: `\(bundleId)` is not open on this Mac; open it, then ask again")
        for app in candidates {
            do {
                return try identify(pid: app.processIdentifier, bundleId: bundleId)
            } catch {
                lastError = error
            }
        }
        throw lastError
    }

    private static func identify(pid: pid_t, bundleId: String) throws -> [String: Any] {
        guard let stamp = HandsPolicy.processStartStamp(pid: pid) else {
            throw HelperError.message("hands_app_not_allowed: target application pid \(pid) is unavailable")
        }
        let claim = try claimedSigner(pid: pid)
        // The claim is only a guess until this proves it for the same process: every field below is of a verified app.
        let proc = try HandsPolicy.verifyLiveProcess(
            pid: pid,
            expectedBundleId: bundleId,
            expectedTeamId: claim.teamId,
            electronHint: false,
            allowBrowser: true,
            expectedStartStamp: stamp
        )
        var out: [String: Any] = [
            "bundle_id": proc.bundleId,
            "team_id": proc.teamId,
            "app_name": proc.localizedName.isEmpty ? proc.executableName : proc.localizedName,
            "electron": proc.isElectron,
            "browser": HandsPolicy.isPersonalBrowser(
                bundleId: proc.bundleId, names: [proc.localizedName, proc.executableName]),
        ]
        if proc.isApplePlatform {
            out["maker"] = "Apple"
        } else if let maker = makerName(certificateName: claim.certificateName, teamId: proc.teamId) {
            out["maker"] = maker
        }
        return out
    }

    /// The signer the process names for itself. An empty team is Apple's own or no real signature; the check that
    /// follows tells them apart.
    private static func claimedSigner(pid: pid_t) throws -> (teamId: String, certificateName: String?) {
        let attrs: NSDictionary = [kSecGuestAttributePid: NSNumber(value: pid)]
        var guestCode: SecCode?
        var infoRef: CFDictionary?
        guard SecCodeCopyGuestWithAttributes(nil, attrs, [], &guestCode) == errSecSuccess,
              let guest = guestCode,
              SecCodeCopySigningInformation(
                  unsafeBitCast(guest, to: SecStaticCode.self),
                  SecCSFlags(rawValue: kSecCSSigningInformation), &infoRef) == errSecSuccess,
              let info = infoRef as? [String: Any] else {
            throw HelperError.message("hands_app_not_allowed: target process has no verifiable code signature")
        }
        let team = (info[kSecCodeInfoTeamIdentifier as String] as? String) ?? ""
        var name: CFString?
        if let leaf = (info[kSecCodeInfoCertificates as String] as? [SecCertificate])?.first {
            SecCertificateCopyCommonName(leaf, &name)
        }
        return (team.isEmpty ? HandsPolicy.applePlatformTeamId : team, name as String?)
    }

    /// `Example Inc.` of `Developer ID Application: Example Inc. (ABCDE12345)`. Nil when the certificate does not name
    /// the developer, as the App Store's own does not.
    static func makerName(certificateName: String?, teamId: String) -> String? {
        guard let name = certificateName,
              let kind = name.range(of: ": "),
              let team = name.range(of: " (\(teamId))", options: [.backwards, .anchored]),
              kind.upperBound < team.lowerBound else {
            return nil
        }
        return String(name[kind.upperBound..<team.lowerBound])
    }

    static func runSelfTest() throws {
        let team = "ABCDE12345"
        let names: [(String?, String?)] = [
            ("Developer ID Application: Example Inc. (ABCDE12345)", "Example Inc."),
            ("Developer ID Application: A: B (C) (ABCDE12345)", "A: B (C)"),
            ("Developer ID Application: Example Inc. (OTHER12345)", nil),
            ("Apple Mac OS Application Signing", nil),
            (nil, nil),
        ]
        for (certificate, want) in names {
            let got = makerName(certificateName: certificate, teamId: team)
            guard got == want else {
                throw HelperError.message("AppIdentify.makerName self-test failed: \(got ?? "nil")")
            }
        }
        for (bundle, want) in [
            ("com.apple.Terminal", "hands_app_denied"),
            ("not a bundle id", "hands_app_not_allowed"),
            ("com.example.not-running-anywhere", "is not open on this Mac"),
        ] {
            do {
                _ = try run(args: ["bundle_id": bundle])
                throw HelperError.message("AppIdentify.run accepted \(bundle)")
            } catch {
                guard error.localizedDescription.contains(want) else {
                    throw HelperError.message(
                        "AppIdentify.run self-test failed for \(bundle): \(error.localizedDescription)")
                }
            }
        }
    }
}
