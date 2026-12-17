import AppKit
import Foundation

/// What the Mac apps settings show of the apps on this Mac: an app's own icon, and the apps that run now. Nothing here
/// reads a window, and no agent can ask for it.
@MainActor
enum AppCatalog {
    /// Twice the 32 points the page draws.
    private static let iconPixels = 64

    static func icon(args: [String: Any]) throws -> [String: Any] {
        guard let bundleId = args["bundle_id"] as? String, HandsPolicy.isValidBundleId(bundleId) else {
            throw HelperError.message("hands_app_not_allowed: invalid bundle_id")
        }
        guard let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleId) else {
            return [:]
        }
        guard let png = png(of: NSWorkspace.shared.icon(forFile: app.path)) else { return [:] }
        return ["png_b64": png.base64EncodedString()]
    }

    private static func png(of icon: NSImage) -> Data? {
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: iconPixels, pixelsHigh: iconPixels,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
        else { return nil }
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        icon.draw(in: NSRect(x: 0, y: 0, width: iconPixels, height: iconPixels))
        return bitmap.representation(using: .png, properties: [:])
    }

    /// The apps with a Dock icon that may be added. The core refuses the others again by their signature.
    static func running() -> [[String: Any]] {
        offered(NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular && !$0.isTerminated }
            .map { ($0.bundleIdentifier ?? "", $0.localizedName ?? "") })
    }

    private static func offered(_ apps: [(bundleId: String, name: String)]) -> [[String: Any]] {
        var seen = Set<String>()
        return apps
            .filter { app in
                HandsPolicy.isValidBundleId(app.bundleId)
                    && !app.name.isEmpty
                    && HandsPolicy.hardDenylistCategory(bundleId: app.bundleId, names: [app.name]) == nil
                    && !HandsPolicy.isPersonalBrowser(bundleId: app.bundleId, names: [app.name])
                    && seen.insert(app.bundleId.lowercased()).inserted
            }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
            .map { ["bundle_id": $0.bundleId, "name": $0.name] }
    }

    static func runSelfTest() throws {
        let names = offered([
            ("com.example.b", "Beta"), ("com.apple.Terminal", "Terminal"), ("com.google.Chrome", "Chrome"),
            ("com.example.a", "alpha"), ("com.example.A", "alpha"), ("", "Nameless"),
        ]).compactMap { $0["name"] as? String }
        guard names == ["alpha", "Beta"] else {
            throw HelperError.message("AppCatalog.offered self-test failed: \(names)")
        }
        guard let finder = try icon(args: ["bundle_id": "com.apple.finder"])["png_b64"] as? String,
              let data = Data(base64Encoded: finder), data.starts(with: [0x89, 0x50, 0x4E, 0x47])
        else {
            throw HelperError.message("AppCatalog.icon self-test failed: no picture of the Finder")
        }
        guard try icon(args: ["bundle_id": "com.example.not-on-this-mac"]).isEmpty else {
            throw HelperError.message("AppCatalog.icon self-test failed: an icon of no app")
        }
    }
}
