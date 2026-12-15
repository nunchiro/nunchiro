//! Idle CPU: work the core skips while nothing moves, and what still runs.
use super::*;
use std::sync::{Arc, atomic::Ordering::SeqCst};

/// The window's once-a-second `QueueConnect` neither reads new output nor saves; the next tick does both.
#[test]
fn queue_connect_skips_the_pass_the_tick_runs() {
    let mut f = flood("idle-queue-connect", b"new output");
    let end = f.core.entries[&f.id].pty.as_ref().unwrap().end();
    let offset = f.core.entries[&f.id].observer.output_offset;
    assert!(offset < end, "the output is not read yet");
    f.core.unsaved.store(true, SeqCst);
    let saves = f.core.saves.load(SeqCst);
    f.core
        .handle(Request::Approval(crate::api::ApprovalReq::QueueConnect))
        .unwrap();
    assert_eq!(
        f.core.entries[&f.id].observer.output_offset, offset,
        "observed"
    );
    assert_eq!(f.core.saves.load(SeqCst), saves, "saved");
    f.core.tick().unwrap();
    assert_eq!(f.core.entries[&f.id].observer.output_offset, end);
    assert_eq!(f.core.saves.load(SeqCst), saves + 1);
}

/// A SessionStart hook that names the session id marks the observer identified, which ends the Codex identity watch
/// (each of its looks runs `ps -A` and `lsof`).
#[test]
fn a_session_start_hook_ends_the_codex_identity_watch() {
    let mut f = unobserved("idle-identity", b"$ ");
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.meta.kind = AgentKind::Codex;
    let identified = entry.observer.identified.clone();
    let held = Arc::strong_count(&identified); // the observer's and this test's
    // A pid no process has: the watch finds nothing and keeps looking until told to stop.
    let lifetime = entry.pty.as_ref().unwrap().lifetime();
    crate::identity::watch(
        f.home.to_path_buf(),
        f.id.clone(),
        String::new(),
        u32::MAX,
        f.home.to_path_buf(),
        lifetime,
        identified.clone(),
    );
    assert_eq!(
        Arc::strong_count(&identified),
        held + 1,
        "the watch holds the flag"
    );
    f.core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: f.id.clone(),
            event: "SessionStart".into(),
            payload: serde_json::json!({"session_id": "codex-thread-1"}),
        }))
        .unwrap();
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some("codex-thread-1")
    );
    assert!(identified.load(SeqCst));
    // The watch's thread drops its handle on the flag when it returns.
    wait_for("the identity watch ended", &mut || {
        Arc::strong_count(&identified) == held
    });
}
