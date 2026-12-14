use super::*;
use crate::hands::witness::ElementRing;
use sha2::{Digest, Sha256};

struct TempHome(PathBuf);

impl TempHome {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-live-test-{tag}-{}-{}",
            std::process::id(),
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn sample_jpeg() -> (String, String) {
    // Minimal valid JPEG SOI + APP0 header + EOI magic bytes.
    let bytes = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0xFF, 0xD9,
    ];
    (crate::images::encode(&bytes), sha256_hex(&bytes))
}

fn sample_png() -> (String, String) {
    let bytes = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x00,
    ];
    (crate::images::encode(&bytes), sha256_hex(&bytes))
}

#[test]
fn live_frame_memory_only_validation_and_single_slot_replacement() {
    let tmp = TempHome::new("mem");
    let store = for_home(tmp.path());
    store.start_stream("com.apple.TextEdit", "Draft.txt", 1_000);

    let (jpg_b64, jpg_sha) = sample_jpeg();
    store
        .push_frame(
            LiveFramePushInput {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: jpg_b64,
                sha256: jpg_sha.clone(),
                width: 800,
                height: 600,
                seq: 1,
            },
            1_200,
        )
        .expect("valid jpeg accepted");

    // Zero disk persistence: temp home must remain completely empty.
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);

    let (snap, expired) = store.read_frame(Some("com.apple.TextEdit"), 1_300);
    assert!(expired.is_empty());
    assert!(snap.active);
    assert_eq!(snap.sha256.as_deref(), Some(jpg_sha.as_str()));
    assert_eq!(snap.content_type.as_deref(), Some("image/jpeg"));
    assert_eq!(snap.seq, 1);
    assert!(snap.fps > 0.0);

    // Pushing a newer PNG replaces the previous slot (at most 1 latest frame).
    let (png_b64, png_sha) = sample_png();
    store
        .push_frame(
            LiveFramePushInput {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/png".into(),
                frame_b64: png_b64,
                sha256: png_sha.clone(),
                width: 800,
                height: 600,
                seq: 2,
            },
            1_500,
        )
        .expect("valid png accepted");
    let (snap2, _) = store.read_frame(Some("com.apple.TextEdit"), 1_600);
    assert_eq!(snap2.sha256.as_deref(), Some(png_sha.as_str()));
    assert_eq!(snap2.seq, 2);
}

#[test]
fn live_frame_rejects_oversize_spoofed_magic_and_bad_sha() {
    let tmp = TempHome::new("mem");
    let store = for_home(tmp.path());
    store.start_stream("com.apple.TextEdit", "Draft.txt", 1_000);

    // Oversized > 320 KiB JPEG.
    let mut big = vec![0xFF, 0xD8, 0xFF];
    big.resize(LIVE_FRAME_MAX_BYTES + 1, 0x42);
    let err = store
        .push_frame(
            LiveFramePushInput {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: crate::images::encode(&big),
                sha256: sha256_hex(&big),
                width: 800,
                height: 600,
                seq: 1,
            },
            1_100,
        )
        .unwrap_err();
    assert!(err.contains("320 KiB"), "unexpected error: {err}");

    // Spoofed magic: PNG bytes claiming image/jpeg.
    let (png_b64, png_sha) = sample_png();
    assert!(
        store
            .push_frame(
                LiveFramePushInput {
                    bundle_id: "com.apple.TextEdit".into(),
                    window_title: "Draft.txt".into(),
                    content_type: "image/jpeg".into(),
                    frame_b64: png_b64.clone(),
                    sha256: png_sha,
                    width: 800,
                    height: 600,
                    seq: 2,
                },
                1_200,
            )
            .is_err()
    );

    // Plain text claiming image/png.
    let fake = b"not an image at all";
    assert!(
        store
            .push_frame(
                LiveFramePushInput {
                    bundle_id: "com.apple.TextEdit".into(),
                    window_title: "Draft.txt".into(),
                    content_type: "image/png".into(),
                    frame_b64: crate::images::encode(fake),
                    sha256: sha256_hex(fake),
                    width: 100,
                    height: 100,
                    seq: 3,
                },
                1_300,
            )
            .is_err()
    );

    // Mismatched SHA-256.
    assert!(
        store
            .push_frame(
                LiveFramePushInput {
                    bundle_id: "com.apple.TextEdit".into(),
                    window_title: "Draft.txt".into(),
                    content_type: "image/png".into(),
                    frame_b64: png_b64,
                    sha256: "f".repeat(64),
                    width: 800,
                    height: 600,
                    seq: 4,
                },
                1_400,
            )
            .is_err()
    );
}

#[test]
fn live_frame_staleness_and_idle_poll_watchdog_eviction() {
    let tmp = TempHome::new("mem");
    let store = for_home(tmp.path());
    store.start_stream("com.apple.TextEdit", "Draft.txt", 1_000);
    let (jpg_b64, jpg_sha) = sample_jpeg();
    store
        .push_frame(
            LiveFramePushInput {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: jpg_b64.clone(),
                sha256: jpg_sha.clone(),
                width: 800,
                height: 600,
                seq: 1,
            },
            1_500,
        )
        .unwrap();

    // After 11s (> 10s staleness TTL) but within 15s watchdog, stream stays active yet stale frame is omitted.
    let (snap, expired) = store.read_frame(Some("com.apple.TextEdit"), 12_600);
    assert!(expired.is_empty());
    assert!(snap.active);
    assert!(snap.frame_b64.is_none());

    // After > 15s without owner poll (12_600 + 16_000 = 28_600), watchdog expires and rejects push.
    let err = store
        .push_frame(
            LiveFramePushInput {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: jpg_b64,
                sha256: jpg_sha,
                width: 800,
                height: 600,
                seq: 2,
            },
            28_700,
        )
        .unwrap_err();
    assert!(err.contains("watchdog"), "unexpected error: {err}");
    let (after, _) = store.read_frame(Some("com.apple.TextEdit"), 28_800);
    assert!(!after.active);
}

#[test]
fn bot_cursor_clamps_coordinates_and_clears_on_eviction() {
    let tmp = TempHome::new("mem");
    let store = for_home(tmp.path());

    // NaN / Inf / non-positive window rejected fail-closed.
    assert!(
        store
            .update_cursor_point(
                "com.apple.TextEdit",
                f64::NAN,
                10.0,
                800.0,
                600.0,
                "bot",
                "press",
                "sess-1",
                1_000,
            )
            .is_none()
    );
    assert!(
        store
            .update_cursor_point(
                "com.apple.TextEdit",
                10.0,
                10.0,
                0.0,
                600.0,
                "bot",
                "press",
                "sess-1",
                1_000,
            )
            .is_none()
    );

    // Out-of-bounds finite coordinates clamped strictly to [0, window_w] x [0, window_h].
    let c1 = store
        .update_cursor_point(
            "com.apple.TextEdit",
            -50.0,
            9999.0,
            800.0,
            600.0,
            "bot",
            "press",
            "sess-1",
            1_000,
        )
        .expect("clamped cursor");
    assert_eq!(c1.x, 0.0);
    assert_eq!(c1.y, 600.0);
    assert_eq!(c1.seq, 1);
    assert!(ACCENT_TOKENS.contains(&c1.accent_token.as_str()));
    assert!(!c1.accent_token.contains('#'));

    // Ring center calculation + monotonic seq.
    let ring = ElementRing {
        x: 100.0,
        y: 200.0,
        w: 80.0,
        h: 40.0,
        window_w: 800.0,
        window_h: 600.0,
    };
    let c2 = store
        .update_cursor_from_ring(
            "com.apple.TextEdit",
            &ring,
            "Send",
            "press",
            "sess-1",
            2_000,
        )
        .expect("ring cursor");
    assert_eq!(c2.x, 140.0);
    assert_eq!(c2.y, 220.0);
    assert_eq!(c2.seq, 2);

    store.clear_bundle("com.apple.TextEdit");
    assert!(store.cursor("com.apple.TextEdit", 2_100).is_none());
}
