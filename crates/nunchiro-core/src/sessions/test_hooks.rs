//! Test-only hooks the sessions code calls under `cfg(test)`.
use super::Sessions;

/// A clean ACP seat posts a question, then its row disappears as on resume.
pub(crate) fn ask_then_depart(s: &mut Sessions, task: &crate::ledger::Task) -> String {
    let ask = task.ask.as_ref().unwrap();
    let by = &ask.by;
    let meta = super::tests_seed_meta(
        by,
        crate::api::AgentKind::Acp,
        &task.place,
        false,
        false,
        None,
    );
    s.insert_test_entry(meta);
    assert_eq!(super::memory::passes_on(s, by), None);
    let card = s.ask_item(by, task, ask).unwrap();
    assert!(s.entries.remove(by).is_some());
    card
}

pub(super) type BeforeDecide = Box<dyn FnOnce(&std::sync::Mutex<Sessions>)>;
pub(super) type OnWorktreeAdd =
    Box<dyn FnOnce(&std::path::Path, &[&str], std::time::Duration) -> Option<Result<(), String>>>;
/// Ticket 32: the fake `claude` and `codex` unit tests run, set once (`agent_program`).
pub(super) static FAKE_AGENTS: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
type BeforeStaffedStart = Box<dyn FnOnce(&mut super::Sessions)>;
thread_local! {
    // Ticket 32: runs at the start of `Launch::prepare` on the thread that prepares.
    pub(super) static IN_PREPARE: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
    // The next `Launch::prepare` on this thread finds no Claude or Codex.
    pub(super) static NO_AGENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Runs under the lock that makes a staffed start a launch, after its mode words were written.
    pub(super) static BEFORE_STAFFED_START: std::cell::Cell<Option<BeforeStaffedStart>> = const { std::cell::Cell::new(None) };
    pub(super) static IN_HOOKS_CHECK: std::cell::Cell<Option<Box<dyn FnOnce() -> bool>>> = const { std::cell::Cell::new(None) };
    pub(super) static ON_WORKTREE_ADD: std::cell::Cell<Option<OnWorktreeAdd>> = const { std::cell::Cell::new(None) };
}
thread_local! {
    // Ticket 39: runs in `handoff_send` between the first decision (and prepare) and the lock that decides again.
    pub(super) static BEFORE_DECIDE: std::cell::Cell<Option<BeforeDecide>> = const { std::cell::Cell::new(None) };
    // Runs off-lock in stop-first item hand-off while the source is stopping (before source exit proof).
    pub(super) static DURING_HANDOFF_STOP: std::cell::Cell<Option<BeforeDecide>> = const { std::cell::Cell::new(None) };
    // Runs off-lock in stop-first item hand-off after the source process is proved exited, before re-locking.
    pub(super) static AFTER_HANDOFF_STOP: std::cell::Cell<Option<BeforeDecide>> = const { std::cell::Cell::new(None) };
    // Forces `stop_taken_source` to fail in stop-first item hand-off tests to prove source restoration.
    pub(super) static FORCE_HANDOFF_STOP_ERR: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
    // Forces `reseat_failover` to fail in stop-first item hand-off tests to prove fail-closed rollback.
    pub(super) static FORCE_HANDOFF_RESEAT_ERR: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
    // Runs before a `Sessions::refresh`, after so many others.
    pub(super) static IN_REFRESH: std::cell::Cell<Option<(usize, BeforeStaffedStart)>> = const { std::cell::Cell::new(None) };
    // Runs when an account change moves the seat; the move fails with the text that it gives.
    pub(super) static SEAT_STAYS: std::cell::Cell<Option<Box<dyn FnOnce() -> String>>> = const { std::cell::Cell::new(None) };
    // Runs in `lock_with_path` after each path result, before the lock that uses it.
    pub(super) static PATH_READ: std::cell::RefCell<Option<Box<dyn FnMut()>>> = const { std::cell::RefCell::new(None) };
    // Forces `handoff_finish` to fail after reseat in stop-first item hand-off tests to prove rollback + event recording.
    pub(super) static FORCE_HANDOFF_FINISH_ERR: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}
/// A running session of `project`, as the caller of its own requests.
pub(crate) fn seed_caller(core: &mut Sessions, project: &std::path::Path) -> crate::grants::Caller {
    let kind = crate::api::AgentKind::Claude;
    core.insert_test_entry(super::tests_seed_meta(
        "lead", kind, project, false, false, None,
    ));
    crate::grants::Caller {
        id: "lead".into(),
        project: project.into(),
    }
}
/// A terminal of the agent of session `id` that is not registered yet.
pub(crate) fn hold_terminal_start(core: &Sessions, id: &str) -> impl Sized + use<> {
    core.entries[id].acp.as_ref().unwrap().hold_terminal_start()
}
/// Rows wait for a save: the next request that brings the registry up to date writes them.
pub(crate) fn unsaved_mark(core: &Sessions) -> &std::sync::atomic::AtomicBool {
    &core.unsaved
}
pub(super) fn before_refresh(core: &mut Sessions) {
    match IN_REFRESH.take() {
        Some((0, hook)) => hook(core),
        Some((skip, hook)) => IN_REFRESH.set(Some((skip - 1, hook))),
        None => {}
    }
}
