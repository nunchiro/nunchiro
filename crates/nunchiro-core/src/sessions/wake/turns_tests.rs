//! The way of one ended turn from the queue of a live session to its task.
use super::*;
use crate::api::{AgentKind, Request, StartSession};
use crate::team::Level;

/// A core with one live session that has the writing seat of a task: the folder, the core, the session, the ledger.
fn seated() -> (tempfile::TempDir, Sessions, String, Ledger) {
    let tmp = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(tmp.path()).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: home.clone(),
            worktree: false,
            label: "Builder".into(),
            args: vec!["/bin/sleep".into(), "300".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let ledger = Ledger::open(&home);
    let (task, _) = ledger.make(&home, None, "x", &[], false, 1).unwrap();
    (ledger.seat_on(&task.id, &id, "Builder", None, 1, &|_| true)).unwrap();
    core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
    (tmp, core, id, ledger)
}

fn first_model(ledger: &Ledger) -> Option<String> {
    let result = ledger.list().unwrap().remove(0).result;
    Some(result?.first?.model)
}

#[test]
fn turn_that_a_close_cuts_off_reaches_the_task() {
    let (_tmp, mut core, id, ledger) = seated();
    core.entries.get_mut(&id).unwrap().meta.model = Some("sonnet".into());
    core.queue.acp_turn(&id, true).unwrap();
    let closed = core.close(&id, true, false);
    let model = first_model(&ledger);
    let _ = core.handle(Request::Stop);
    closed.unwrap();
    assert_eq!(model.as_deref(), Some("sonnet"));
}

#[test]
fn ended_turn_tells_the_task_the_model_that_really_ran() {
    let (_tmp, mut core, id, ledger) = seated();
    for model in ["haiku", "sonnet"] {
        let meta = &mut core.entries.get_mut(&id).unwrap().meta;
        meta.level = Some(Level::Light);
        meta.model = Some(model.into());
        core.queue.acp_turn(&id, true).unwrap();
        core.queue.acp_turn(&id, false).unwrap();
        record(&mut core);
    }
    let result = ledger.list().unwrap().remove(0).result;
    let _ = core.handle(Request::Stop);
    let result = result.expect("no turn was recorded");
    let model = |ran: Option<Ran>| ran.unwrap().model;
    assert_eq!(result.size, Some(Level::Light));
    assert_eq!(
        (model(result.first), model(result.last)),
        ("haiku".into(), "sonnet".into())
    );
}
