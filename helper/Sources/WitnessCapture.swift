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

    private static func filterKey(bundleId: String, windowTitle: String) -> String {
        "\(HandsPolicy.asciiLower(bundleId))\u{1f}\(windowTitle)"
    }

    private static func bundleFallbackKey(bundleId: String) -> String {
        HandsPolicy.asciiLower(bundleId)
    }

    func hasCachedFilter(bundleId: String, windowTitle: String) -> Bool {
        filtersByKey[Self.filterKey(bundleId: bundleId, windowTitle: windowTitle)] != nil
            || filtersByKey[Self.bundleFallbackKey(bundleId: bundleId)] != nil
    }

    /// Drops all cached `SCContentFilter` handles (called on disarm, lease end, or kill-switch).
    func clearFilters() {
        filtersByKey.removeAll()
        finishPicker(.cancelled)
        SCContentSharingPicker.shared.isActive = false
        SCContentSharingPicker.shared.remove(self)
    }

    /// Captures one single-window PNG on demand via a cached `SCContentFilter` or (when
    /// `allowPicker` is `true`) the streamless `SCContentSharingPicker` (`stream: nil`).
    func captureWindowPNG(
        bundleId: String,
        windowTitle: String,
        allowPicker: Bool
    ) async -> WitnessCaptureOutcome {
        var displayCount: UInt32 = 0
        let dispErr = CGGetActiveDisplayList(0, nil, &displayCount)
        if dispErr != .success || displayCount == 0 {
            return .unavailable(
                reason: "pixel_witness_unavailable",
                detail: "no active display detected (headless Mac)"
            )
        }

        let exactKey = Self.filterKey(bundleId: bundleId, windowTitle: windowTitle)
        let fallbackKey = Self.bundleFallbackKey(bundleId: bundleId)

        if let cached = filtersByKey[exactKey] ?? filtersByKey[fallbackKey] {
            let outcome = await capturePNG(filter: cached)
            if case .captured = outcome {
                return outcome
            }
            // Cached filter expired or window closed: evict and fail closed (or re-pick if allowed).
            filtersByKey.removeValue(forKey: exactKey)
            filtersByKey.removeValue(forKey: fallbackKey)
            if !allowPicker {
                return .unavailable(
                    reason: "pixel_witness_unavailable",
                    detail: "cached window filter expired or target window closed"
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
            filtersByKey[exactKey] = filter
            filtersByKey[fallbackKey] = filter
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
        let picker = SCContentSharingPicker.shared
        var cfg = SCContentSharingPickerConfiguration()
        cfg.allowedPickerModes = [.singleWindow]
        cfg.allowsChangingSelectedContent = true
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
