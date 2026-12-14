import AppKit
import CoreGraphics
import CryptoKit
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

/// Element bounding box relative to its enclosing window frame for ring overlay rendering.
struct ElementRing: Equatable {
    let x: Double
    let y: Double
    let w: Double
    let h: Double
    let windowW: Double
    let windowH: Double

    func toDict() -> [String: Double] {
        [
            "x": x,
            "y": y,
            "w": w,
            "h": h,
            "window_w": windowW,
            "window_h": windowH,
        ]
    }
}

enum WitnessCaptureOutcome {
    case captured(pngData: Data, sha256: String, width: Int, height: Int)
    case unavailable(reason: String, detail: String)
}

enum WitnessPickOutcome {
    case captured(pngData: Data, sha256: String, width: Int, height: Int, windowID: CGWindowID, windowTitle: String)
    case unavailable(reason: String, detail: String)
}

struct VerifiedWindowFilter {
    let filter: SCContentFilter
    let bundleId: String
    let pid: pid_t
    let procStartStamp: ProcStartStamp
    let windowID: CGWindowID
    let windowTitle: String
}

/// Streamless on-demand PNG witness capture using `SCContentSharingPicker` (`stream: nil`) ->
/// `SCContentFilter` -> `SCScreenshotManager.captureImage`.
///
/// Strictly zero `SCStream` creation or streaming (live streaming belongs to a separate phase).
/// Any missing, cancelled, expired, or headless capture fails closed with `pixel_witness_unavailable`.
@MainActor
final class WitnessCapture: NSObject, SCContentSharingPickerObserver {
    static let shared = WitnessCapture()

    /// Keep raw PNG comfortably under `CoreClient.maxFrameBytes` (480 KiB) after base64 expansion.
    static let maxRawPngBytes = 320 * 1024
    private static let widthSteps: [Int] = [1280, 960, 720]
    private static let pickerTimeoutSeconds: UInt64 = 30

    private enum PickerOutcome {
        case selected(SCContentFilter)
        case cancelled
        case failed(String)
    }

    private var filtersByKey: [String: SCContentFilter] = [:]
    private var latestWindowIDByBundle: [String: CGWindowID] = [:]
    private var pendingContinuation: CheckedContinuation<PickerOutcome, Never>?
    private var timeoutTask: Task<Void, Never>?

    private override init() {
        super.init()
    }

    /// Computes a clamped window-relative element bounding box for element-ring rendering.
    nonisolated static func computeElementRing(elementFrame: CGRect, windowFrame: CGRect) -> ElementRing? {
        guard windowFrame.width > 0, windowFrame.height > 0,
              elementFrame.width > 0, elementFrame.height > 0,
              windowFrame.origin.x.isFinite, windowFrame.origin.y.isFinite,
              elementFrame.origin.x.isFinite, elementFrame.origin.y.isFinite
        else {
            return nil
        }
        let relX = elementFrame.minX - windowFrame.minX
        let relY = elementFrame.minY - windowFrame.minY
        let clampedLeft = max(0.0, min(relX, windowFrame.width))
        let clampedTop = max(0.0, min(relY, windowFrame.height))
        let clampedRight = max(clampedLeft, min(relX + elementFrame.width, windowFrame.width))
        let clampedBottom = max(clampedTop, min(relY + elementFrame.height, windowFrame.height))
        let w = clampedRight - clampedLeft
        let h = clampedBottom - clampedTop
        guard w > 0, h > 0 else { return nil }
        return ElementRing(
            x: (clampedLeft * 100).rounded() / 100,
            y: (clampedTop * 100).rounded() / 100,
            w: (w * 100).rounded() / 100,
            h: (h * 100).rounded() / 100,
            windowW: (windowFrame.width * 100).rounded() / 100,
            windowH: (windowFrame.height * 100).rounded() / 100
        )
    }

    /// Verifies that `filter.contentRect` matches the target AX window frame size within `tolerance`.
    nonisolated static func contentRectMatchesWindowFrame(
        contentRect: CGRect,
        windowFrame: CGRect,
        tolerance: CGFloat = 4.0
    ) -> Bool {
        guard contentRect.width.isFinite, contentRect.height.isFinite,
              windowFrame.width.isFinite, windowFrame.height.isFinite,
              contentRect.width > 0, contentRect.height > 0,
              windowFrame.width > 0, windowFrame.height > 0
        else {
            return false
        }
        return abs(contentRect.width - windowFrame.width) <= tolerance
            && abs(contentRect.height - windowFrame.height) <= tolerance
    }

    private static func filterKey(bundleId: String, windowID: CGWindowID) -> String {
        "\(HandsPolicy.asciiLower(bundleId))\u{1f}\(windowID)"
    }

    func hasCachedFilter(bundleId: String, windowID: CGWindowID) -> Bool {
        guard windowID != kCGNullWindowID else { return false }
        return filtersByKey[Self.filterKey(bundleId: bundleId, windowID: windowID)] != nil
    }

    /// Returns an owner-consented, `(bundleId, pid, CGWindowID)`-verified cached `SCContentFilter`
    /// for live single-window streaming (macOS 15.2+ `includedWindows` single-window check; fails
    /// closed on macOS < 15.2, hard-denied apps, or stale/closed windows).
    func verifiedCachedFilter(
        bundleId: String,
        expectedPid: pid_t,
        expectedStartStamp: ProcStartStamp,
        expectedWindowID: CGWindowID?
    ) -> VerifiedWindowFilter? {
        guard #available(macOS 15.2, *) else {
            return nil
        }
        guard HandsPolicy.hardDenylistCategory(bundleId: bundleId, names: []) == nil else {
            return nil
        }
        guard let liveStamp = HandsPolicy.processStartStamp(pid: expectedPid),
              liveStamp == expectedStartStamp
        else {
            return nil
        }
        let lowerBundle = HandsPolicy.asciiLower(bundleId.trimmingCharacters(in: .whitespacesAndNewlines))
        guard !lowerBundle.isEmpty else { return nil }
        let targetWid = expectedWindowID ?? latestWindowIDByBundle[lowerBundle]
        guard let wid = targetWid, wid != kCGNullWindowID else {
            return nil
        }
        let exactKey = Self.filterKey(bundleId: bundleId, windowID: wid)
        guard let filter = filtersByKey[exactKey] else {
            return nil
        }
        let rect = filter.contentRect
        guard rect.width.isFinite, rect.height.isFinite, rect.width > 0, rect.height > 0 else {
            filtersByKey.removeValue(forKey: exactKey)
            return nil
        }
        let windows = filter.includedWindows
        guard windows.count == 1,
              let win = windows.first,
              win.windowID == wid,
              let ownerApp = win.owningApplication,
              !ownerApp.bundleIdentifier.isEmpty,
              HandsPolicy.asciiEqualIgnoreCase(ownerApp.bundleIdentifier, bundleId),
              ownerApp.processID == expectedPid
        else {
            filtersByKey.removeValue(forKey: exactKey)
            return nil
        }
        return VerifiedWindowFilter(
            filter: filter,
            bundleId: bundleId,
            pid: expectedPid,
            procStartStamp: liveStamp,
            windowID: win.windowID,
            windowTitle: win.title ?? ""
        )
    }

    /// Evicts cached `SCContentFilter` handles belonging to `bundleId` (e.g. on AppRevoke/LeaseRevoke).
    func evictFilters(forBundleId bundleId: String) {
        let lower = HandsPolicy.asciiLower(bundleId.trimmingCharacters(in: .whitespacesAndNewlines))
        let prefix = "\(lower)\u{1f}"
        guard prefix.count > 1 else { return }
        for key in filtersByKey.keys where key.hasPrefix(prefix) {
            filtersByKey.removeValue(forKey: key)
        }
        latestWindowIDByBundle.removeValue(forKey: lower)
    }

    /// Drops all cached `SCContentFilter` handles (called on disarm, lease end, or kill-switch).
    func clearFilters() {
        filtersByKey.removeAll()
        latestWindowIDByBundle.removeAll()
        finishPicker(.cancelled)
        SCContentSharingPicker.shared.isActive = false
        SCContentSharingPicker.shared.remove(self)
    }

    /// Verifies that `filter` strictly matches the target `(bundleId, targetWindowID, windowFrame)`.
    private func verifyFilter(
        _ filter: SCContentFilter,
        bundleId: String,
        targetWindowID: CGWindowID,
        windowFrame: CGRect
    ) -> Bool {
        guard targetWindowID != kCGNullWindowID else { return false }
        guard Self.contentRectMatchesWindowFrame(
            contentRect: filter.contentRect,
            windowFrame: windowFrame,
            tolerance: 4.0
        ) else {
            return false
        }
        if #available(macOS 15.2, *) {
            let windows = filter.includedWindows
            guard windows.count == 1, let win = windows.first else {
                return false
            }
            guard win.windowID == targetWindowID else {
                return false
            }
            guard let ownerBundle = win.owningApplication?.bundleIdentifier,
                  !ownerBundle.isEmpty,
                  HandsPolicy.asciiEqualIgnoreCase(ownerBundle, bundleId)
            else {
                return false
            }
            return true
        } else {
            // Fail closed on macOS < 15.2 where `SCContentFilter.includedWindows` is unavailable;
            // never accept a size-only match without OS-verified (bundleId, CGWindowID) identity.
            return false
        }
    }

    /// Owner-consented streamless picker flow: presents `SCContentSharingPicker` (ZERO `SCStream`),
    /// strictly verifies OS window identity (`includedWindows` on macOS 15.2+; fails closed on older
    /// macOS), caches the filter for `(bundleId, windowID)` for the active lease lifetime, and
    /// captures an on-demand PNG via `SCScreenshotManager.captureImage`.
    func pickAndCaptureWindowPNG(
        bundleId: String,
        expectedPid: pid_t,
        expectedWindowID: CGWindowID?
    ) async -> WitnessPickOutcome {
        var displayCount: UInt32 = 0
        let dispErr = CGGetActiveDisplayList(0, nil, &displayCount)
        if dispErr != .success || displayCount == 0 {
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "no active display detected (headless Mac)"
            )
        }
        guard #available(macOS 15.2, *) else {
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "macOS 15.2 or newer is required to verify SCContentFilter window identity"
            )
        }
        if let targetWid = expectedWindowID, targetWid == kCGNullWindowID {
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "invalid target window_id"
            )
        }
        let pickerOutcome = await presentStreamlessPicker()
        switch pickerOutcome {
        case .selected(let filter):
            let rect = filter.contentRect
            guard rect.width.isFinite, rect.height.isFinite, rect.width > 0, rect.height > 0 else {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: "selected window filter reported empty bounds"
                )
            }
            let windows = filter.includedWindows
            guard windows.count == 1, let win = windows.first, win.windowID != kCGNullWindowID else {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: "selected content filter must target exactly one window"
                )
            }
            guard let ownerApp = win.owningApplication,
                  !ownerApp.bundleIdentifier.isEmpty,
                  HandsPolicy.asciiEqualIgnoreCase(ownerApp.bundleIdentifier, bundleId),
                  ownerApp.processID == expectedPid
            else {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: "selected window does not belong to the leased target app"
                )
            }
            if let targetWid = expectedWindowID, win.windowID != targetWid {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: "selected window did not match requested window_id"
                )
            }
            let exactKey = Self.filterKey(bundleId: bundleId, windowID: win.windowID)
            filtersByKey[exactKey] = filter
            latestWindowIDByBundle[HandsPolicy.asciiLower(bundleId)] = win.windowID
            let shot = await capturePNG(filter: filter)
            switch shot {
            case let .captured(pngData, sha256, width, height):
                return .captured(
                    pngData: pngData,
                    sha256: sha256,
                    width: width,
                    height: height,
                    windowID: win.windowID,
                    windowTitle: win.title ?? ""
                )
            case let .unavailable(reason, detail):
                filtersByKey.removeValue(forKey: exactKey)
                return .unavailable(reason: reason, detail: detail)
            }
        case .cancelled:
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "owner cancelled window sharing picker"
            )
        case .failed(let msg):
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: msg
            )
        }
    }

    /// Captures one single-window PNG on demand via a strictly window-bound cached `SCContentFilter`
    /// or (ONLY when `allowPicker` is explicitly `true`) the streamless `SCContentSharingPicker`.
    func captureWindowPNG(
        bundleId: String,
        windowID: CGWindowID,
        windowFrame: CGRect,
        allowPicker: Bool = false
    ) async -> WitnessCaptureOutcome {
        var displayCount: UInt32 = 0
        let dispErr = CGGetActiveDisplayList(0, nil, &displayCount)
        if dispErr != .success || displayCount == 0 {
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "no active display detected (headless Mac)"
            )
        }
        guard windowID != kCGNullWindowID,
              windowFrame.width > 0, windowFrame.height > 0,
              windowFrame.width.isFinite, windowFrame.height.isFinite
        else {
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "target window CGWindowID or bounds could not be verified"
            )
        }

        let exactKey = Self.filterKey(bundleId: bundleId, windowID: windowID)

        if let cached = filtersByKey[exactKey] {
            if verifyFilter(cached, bundleId: bundleId, targetWindowID: windowID, windowFrame: windowFrame) {
                let outcome = await capturePNG(filter: cached)
                if case .captured = outcome {
                    return outcome
                }
            }
            // Cached filter mismatched, expired, or window closed: evict and fail closed.
            filtersByKey.removeValue(forKey: exactKey)
            if !allowPicker {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: "cached window filter expired or no longer matches target window"
                )
            }
        }

        guard allowPicker else {
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "no active window witness filter for this lease"
            )
        }

        let pickerOutcome = await presentStreamlessPicker()
        switch pickerOutcome {
        case .selected(let filter):
            guard verifyFilter(filter, bundleId: bundleId, targetWindowID: windowID, windowFrame: windowFrame) else {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: "selected window filter did not match target app window"
                )
            }
            filtersByKey[exactKey] = filter
            latestWindowIDByBundle[HandsPolicy.asciiLower(bundleId)] = windowID
            return await capturePNG(filter: filter)
        case .cancelled:
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "owner cancelled window sharing picker"
            )
        case .failed(let msg):
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: msg
            )
        }
    }

    private func presentStreamlessPicker() async -> PickerOutcome {
        // Never overwrite an active continuation without resuming it cleanly first.
        if pendingContinuation != nil {
            finishPicker(.cancelled)
        }
        let picker = SCContentSharingPicker.shared
        var cfg = SCContentSharingPickerConfiguration()
        cfg.allowedPickerModes = [.singleWindow]
        cfg.allowsChangingSelectedContent = true
        cfg.excludedBundleIDs = HandsPolicy.hardDeniedBundleIdsForPicker
        picker.defaultConfiguration = cfg
        picker.add(self)
        picker.isActive = true
        defer {
            picker.isActive = false
            picker.remove(self)
        }

        return await withCheckedContinuation { cont in
            self.pendingContinuation = cont
            self.timeoutTask?.cancel()
            self.timeoutTask = Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: Self.pickerTimeoutSeconds * 1_000_000_000)
                self?.finishPicker(.failed("timed out waiting for window sharing picker"))
            }
            picker.present(using: .window)
        }
    }

    private func finishPicker(_ outcome: PickerOutcome) {
        timeoutTask?.cancel()
        timeoutTask = nil
        guard let cont = pendingContinuation else { return }
        pendingContinuation = nil
        cont.resume(returning: outcome)
    }

    // MARK: - SCContentSharingPickerObserver (streamless: stream is always nil)

    nonisolated func contentSharingPicker(_ picker: SCContentSharingPicker, didCancelFor stream: SCStream?) {
        Task { @MainActor [weak self] in
            self?.finishPicker(.cancelled)
        }
    }

    nonisolated func contentSharingPicker(
        _ picker: SCContentSharingPicker,
        didUpdateWith filter: SCContentFilter,
        for stream: SCStream?
    ) {
        Task { @MainActor [weak self] in
            self?.finishPicker(.selected(filter))
        }
    }

    nonisolated func contentSharingPickerStartDidFailWithError(_ error: any Error) {
        let desc = error.localizedDescription
        Task { @MainActor [weak self] in
            self?.finishPicker(.failed(desc))
        }
    }

    // MARK: - Streamless SCScreenshotManager capture

    private func capturePNG(filter: SCContentFilter) async -> WitnessCaptureOutcome {
        let rect = filter.contentRect
        let scale = max(1.0, Double(filter.pointPixelScale))
        let naturalW = max(1.0, rect.width * scale)
        let naturalH = max(1.0, rect.height * scale)

        for maxWidth in Self.widthSteps {
            let capW = min(Double(maxWidth), naturalW)
            let ratio = capW / naturalW
            let targetW = max(1, Int(capW.rounded()))
            let targetH = max(1, Int((naturalH * ratio).rounded()))

            let cfg = SCStreamConfiguration()
            cfg.width = targetW
            cfg.height = targetH
            cfg.showsCursor = false

            do {
                let cgImage: CGImage = try await withCheckedThrowingContinuation { cont in
                    SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg) { image, err in
                        if let err {
                            cont.resume(throwing: err)
                        } else if let image {
                            cont.resume(returning: image)
                        } else {
                            cont.resume(throwing: HelperError.message("SCScreenshotManager returned empty image"))
                        }
                    }
                }
                guard let pngData = encodePNG(cgImage) else {
                    return .unavailable(reason: "pixel_witness_unavailable", detail: "PNG encoding failed")
                }
                if pngData.count <= Self.maxRawPngBytes || maxWidth == Self.widthSteps.last {
                    guard pngData.count <= Self.maxRawPngBytes else {
                        return .unavailable(
                            reason: "pixel_witness_unavailable",
                            detail: "captured PNG exceeded \(Self.maxRawPngBytes) byte cap"
                        )
                    }
                    let sha = SHA256.hash(data: pngData).map { String(format: "%02x", $0) }.joined()
                    return .captured(
                        pngData: pngData,
                        sha256: sha,
                        width: cgImage.width,
                        height: cgImage.height
                    )
                }
            } catch {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: error.localizedDescription
                )
            }
        }
        return .unavailable(reason: "pixel_witness_unavailable", detail: "window capture did not produce a PNG")
    }

    private func encodePNG(_ image: CGImage) -> Data? {
        let mutable = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(
            mutable,
            UTType.png.identifier as CFString,
            1,
            nil
        ) else {
            return nil
        }
        CGImageDestinationAddImage(dest, image, nil)
        guard CGImageDestinationFinalize(dest) else { return nil }
        let data = mutable as Data
        let magic: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
        guard data.count >= 8 && Array(data.prefix(8)) == magic else { return nil }
        return data
    }
}
