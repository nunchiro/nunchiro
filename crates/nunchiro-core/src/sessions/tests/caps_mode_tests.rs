//! ORCH-2 O2-03 audit MEDIUM-7: inside a session Claude's mode stays under its ceiling. `set_mode` holds a read-only
//! session to `Ask` and a child to its parent's mode; a child's raw Shift+Tab is refused, so its mode goes through
//! `set_mode`.
use super::*;

fn by_caps(r: Response) -> bool {
    matches!(r, Err(e) if e.starts_with("caps_escalation_denied"))
}

#[test]
fn a_read_only_session_changes_its_mode_only_to_ask() {
    let mut f = footer_session("caps-mode-ro", "\u{23f8} manual mode");
    let project = f.core.entries[&f.id].meta.project.clone();
    crate::ledger::Ledger::open(&f.core.home)
        .set_place(&project, None, Some("auto"), None)
        .unwrap();
    // The owner's own session, writing: no ceiling of the core's.
    assert!(!by_caps(f.core.set_mode("user", &f.id, "auto")));
    f.core.entries.get_mut(&f.id).unwrap().walk = None;
    // Launched read-only: `Ask`, even in an `auto` place with no parent.
    f.core.entries.get_mut(&f.id).unwrap().args =
        Some(crate::caps::read_only_args(AgentKind::Claude));
    for mode in ["accept edits", "auto", "bypass permissions"] {
        assert!(by_caps(f.core.set_mode("user", &f.id, mode)), "{mode}");
    }
    assert!(!by_caps(f.core.set_mode("user", &f.id, "plan")));
}

#[test]
fn a_child_stays_under_its_parents_mode() {
    let mut f = footer_session("caps-mode-child", "\u{23f8} manual mode");
    let project = f.core.entries[&f.id].meta.project.clone();
    crate::ledger::Ledger::open(&f.core.home)
        .set_place(&project, None, Some("auto"), None)
        .unwrap();
    // A parent the core no longer knows counts as `Ask` (fail closed).
    f.core.entries.get_mut(&f.id).unwrap().meta.parent = Some("gone".into());
    assert!(by_caps(f.core.set_mode("user", &f.id, "accept edits")));
    // A parent that ran in accept edits (here the session is its own parent, the simplest fixture): accept edits
    // passes the ceiling, auto does not, though the place allows it.
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.meta.parent = Some(f.id.clone());
    entry.meta.ran_mode = Some("accept edits".into());
    assert!(by_caps(f.core.set_mode("user", &f.id, "auto")));
    assert!(!by_caps(f.core.set_mode("user", &f.id, "accept edits")));
}

#[test]
fn a_childs_raw_shift_tab_is_refused() {
    let mut f = footer_session("caps-shift-tab", "\u{23f8} manual mode");
    let shift_tab = || vec!["shift+tab".to_string()];
    for (parent, no_mcp) in [(Some("lead".to_string()), false), (None, true)] {
        let meta = &mut f.core.entries.get_mut(&f.id).unwrap().meta;
        (meta.parent, meta.no_mcp) = (parent, no_mcp);
        let e = f.core.agent_keys("user", &f.id, shift_tab(), true);
        assert!(by_caps(e), "parent or core-started");
    }
    // The owner's own session keeps the owner's raw key.
    let meta = &mut f.core.entries.get_mut(&f.id).unwrap().meta;
    (meta.parent, meta.no_mcp) = (None, false);
    assert!(!by_caps(f.core.agent_keys(
        "user",
        &f.id,
        shift_tab(),
        true
    )));
}

/// Carbon re-audit HIGH-1: raw Shift+Tab escapes via `SendText` and `agent_keys` on read-only sessions are refused.
#[test]
fn shift_tab_escape_via_send_text_and_read_only_agent_keys_are_refused() {
    let mut f = footer_session("caps-send-text-st", "\u{23f8} manual mode");
    let send = |core: &mut Sessions, id: &str, text: &str| {
        core.handle(Request::SendText {
            id: id.into(),
            text: text.into(),
            seen: vec![],
            composer: false,
            unheard: false,
        })
    };
    let seqs = [
        "\x1b[Z",
        "\x1b[1;2Z",
        "\x1b[9;2u",
        "\x1b[27;2;9~",
        "\u{9b}Z",
        "hi\x1b[Z",
    ];
    // Read-only Claude session with parent=None and no_mcp=false: both agent_keys and SendText Shift+Tab refused.
    f.core.entries.get_mut(&f.id).unwrap().args =
        Some(crate::caps::read_only_args(AgentKind::Claude));
    assert!(by_caps(f.core.agent_keys(
        "user",
        &f.id,
        vec!["shift+tab".into()],
        true
    )));
    for seq in seqs {
        assert!(by_caps(send(&mut f.core, &f.id, seq)), "ro {seq:?}");
    }
    // Non-Shift+Tab control sequences (lone Esc, arrow key, bracketed paste) stay allowed.
    for ok in ["\x1b", "\x1b[A", "\x1b[200~hello\x1b[201~"] {
        assert!(!by_caps(send(&mut f.core, &f.id, ok)), "allowed {ok:?}");
    }
    // Read-only launch whose `args` were cleared (e.g., `--env` start) still keeps `read_only = true`.
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.args = None;
    entry.read_only = true;
    assert!(by_caps(send(&mut f.core, &f.id, "\x1b[Z")));
    assert!(by_caps(f.core.agent_keys(
        "user",
        &f.id,
        vec!["shift+tab".into()],
        true
    )));
    // Child session: SendText Shift+Tab is also refused.
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.read_only = false;
    entry.meta.parent = Some("lead".into());
    assert!(by_caps(send(&mut f.core, &f.id, "\x1b[Z")));
    // Owner's writable session: not blocked by caps.
    f.core.entries.get_mut(&f.id).unwrap().meta.parent = None;
    f.core.entries.get_mut(&f.id).unwrap().meta.no_mcp = false;
    assert!(!by_caps(send(&mut f.core, &f.id, "\x1b[Z")));
}
