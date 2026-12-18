use super::*;
use crate::hands::HandsDoor;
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
                stopped: false,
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
                stopped: false,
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
                stopped: false,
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
                    stopped: false,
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
                    stopped: false,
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
                    stopped: false,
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
                stopped: false,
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
                stopped: false,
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

fn owner_window_caller() -> crate::hands::HandsCaller {
    crate::hands::HandsCaller {
        owner: true,
        owner_window: true,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    }
}

fn verified_helper_caller() -> crate::hands::HandsCaller {
    crate::hands::HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
        peer_pid: None,
    }
}

struct NoopOutbox;
impl crate::hands::OutboxBridge for NoopOutbox {
    fn with_stage_tx<T>(
        &self,
        _f: impl FnOnce(&mut dyn crate::hands::OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        Err("noop".into())
    }
    fn spend_card(&self, _effect_id: &str, _op: &str, _args_hash: &str) -> Result<String, String> {
        Err("noop".into())
    }
    fn ask_hands_step(
        &self,
        _ask: crate::queue::OwnerAsk,
        _step: crate::hands::step::NewStep,
    ) -> Result<String, String> {
        Err("no steps here".into())
    }
    fn ask_hands_card(&self, _ask: crate::queue::OwnerAsk) -> Result<String, String> {
        Err("noop".into())
    }
}

fn setup_leased_home(tag: &str) -> TempHome {
    let tmp = TempHome::new(tag);
    crate::hands::allowlist::AllowlistStore::with_lock(tmp.path(), |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let leases = crate::hands::lease::for_home(tmp.path());
    leases.set_kill_switch_ready(true);
    leases
        .grant(
            "sess-live",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();
    tmp
}

#[test]
fn live_stream_start_registers_before_helper_done_so_early_frame_one_succeeds() {
    use std::time::Duration;
    let tmp = setup_leased_home("start-toctou");
    let home = tmp.path().to_path_buf();
    let broker = crate::hands::broker::for_home(&home);
    let (jpg_b64, jpg_sha) = sample_jpeg();

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let home_h = home.clone();
    let b_h = broker.clone();
    let jpg_b64_h = jpg_b64.clone();
    let jpg_sha_h = jpg_sha.clone();
    let helper = std::thread::spawn(move || {
        let _ = b_h.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_h
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(5),
            )
            .expect("expected live_stream_start job");
        assert_eq!(job.op, "live_stream_start");

        // Push Frame #1 BEFORE sending hands_done for live_stream_start.
        let ack = handle_live_frame_push(
            &home_h,
            &verified_helper_caller(),
            LiveFramePushInput {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: jpg_b64_h,
                sha256: jpg_sha_h,
                width: 800,
                height: 600,
                seq: 1,
                stopped: false,
            },
        )
        .expect("early Frame #1 before hands_done must be accepted");
        assert_eq!(ack, crate::hands::HandsReply::Ack);

        // No spurious live_stream_stop may be queued by the early frame push.
        assert!(
            b_h.next_with_options(
                None,
                vec![],
                Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                true,
                Duration::from_millis(20),
            )
            .is_none(),
            "early Frame #1 must NOT queue live_stream_stop"
        );

        b_h.done(
            job.id,
            Ok(serde_json::json!({
                "ok": true,
                "active": true,
                "bundle_id": "com.apple.TextEdit",
                "window_title": "Draft.txt",
            })),
        )
        .unwrap();
    });

    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let started = handle_live_stream_start(
        &home,
        &owner_window_caller(),
        "com.apple.TextEdit".into(),
        None,
    )
    .expect("handle_live_stream_start must succeed");
    helper.join().unwrap();

    assert_eq!(
        started,
        crate::hands::HandsReply::LiveStreamStatus {
            active: true,
            bundle_id: Some("com.apple.TextEdit".into()),
            window_title: Some("Draft.txt".into()),
            fps: 0.0,
        }
    );
    let (snap, _) = for_home(&home).read_frame(Some("com.apple.TextEdit"), crate::queue::now_ms());
    assert!(snap.active);
    assert_eq!(snap.seq, 1);
    assert_eq!(snap.frame_b64.as_deref(), Some(jpg_b64.as_str()));

    // Now test handle_live_stream_stop clears stream and immediately wakes control_only poller.
    let stopped = handle_live_stream_stop(
        &home,
        &owner_window_caller(),
        Some("com.apple.TextEdit".into()),
    )
    .expect("handle_live_stream_stop must succeed");
    assert_eq!(
        stopped,
        crate::hands::HandsReply::LiveStreamStatus {
            active: false,
            bundle_id: None,
            window_title: None,
            fps: 0.0,
        }
    );
    let (after, _) = for_home(&home).read_frame(Some("com.apple.TextEdit"), crate::queue::now_ms());
    assert!(!after.active);
    let ctrl = broker
        .next_with_options(
            None,
            vec![],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            true,
            Duration::from_millis(50),
        )
        .expect("control poller must receive live_stream_stop");
    assert_eq!(ctrl.op, "live_stream_stop");
    assert_eq!(ctrl.args["bundle_id"], "com.apple.TextEdit");
}

#[test]
fn stream_generation_guard_prevents_stale_stop_from_killing_newer_stream() {
    let tmp = TempHome::new("gen-guard");
    let store = for_home(tmp.path());
    let g1 = store.start_stream("com.apple.TextEdit", "Old.txt", 1_000);
    let g2 = store.start_stream("com.apple.TextEdit", "New.txt", 2_000);
    assert!(g2 > g1);
    assert!(!store.stop_stream_if_gen("com.apple.TextEdit", g1));
    assert_eq!(store.stream_gen("com.apple.TextEdit"), Some(g2));
    assert_eq!(
        store.update_stream_meta_if_gen("com.apple.TextEdit", g1, "Stale.txt", 2_500),
        StreamMetaUpdate::SupersededSameBundle
    );
    assert!(store.stop_stream_if_gen("com.apple.TextEdit", g2));
    assert_eq!(store.stream_gen("com.apple.TextEdit"), None);
}

#[test]
fn idle_watchdog_reaps_unpolled_stream_on_helper_next_without_frame_pushes() {
    use std::time::Duration;
    let tmp = setup_leased_home("watchdog-reap-next");
    let home = tmp.path();
    let broker = crate::hands::broker::for_home(home);
    // Attach helper so broker accepts live_stream_stop control notifications.
    let _ = broker.next_with_protocol(
        Some("0.2.0".into()),
        vec!["accessibility".into()],
        Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
        Duration::from_millis(1),
    );
    // Start a stream already past LIVE_POLL_WATCHDOG_MS with ZERO frame pushes.
    let stale_ts = crate::queue::now_ms().saturating_sub(LIVE_POLL_WATCHDOG_MS + 1_000);
    for_home(home).start_stream("com.apple.TextEdit", "Static.txt", stale_ts);

    let reply = crate::hands::handle_request(
        home,
        &verified_helper_caller(),
        crate::hands::HandsReq::HelperNext {
            helper_version: Some("0.2.0".into()),
            granted_apps: vec!["accessibility".into()],
            protocol_version: Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
            kill_switch_ready: Some(true),
            control_only: true,
        },
        &NoopOutbox,
    )
    .expect("HelperNext must succeed");
    let job = match reply {
        crate::hands::HandsReply::HelperJob { job } => job.expect("expected live_stream_stop job"),
        other => panic!("unexpected reply: {other:?}"),
    };
    assert_eq!(job["op"], "live_stream_stop");
    assert_eq!(job["args"]["bundle_id"], "com.apple.TextEdit");
    assert_eq!(for_home(home).stream_gen("com.apple.TextEdit"), None);

    // Also verify refresh_kill_switch_from_broker_at reaps expired streams and queues stop.
    for_home(home).start_stream("com.apple.TextEdit", "Static2.txt", stale_ts);
    crate::hands::lease::refresh_kill_switch_from_broker_at(home, crate::queue::now_ms());
    assert_eq!(for_home(home).stream_gen("com.apple.TextEdit"), None);
    let ctrl = broker
        .next_with_options(
            None,
            vec![],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            true,
            Duration::from_millis(50),
        )
        .expect("refresh_kill_switch_from_broker_at must queue live_stream_stop");
    assert_eq!(ctrl.op, "live_stream_stop");
    assert_eq!(ctrl.args["bundle_id"], "com.apple.TextEdit");
}

#[test]
fn push_frame_error_and_stopped_signal_flip_stream_inactive_immediately() {
    use std::time::Duration;
    let tmp = setup_leased_home("zombie-stop");
    let home = tmp.path();
    let broker = crate::hands::broker::for_home(home);
    let _ = broker.next_with_protocol(
        Some("0.2.0".into()),
        vec!["accessibility".into()],
        Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
        Duration::from_millis(1),
    );
    let store = for_home(home);
    let now_ms = crate::queue::now_ms();

    // 1. Validation error on push flips active: false immediately and queues live_stream_stop.
    store.start_stream("com.apple.TextEdit", "Draft.txt", now_ms);
    let (jpg_b64, _) = sample_jpeg();
    let err = handle_live_frame_push(
        home,
        &verified_helper_caller(),
        LiveFramePushInput {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "Draft.txt".into(),
            content_type: "image/jpeg".into(),
            frame_b64: jpg_b64,
            sha256: "0".repeat(64),
            width: 800,
            height: 600,
            seq: 1,
            stopped: false,
        },
    )
    .unwrap_err();
    assert_eq!(
        crate::hands::HandsRefusalCode::parse(&err),
        Some(crate::hands::HandsRefusalCode::Handoff)
    );
    assert!(
        !store
            .read_frame(Some("com.apple.TextEdit"), now_ms)
            .0
            .active
    );
    let ctrl = broker
        .next_with_options(
            None,
            vec![],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            true,
            Duration::from_millis(50),
        )
        .expect("expected live_stream_stop after validation error");
    assert_eq!(ctrl.op, "live_stream_stop");

    // 2. Helper stopped: true push flips active: false cleanly and returns Ack.
    store.start_stream("com.apple.TextEdit", "Draft.txt", now_ms);
    let ack = handle_live_frame_push(
        home,
        &verified_helper_caller(),
        LiveFramePushInput {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: String::new(),
            content_type: String::new(),
            frame_b64: String::new(),
            sha256: String::new(),
            width: 0,
            height: 0,
            seq: 0,
            stopped: true,
        },
    )
    .expect("stopped: true push must succeed");
    assert_eq!(ack, crate::hands::HandsReply::Ack);
    assert!(
        !store
            .read_frame(Some("com.apple.TextEdit"), now_ms)
            .0
            .active
    );
}

#[test]
fn live_frame_push_post_store_guard_evicts_frame_if_lease_ends_during_store() {
    use std::time::Duration;
    let tmp = setup_leased_home("post-store-live");
    let home = tmp.path().to_path_buf();
    let broker = crate::hands::broker::for_home(&home);
    let _ = broker.next_with_protocol(
        Some("0.2.0".into()),
        vec!["accessibility".into()],
        Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
        Duration::from_millis(1),
    );
    let store = for_home(&home);
    let leases = crate::hands::lease::for_home(&home);
    let now_ms = crate::queue::now_ms();
    store.start_stream("com.apple.TextEdit", "Draft.txt", now_ms);

    let (jpg_b64, jpg_sha) = sample_jpeg();
    let store_h = store.clone();
    let leases_h = leases.clone();
    set_after_live_frame_store_hook(Box::new(move || {
        // Prove the frame WAS stored before the post-store guard executes, then revoke lease.
        let (mid, _) = store_h.read_frame(Some("com.apple.TextEdit"), crate::queue::now_ms());
        assert!(mid.active && mid.frame_b64.is_some());
        leases_h.revoke(None);
    }));

    let err = handle_live_frame_push(
        &home,
        &verified_helper_caller(),
        LiveFramePushInput {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "Draft.txt".into(),
            content_type: "image/jpeg".into(),
            frame_b64: jpg_b64,
            sha256: jpg_sha,
            width: 800,
            height: 600,
            seq: 1,
            stopped: false,
        },
    )
    .expect_err("post-store guard must reject and evict frame when lease ended after store");
    assert!(err.contains("evicted"), "unexpected error: {err}");
    let (after, _) = store.read_frame(Some("com.apple.TextEdit"), crate::queue::now_ms());
    assert!(!after.active);
    assert!(after.frame_b64.is_none());
    let ctrl = broker
        .next_with_options(
            None,
            vec![],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            true,
            Duration::from_millis(50),
        )
        .expect("post-store guard must queue live_stream_stop");
    assert_eq!(ctrl.op, "live_stream_stop");
}

#[test]
fn live_frame_dimensions_sanitization_and_inactive_cursor_nits() {
    let tmp = TempHome::new("nits");
    let store = for_home(tmp.path());
    store.start_stream("com.apple.TextEdit", "Draft.txt", 1_000);
    let (jpg_b64, jpg_sha) = sample_jpeg();

    // Reject width == 0, height == 0, width > 4096, height > 4096.
    for (w, h) in [(0, 600), (800, 0), (4097, 600), (800, 4097)] {
        let err = store
            .push_frame(
                LiveFramePushInput {
                    bundle_id: "com.apple.TextEdit".into(),
                    window_title: "Draft.txt".into(),
                    content_type: "image/jpeg".into(),
                    frame_b64: jpg_b64.clone(),
                    sha256: jpg_sha.clone(),
                    width: w,
                    height: h,
                    seq: 1,
                    stopped: false,
                },
                1_100,
            )
            .unwrap_err();
        assert!(
            err.contains("dimensions"),
            "expected dim error for {w}x{h}: {err}"
        );
    }

    // Window title is sanitized (strips bidi/control) and bounded to <= 256 chars.
    let dirty_title = format!("\u{202e}Secret\u{200b}\n{}", "a".repeat(300));
    store
        .push_frame(
            LiveFramePushInput {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: dirty_title,
                content_type: "image/jpeg".into(),
                frame_b64: jpg_b64,
                sha256: jpg_sha,
                width: 800,
                height: 600,
                seq: 2,
                stopped: false,
            },
            1_200,
        )
        .unwrap();
    let (snap, _) = store.read_frame(Some("com.apple.TextEdit"), 1_300);
    let title = snap.window_title.unwrap();
    assert_eq!(title.chars().count(), MAX_WINDOW_TITLE_CHARS);
    assert!(!title.contains('\u{202e}') && !title.contains('\u{200b}'));

    // sanitize_label strips bidi/hidden format characters.
    let c = store
        .update_cursor_point(
            "com.apple.TextEdit",
            10.0,
            20.0,
            800.0,
            600.0,
            "Pay\u{202e}\u{200b}Now",
            "press",
            "sess-1",
            1_300,
        )
        .unwrap();
    assert_eq!(c.label, "PayNow");

    // When stream is stopped/inactive, read_frame returns cursor: None even if cursor is fresh.
    store.stop_stream(Some("com.apple.TextEdit"));
    let (inactive_snap, _) = store.read_frame(Some("com.apple.TextEdit"), 1_400);
    assert!(!inactive_snap.active);
    assert!(inactive_snap.cursor.is_none());
}
