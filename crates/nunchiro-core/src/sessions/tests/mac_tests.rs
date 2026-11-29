//! The Mac's line for heavy work as the registry serves it (`sessions/mac.rs`, `crate::governor`).
use super::*;

/// Each call from its own subagent, so they run side by side (one agent's next call ends its last one).
fn mac(f: &mut Flood, event: &str, call: &str, command: &str) -> Response {
    f.core.handle(Request::Hook {
        id: f.id.clone(),
        event: event.into(),
        payload: serde_json::json!({"tool_use_id": call, "agent_id": call, "tool_input": {"command": command}}),
    })
}
fn decision(reply: Response) -> serde_json::Value {
    match reply {
        Ok(Reply::HookDecision { decision: Some(d) }) => d,
        other => panic!("{other:?}"),
    }
}

/// Every slot taken, the next heavy call waits; the seat then waits for the Mac and is not stalled, and the window
/// shows its place in line. A light call never waits; a freed slot lets the waiter go.
#[test]
fn a_heavy_call_waits_for_the_mac_and_the_seat_is_not_stalled() {
    let mut f = unobserved("mac-wait", b"ready\r\n");
    hook(&mut f, "UserPromptSubmit");
    let slots = crate::governor::slots();
    for n in 0..slots {
        let d = decision(mac(&mut f, "MacWait", &format!("c{n}"), "cargo test"));
        assert_eq!(d["mac"], "go", "slot {n}");
    }
    assert_eq!(
        decision(mac(&mut f, "MacWait", "light", "git status"))["mac"],
        "go"
    );
    let waits = decision(mac(&mut f, "MacWait", "next", "pnpm build"));
    assert_eq!(waits, serde_json::json!({"mac": "wait", "place": 1}));
    assert!(
        f.core.seat_facts(&f.id).waits,
        "waiting for the Mac is no stall"
    );
    let shown = f.core.snapshot_session(&f.core.entries[&f.id].meta);
    assert_eq!(shown.attention.mac_wait, Some(1));
    mac(&mut f, "MacDone", "c0", "cargo test").unwrap();
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "pnpm build"))["mac"],
        "go"
    );
    assert!(!f.core.seat_facts(&f.id).waits);
}

/// Run now is the user's: a session is refused it, as a request and as its own hook event; the owner's lets the
/// waiting call go at once, whatever the slots.
#[test]
fn an_agent_cannot_run_now() {
    let mut f = unobserved("mac-now", b"ready\r\n");
    hook(&mut f, "UserPromptSubmit");
    for n in 0..crate::governor::slots() {
        mac(&mut f, "MacWait", &format!("c{n}"), "cargo build").unwrap();
    }
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "cargo build"))["mac"],
        "wait"
    );
    let caller = crate::grants::Caller {
        id: f.id.clone(),
        project: f.core.entries[&f.id].meta.project.clone(),
    };
    let now = Request::MacRunNow { id: f.id.clone() };
    assert_eq!(
        f.core.check_agent(&caller, &now).unwrap_err(),
        "operation not granted"
    );
    assert_eq!(
        mac(&mut f, "MacRunNow", "next", "").unwrap_err(),
        "unknown Mac event"
    );
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "cargo build"))["mac"],
        "wait"
    );
    assert!(matches!(f.core.handle(now), Ok(Reply::Ack)));
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "cargo build"))["mac"],
        "go"
    );
}
