use super::*;
use crate::sessions::writer;

#[test]
fn task_hand_preserves_cli_ceiling() {
    check_replacement(AgentKind::Codex);
}

#[test]
fn task_hand_preserves_acp_ceiling() {
    check_replacement(AgentKind::Acp);
}

fn check_replacement(kind: AgentKind) {
    let (registry, home, repo, task, from) =
        item_writer_fixture("task-hand-mode", AgentKind::Claude);
    let args = if kind == AgentKind::Acp {
        approve_fake_acp(&home, &[]);
        vec!["fake".into()]
    } else {
        vec![]
    };
    let start = StartSession {
        kind,
        project: repo.clone(),
        worktree: false,
        label: "Builder".into(),
        args,
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    };
    let seats = crate::ledger::Ledger::open(&home).place(&repo).seats;
    let launch = {
        let mut sessions = registry.lock().unwrap();
        sessions.entries.get_mut(&from).unwrap().meta.ran_mode = Some("manual".into());
        writer::hand_launch(&sessions, start, Some(&from)).unwrap()
    };
    let expected = launch.ran_mode.clone().unwrap();
    let mut prepared = writer::prepare_hand_launch(launch).unwrap();
    assert_eq!(prepared.ran_mode.as_ref(), Some(&expected));
    writer::stop_hand_writer(&registry, &task, &from).unwrap();
    let check = |launch: &mut Launch| {
        writer::check_hand_launch(
            &mut registry.lock().unwrap(),
            &task,
            Some(&from),
            &seats,
            launch,
            false,
        )
    };
    check(&mut prepared).unwrap();
    prepared.ran_mode = Some("auto".into());
    assert_eq!(
        check(&mut prepared).unwrap_err(),
        "the replacement exceeds the writer's permissions"
    );
    end_handoff(registry, home);
}
