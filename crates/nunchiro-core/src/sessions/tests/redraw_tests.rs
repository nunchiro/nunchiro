//! The full redraw a new core asks of a session it took over: what ends it, and what does not wait for it.
use super::*;
use std::time::Instant;

fn redraw() -> waiting::Redraw {
    waiting::Redraw::of(AgentKind::Claude, Some((120, 40))).unwrap()
}
/// An idle Claude whose redraw has made `asked` and nothing more.
fn taken_over(name: &str, asked: Option<Instant>) -> Flood {
    let mut f = footer_session(name, "\u{23f5}\u{23f5} auto mode on");
    f.core.entries.get_mut(&f.id).unwrap().observer.redraw =
        Some(waiting::Redraw { asked, ..redraw() });
    f.core.observe().unwrap();
    assert!(f.core.entries[&f.id].observer.behind);
    f
}

/// Nothing presses the user's Stop again, so it does not wait; a prompt does, and so does a Stop on unread output.
#[test]
fn a_stop_does_not_wait_for_the_redraw_after_a_takeover() {
    let mut f = taken_over("redraw-stop", Some(Instant::now()));
    let id = f.id.clone();
    let refused = f
        .core
        .send("user", &id, "go on".into(), vec![], true)
        .unwrap_err();
    assert!(refused.contains("screen not current"), "{refused}");
    let refused = composer_keys(&mut f, &["enter"], &[]).unwrap_err();
    assert!(refused.contains("screen not current"), "{refused}");
    stop_key(&mut f, &[]).unwrap();
    assert_eq!(got(&f), b"\x1b");
    f.core.entries.get_mut(&id).unwrap().observer.read_to(true);
    let refused = f.core.key_gate(&id, &[], true).unwrap_err();
    assert!(refused.contains("screen not current"), "{refused}");
}

/// A background task's note blocks no delivery, so the redraw does not wait for it as it does for a question.
#[test]
fn a_background_note_does_not_hold_the_redraw_back() {
    let mut f = taken_over("redraw-note", None);
    let payload = serde_json::json!({"background_tasks": [{"id": "t", "status": "running"}]});
    f.core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: f.id.clone(),
            event: "Stop".into(),
            payload,
        }))
        .unwrap();
    let kinds: Vec<_> = (f.core.queue.items_of(&f.id).into_iter())
        .map(|i| i.kind)
        .collect();
    assert_eq!(kinds, [queue::Kind::Background]);
    send::redraw_taken_over(&mut f.core);
    let entry = &f.core.entries[&f.id];
    assert_eq!(entry.pty_size, Some((120, 39)));
}

/// The window's size stays, also when it is the very size the redraw has just set for a moment.
#[test]
fn a_size_the_window_sets_ends_the_redraw() {
    for (n, size) in [(100, 30), (120, 39), (120, 40)].into_iter().enumerate() {
        let mut f = taken_over(&format!("redraw-size-{n}"), None);
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&f.id].pty_size, Some((120, 39)));
        let id = f.id.clone();
        f.core.resize_pty(&id, size.0, size.1).unwrap();
        assert!(f.core.entries[&id].observer.redraw.is_none(), "{size:?}");
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&id].pty_size, Some(size));
    }
}

/// A holder that does not answer the window's resize may have made it, so the redraw never sets the old size after it.
#[test]
fn a_window_size_the_holder_left_unanswered_is_not_undone() {
    use crate::sessions::reattach_tests::{recorded, silent_holder};
    let (home, mut agent, _unused, old) = recorded("redraw-silent", crate::holder::frame::PROTOCOL);
    let _asked = silent_holder(&home.join("holders/old.sock"), agent.id());
    let mut other = Sessions::open(&home).unwrap();
    let mut silent = other.entry(&old).unwrap().pty.take();
    assert!(silent.is_some(), "attached");
    for (n, (stepped, size, next)) in [
        (false, (100, 30), None),
        (true, (100, 30), Some((100, 30))),
        (true, (100, 1), Some((120, 40))), // no size for a redraw: the old one stays
    ]
    .into_iter()
    .enumerate()
    {
        let mut f = taken_over(&format!("redraw-late-{n}"), None);
        let id = f.id.clone();
        if stepped {
            send::redraw_taken_over(&mut f.core);
            assert_eq!(f.core.entries[&id].pty_size, Some((120, 39)));
        }
        std::mem::swap(&mut f.core.entry(&id).unwrap().pty, &mut silent);
        let late = f.core.resize_pty(&id, size.0, size.1).unwrap_err();
        assert!(late.contains("did not answer"), "{late}");
        let entry = f.core.entry(&id).unwrap();
        std::mem::swap(&mut entry.pty, &mut silent);
        if let Some(redraw) = &mut entry.observer.redraw {
            redraw.asked = (redraw.asked).and_then(|at| at.checked_sub(waiting::REDRAW_WAIT));
        }
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&id].pty_size, next, "case {n}");
    }
    drop(silent);
    drop(other);
    let _ = agent.kill();
    let _ = agent.wait();
    let _ = fs::remove_dir_all(home);
}

/// A holder that refuses every resize: the redraw ends, and the session takes messages as before it.
#[test]
fn a_redraw_that_never_works_is_given_up() {
    let mut f = taken_over("redraw-refused", None);
    let id = f.id.clone();
    let pty = f.core.entries.get_mut(&id).unwrap().pty.take();
    for _ in 0..=waiting::REDRAW_TRIES {
        assert!(f.core.entries[&id].observer.redraw.is_some(), "too early");
        send::redraw_taken_over(&mut f.core);
        let entry = f.core.entries.get_mut(&id).unwrap();
        entry.pty_size = None;
        if let Some(redraw) = &mut entry.observer.redraw {
            redraw.asked = redraw.asked.unwrap().checked_sub(waiting::REDRAW_WAIT);
        }
    }
    let entry = f.core.entries.get_mut(&id).unwrap();
    assert!(entry.observer.redraw.is_none());
    entry.pty = pty;
    f.core.observe().unwrap();
    assert!(!f.core.entries[&id].observer.behind);
}

/// `Pty::resize` refuses these, so no redraw starts for them.
#[test]
fn no_redraw_starts_for_a_size_that_cannot_be_set() {
    for size in [(501, 40), (120, 301), (0, 40), (120, 1)] {
        assert!(waiting::Redraw::of(AgentKind::Claude, Some(size)).is_none());
    }
    assert!(waiting::Redraw::of(AgentKind::Shell, Some((120, 40))).is_none());
}
