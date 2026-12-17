import CoreGraphics
import CoreMedia
import CoreVideo
import CryptoKit
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

private final class StreamRuntimeBox: @unchecked Sendable {
    struct Snapshot {
        var active = false
        var streamGen: UInt64 = 0
        var bundleId = ""
        var windowTitle = ""
        var pid: pid_t = 0
        var procStartStamp: ProcStartStamp?
        var windowID: CGWindowID = kCGNullWindowID
        var homePath = ""
        var socketPath = ""
        var tokenPath = ""
        var seq: UInt64 = 0
        var lastPushTime: TimeInterval = 0
        var pushing = false
        var consecutiveErrors = 0
    }

    private let lock = NSLock()
    private var nextGen: UInt64 = 0
    private var state = Snapshot()

    func configure(
        bundleId: String,
        windowTitle: String,
        pid: pid_t,
        procStartStamp: ProcStartStamp,
        windowID: CGWindowID,
        homePath: String,
        socketPath: String,
        tokenPath: String
    ) -> UInt64 {
        lock.lock()
        defer { lock.unlock() }
        nextGen &+= 1
        let gen = nextGen
        state = Snapshot(
            active: true,
            streamGen: gen,
            bundleId: bundleId,
            windowTitle: windowTitle,
            pid: pid,
            procStartStamp: procStartStamp,
            windowID: windowID,
            homePath: homePath,
            socketPath: socketPath,
            tokenPath: tokenPath,
            seq: 0,
            lastPushTime: 0,
            pushing: false,
            consecutiveErrors: 0
        )
        return gen
    }

    func isActive(gen: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return state.active && state.streamGen == gen
    }

    func activeBundleId() -> String? {
        lock.lock()
        defer { lock.unlock() }
        return state.active && !state.bundleId.isEmpty ? state.bundleId : nil
    }

    @discardableResult
    func clear() -> Snapshot? {
        lock.lock()
        defer { lock.unlock() }
        let prev = state.active ? state : nil
        state.active = false
        state.pushing = false
        state.bundleId = ""
        return prev
    }

    @discardableResult
    func clearIfGen(_ gen: UInt64) -> Snapshot? {
        lock.lock()
        defer { lock.unlock() }
        guard state.streamGen == gen else { return nil }
        let prev = state.active ? state : nil
        state.active = false
        state.pushing = false
        state.bundleId = ""
        return prev
    }

    func tryBeginPush(now: TimeInterval, minSpacing: TimeInterval) -> Snapshot? {
        lock.lock()
        defer { lock.unlock() }
        guard state.active,
              !state.pushing,
              now - state.lastPushTime >= minSpacing
        else {
            return nil
        }
        state.pushing = true
        state.lastPushTime = now
        state.seq &+= 1
        return state
    }

    func endPush() {
        lock.lock()
        state.pushing = false
        lock.unlock()
    }

    func recordPushSuccess() {
        lock.lock()
        state.consecutiveErrors = 0
        lock.unlock()
    }

    func recordPushFailure(hardReject: Bool, maxErrors: Int) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        state.consecutiveErrors += 1
        let shouldStop = hardReject || state.consecutiveErrors >= maxErrors
        if shouldStop {
            state.active = false
        }
        return shouldStop
    }
}

/// Single-window ScreenCaptureKit live stream manager strictly reusing owner-consented,
/// `(bundleId, pid, CGWindowID)`-verified `SCContentFilter` handles from `WitnessCapture`.
///
/// Invariants:
/// - Zero desktop/multi-window capture (`includedWindows.count == 1` on macOS 15.2+, fails closed < 15.2).
/// - `capturesAudio = false`, `showsCursor = false`, `minimumFrameInterval = CMTime(value: 1, timescale: 3)` (~3 fps).
/// - Downscaled JPEG <= 280 KiB (comfortably below `CoreClient.maxFrameBytes` 480 KiB after base64).
/// - Zero idle overhead: runs ONLY while explicitly started by owner window and stops immediately on
///   toggle OFF, watchdog expiry, lease end, eviction, window close, or Kill-Switch (`⌃⌥⌘.`).
@MainActor
final class LiveStream: NSObject, SCStreamOutput, SCStreamDelegate {
    static let shared = LiveStream()

    /// Maximum raw encoded JPEG frame payload (280 KiB -> ~373 KiB base64 < 480 KiB frame limit).
    nonisolated static let maxFrameRawBytes = 280 * 1024
    nonisolated static let maxDimension = 960
    nonisolated static let minFrameInterval = CMTime(value: 1, timescale: 3)
    private nonisolated static let minPushSpacingSeconds: TimeInterval = 0.30
    private nonisolated static let jpegQualities: [CGFloat] = [0.72, 0.55, 0.40]
    private nonisolated static let maxConsecutivePushErrors = 5

    private let outputQueue = DispatchQueue(
        label: "dev.nunchiro.hands.livestream",
        qos: .utility,
        autoreleaseFrequency: .workItem
    )
    private nonisolated let runtimeBox = StreamRuntimeBox()
    private var stream: SCStream?
    private var activeBundleId: String?
    private var streamGen: UInt64 = 0

    private override init() {
        super.init()
    }

    var isActive: Bool {
        stream != nil && activeBundleId != nil
    }

    /// Computes aspect-preserving dimensions capped strictly at `maxDimension`.
    nonisolated static func computeScaledDimensions(naturalWidth: Double, naturalHeight: Double) -> (Int, Int) {
        let w = max(1.0, naturalWidth.isFinite ? naturalWidth : 1.0)
        let h = max(1.0, naturalHeight.isFinite ? naturalHeight : 1.0)
        let maxSide = max(w, h)
        let scale = min(1.0, Double(maxDimension) / maxSide)
        let outW = max(2, min(maxDimension, Int((w * scale).rounded()) & ~1))
        let outH = max(2, min(maxDimension, Int((h * scale).rounded()) & ~1))
        return (outW, outH)
    }

    /// Builds a low-CPU, audio-free, OS-cursor-free `SCStreamConfiguration` (~3 fps).
    nonisolated static func makeStreamConfiguration(width: Int, height: Int) -> SCStreamConfiguration {
        let cfg = SCStreamConfiguration()
        cfg.width = max(2, min(width, maxDimension))
        cfg.height = max(2, min(height, maxDimension))
        cfg.capturesAudio = false
        cfg.showsCursor = false
        cfg.minimumFrameInterval = minFrameInterval
        cfg.queueDepth = 2
        cfg.pixelFormat = kCVPixelFormatType_32BGRA
        return cfg
    }

    /// Encodes `image` as JPEG strictly within `maxBytes` and verifies JPEG SOI magic (`FF D8 FF`).
    nonisolated static func encodeBoundedJPEG(_ image: CGImage, maxBytes: Int = maxFrameRawBytes) -> Data? {
        for quality in jpegQualities {
            let mutable = NSMutableData()
            guard let dest = CGImageDestinationCreateWithData(
                mutable,
                UTType.jpeg.identifier as CFString,
                1,
                nil
            ) else {
                return nil
            }
            let opts: [CFString: Any] = [kCGImageDestinationLossyCompressionQuality: quality]
            CGImageDestinationAddImage(dest, image, opts as CFDictionary)
            guard CGImageDestinationFinalize(dest) else { continue }
            let data = mutable as Data
            if data.count >= 3 && data.count <= maxBytes
                && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF
            {
                return data
            }
        }
        return nil
    }

    /// Starts a single-window `SCStream` reusing ONLY a verified cached `SCContentFilter`.
    /// Never pops a picker and fails closed on headless Mac or macOS < 15.2.
    func start(
        verified: VerifiedWindowFilter,
        homePath: String,
        socketPath: String,
        tokenPath: String
    ) async -> [String: Any] {
        var displayCount: UInt32 = 0
        if CGGetActiveDisplayList(0, nil, &displayCount) != .success || displayCount == 0 {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "no active display detected (headless Mac)",
            ]
        }
        guard #available(macOS 15.2, *) else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "macOS 15.2 or newer is required for verified single-window live stream",
            ]
        }
        guard HandsPolicy.hardDenylistCategory(bundleId: verified.bundleId, names: []) == nil else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "hard-denied app cannot be streamed",
            ]
        }
        let windows = verified.filter.includedWindows
        guard windows.count == 1,
              let win = windows.first,
              win.windowID == verified.windowID,
              let ownerApp = win.owningApplication,
              HandsPolicy.asciiEqualIgnoreCase(ownerApp.bundleIdentifier, verified.bundleId),
              ownerApp.processID == verified.pid
        else {
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "cached SCContentFilter is no longer valid for target window",
            ]
        }

        guard HandsPolicy.processStartStamp(pid: verified.pid) == verified.procStartStamp else {
            WitnessCapture.shared.evictFilters(forBundleId: verified.bundleId)
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": "target process changed before live stream start",
            ]
        }

        await stop(bundleId: nil)

        let rect = verified.filter.contentRect
        let scale = max(1.0, Double(verified.filter.pointPixelScale))
        let (targetW, targetH) = Self.computeScaledDimensions(
            naturalWidth: rect.width * scale,
            naturalHeight: rect.height * scale
        )
        let cfg = Self.makeStreamConfiguration(width: targetW, height: targetH)
        let scStream = SCStream(filter: verified.filter, configuration: cfg, delegate: self)

        let gen = runtimeBox.configure(
            bundleId: verified.bundleId,
            windowTitle: verified.windowTitle,
            pid: verified.pid,
            procStartStamp: verified.procStartStamp,
            windowID: verified.windowID,
            homePath: homePath,
            socketPath: socketPath,
            tokenPath: tokenPath
        )
        self.streamGen = gen

        do {
            try scStream.addStreamOutput(self, type: .screen, sampleHandlerQueue: outputQueue)
            try await scStream.startCapture()
            guard runtimeBox.isActive(gen: gen) && self.streamGen == gen else {
                try? scStream.removeStreamOutput(self, type: .screen)
                try? await scStream.stopCapture()
                return [
                    "handoff": true,
                    "reason": "pixel_witness_unavailable",
                    "detail": "live stream stopped while starting",
                ]
            }
            self.stream = scStream
            self.activeBundleId = verified.bundleId
            return [
                "ok": true,
                "active": true,
                "bundle_id": verified.bundleId,
                "window_id": UInt32(verified.windowID),
                "window_title": AXEngine.cleanAndRedactText(verified.windowTitle, maxLen: 200),
            ]
        } catch {
            try? scStream.removeStreamOutput(self, type: .screen)
            runtimeBox.clearIfGen(gen)
            return [
                "handoff": true,
                "reason": "pixel_witness_unavailable",
                "detail": error.localizedDescription,
            ]
        }
    }

    /// Stops the active `SCStream` if `bundleId` is nil or matches the streaming bundle.
    func stop(bundleId: String? = nil) async {
        if let target = bundleId?.trimmingCharacters(in: .whitespacesAndNewlines),
           !target.isEmpty,
           let cur = activeBundleId ?? runtimeBox.activeBundleId(),
           !HandsPolicy.asciiEqualIgnoreCase(cur, target)
        {
            return
        }
        self.streamGen &+= 1
        runtimeBox.clear()
        let active = self.stream
        self.stream = nil
        self.activeBundleId = nil
        BotCursorOverlay.shared.hide()
        if let active {
            try? active.removeStreamOutput(self, type: .screen)
            try? await active.stopCapture()
        }
    }

    /// Stops the stream of `bundleId` and waits until a frame on its way is out. `false`: it still runs.
    func drain(bundleId: String) async -> Bool {
        await stop(bundleId: bundleId)
        outputQueue.sync {}
        return runtimeBox.activeBundleId().map { !HandsPolicy.asciiEqualIgnoreCase($0, bundleId) } ?? true
    }

    /// Non-blocking synchronous kill-switch teardown safe for `performEmergencyKillSwitchExit`.
    func emergencyStopSync() {
        self.streamGen &+= 1
        runtimeBox.clear()
        let active = self.stream
        self.stream = nil
        self.activeBundleId = nil
        BotCursorOverlay.shared.hide()
        if let active {
            try? active.removeStreamOutput(self, type: .screen)
            active.stopCapture { _ in }
        }
    }

    /// Best-effort notification so core immediately flips `active: false` when helper stops
    /// unexpectedly (window closed, PID reuse, or consecutive push failures).
    nonisolated private static func notifyCoreStreamStopped(snap: StreamRuntimeBox.Snapshot) {
        guard !snap.bundleId.isEmpty,
              !snap.homePath.isEmpty,
              !snap.socketPath.isEmpty,
              !snap.tokenPath.isEmpty
        else {
            return
        }
        let req: [String: Any] = [
            "op": "hands_live_frame_push",
            "bundle_id": snap.bundleId,
            "window_title": "",
            "content_type": "",
            "frame_b64": "",
            "sha256": "",
            "width": 0,
            "height": 0,
            "seq": 0,
            "stopped": true,
        ]
        if (try? HandsAppDelegate.verifySecureHomeDirectory(snap.homePath)) != nil,
           let token = try? HandsAppDelegate.readSecureToken(at: snap.tokenPath)
        {
            let client = CoreClient(socketPath: snap.socketPath, token: token)
            _ = try? client.send(request: req, timeoutSeconds: 2)
        }
    }

    // MARK: - SCStreamDelegate

    nonisolated func stream(_ stream: SCStream, didStopWithError error: any Error) {
        Task { @MainActor [weak self] in
            guard let self, self.stream === stream else { return }
            self.streamGen &+= 1
            let prevSnap = self.runtimeBox.clear()
            let stoppedBundle = self.activeBundleId ?? prevSnap?.bundleId
            self.stream = nil
            self.activeBundleId = nil
            BotCursorOverlay.shared.hide()
            try? stream.removeStreamOutput(self, type: .screen)
            if let bid = stoppedBundle, !bid.isEmpty {
                WitnessCapture.shared.evictFilters(forBundleId: bid)
            }
            if let prevSnap {
                DispatchQueue.global(qos: .utility).async {
                    Self.notifyCoreStreamStopped(snap: prevSnap)
                }
            }
        }
    }

    // MARK: - SCStreamOutput

    nonisolated func stream(
        _ stream: SCStream,
        didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
        of type: SCStreamOutputType
    ) {
        guard type == .screen,
              CMSampleBufferIsValid(sampleBuffer),
              !AXEngine.shared.isKilled
        else {
            return
        }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
           let statusRaw = attachments.first?[.status] as? Int,
           let status = SCFrameStatus(rawValue: statusRaw),
           status != .complete
        {
            return
        }

        let now = Date().timeIntervalSinceReferenceDate
        guard let snap = runtimeBox.tryBeginPush(now: now, minSpacing: Self.minPushSpacingSeconds) else {
            return
        }
        defer { runtimeBox.endPush() }

        guard let expectedStamp = snap.procStartStamp,
              HandsPolicy.processStartStamp(pid: snap.pid) == expectedStamp
        else {
            runtimeBox.clearIfGen(snap.streamGen)
            Self.notifyCoreStreamStopped(snap: snap)
            Task { @MainActor [weak self] in
                WitnessCapture.shared.evictFilters(forBundleId: snap.bundleId)
                await self?.stop(bundleId: snap.bundleId)
            }
            return
        }

        guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer),
              let cgImage = Self.makeCGImage(from: pixelBuffer),
              let jpegData = Self.encodeBoundedJPEG(cgImage)
        else {
            return
        }

        let sha = SHA256.hash(data: jpegData).map { String(format: "%02x", $0) }.joined()
        let req: [String: Any] = [
            "op": "hands_live_frame_push",
            "bundle_id": snap.bundleId,
            "window_title": AXEngine.cleanAndRedactText(snap.windowTitle, maxLen: 200),
            "content_type": "image/jpeg",
            "frame_b64": jpegData.base64EncodedString(),
            "sha256": sha,
            "width": cgImage.width,
            "height": cgImage.height,
            "seq": snap.seq,
        ]

        do {
            try HandsAppDelegate.verifySecureHomeDirectory(snap.homePath)
            let token = try HandsAppDelegate.readSecureToken(at: snap.tokenPath)
            let client = CoreClient(socketPath: snap.socketPath, token: token)
            _ = try client.send(request: req, timeoutSeconds: 3)
            runtimeBox.recordPushSuccess()
        } catch {
            let errText = error.localizedDescription
            let hardReject = errText.contains("hands_app_denied")
                || errText.contains("hands_handoff")
                || errText.contains("hands_permission_denied")
                || errText.contains("watchdog")
            let shouldStop = runtimeBox.recordPushFailure(
                hardReject: hardReject,
                maxErrors: Self.maxConsecutivePushErrors
            )
            if shouldStop {
                if !hardReject {
                    Self.notifyCoreStreamStopped(snap: snap)
                }
                Task { @MainActor [weak self] in
                    if !hardReject {
                        WitnessCapture.shared.evictFilters(forBundleId: snap.bundleId)
                    }
                    await self?.stop(bundleId: snap.bundleId)
                }
            }
        }
    }

    nonisolated private static func makeCGImage(from pixelBuffer: CVPixelBuffer) -> CGImage? {
        CVPixelBufferLockBaseAddress(pixelBuffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(pixelBuffer) else { return nil }
        let width = CVPixelBufferGetWidth(pixelBuffer)
        let height = CVPixelBufferGetHeight(pixelBuffer)
        let bytesPerRow = CVPixelBufferGetBytesPerRow(pixelBuffer)
        guard width > 0, height > 0, bytesPerRow > 0 else { return nil }
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue
        guard let ctx = CGContext(
            data: base,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: bytesPerRow,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else {
            return nil
        }
        return ctx.makeImage()
    }

    /// Self-test verifying stream config bounds, `showsCursor == false`, `capturesAudio == false`,
    /// frame byte budget, JPEG encoding, and kill-switch teardown.
    static func runSelfTest() throws {
        let (w, h) = computeScaledDimensions(naturalWidth: 2560, naturalHeight: 1600)
        guard w == 960 && h == 600 else {
            throw HelperError.message("LiveStream self-test failed: unexpected scaled dims \(w)x\(h)")
        }
        let cfg = makeStreamConfiguration(width: 4000, height: 3000)
        guard cfg.width == maxDimension && cfg.height == maxDimension else {
            throw HelperError.message("LiveStream self-test failed: config dimensions must clamp to \(maxDimension)")
        }
        guard cfg.showsCursor == false else {
            throw HelperError.message("LiveStream self-test failed: showsCursor must be false")
        }
        guard cfg.capturesAudio == false else {
            throw HelperError.message("LiveStream self-test failed: capturesAudio must be false")
        }
        guard CMTimeCompare(cfg.minimumFrameInterval, CMTime(value: 1, timescale: 3)) == 0 else {
            throw HelperError.message("LiveStream self-test failed: minimumFrameInterval must be 1/3s")
        }
        guard maxFrameRawBytes <= 280 * 1024 else {
            throw HelperError.message("LiveStream self-test failed: maxFrameRawBytes exceeds 280 KiB")
        }
        let base64Worst = ((maxFrameRawBytes + 2) / 3) * 4 + 1024
        guard base64Worst <= CoreClient.maxFrameBytes else {
            throw HelperError.message("LiveStream self-test failed: base64 frame exceeds CoreClient.maxFrameBytes")
        }
        // Create tiny synthetic CGImage and verify bounded JPEG encoding + SOI magic.
        let cs = CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: nil,
            width: 32,
            height: 24,
            bitsPerComponent: 8,
            bytesPerRow: 32 * 4,
            space: cs,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ), let img = ctx.makeImage(), let jpeg = encodeBoundedJPEG(img) else {
            throw HelperError.message("LiveStream self-test failed: synthetic JPEG encode failed")
        }
        guard jpeg.count <= maxFrameRawBytes && jpeg[0] == 0xFF && jpeg[1] == 0xD8 && jpeg[2] == 0xFF else {
            throw HelperError.message("LiveStream self-test failed: invalid JPEG magic or size")
        }
        // Verify StreamRuntimeBox generation guard and processStartStamp capture.
        guard let selfStamp = HandsPolicy.processStartStamp(pid: getpid()) else {
            throw HelperError.message("LiveStream self-test failed: processStartStamp(getpid()) nil")
        }
        let box = StreamRuntimeBox()
        let g1 = box.configure(
            bundleId: "com.apple.TextEdit",
            windowTitle: "Draft",
            pid: getpid(),
            procStartStamp: selfStamp,
            windowID: 42,
            homePath: "",
            socketPath: "",
            tokenPath: ""
        )
        let g2 = box.configure(
            bundleId: "com.apple.TextEdit",
            windowTitle: "Draft2",
            pid: getpid(),
            procStartStamp: selfStamp,
            windowID: 42,
            homePath: "",
            socketPath: "",
            tokenPath: ""
        )
        guard g2 > g1 && !box.isActive(gen: g1) && box.isActive(gen: g2) else {
            throw HelperError.message("LiveStream self-test failed: streamGen monotonicity check failed")
        }
        guard box.clearIfGen(g1) == nil && box.isActive(gen: g2) else {
            throw HelperError.message("LiveStream self-test failed: stale clearIfGen affected newer stream")
        }
        guard box.clearIfGen(g2) != nil && !box.isActive(gen: g2) else {
            throw HelperError.message("LiveStream self-test failed: matching clearIfGen did not clear stream")
        }
        // Kill-switch teardown is safe and idempotent when idle.
        shared.emergencyStopSync()
        guard !shared.isActive else {
            throw HelperError.message("LiveStream self-test failed: stream still active after teardown")
        }
    }
}
