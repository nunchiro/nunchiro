use super::*;
use crate::api::PermissionChoice;
use crate::sessions::writer;

#[test]
fn task_hand_preserves_cli_ceiling() {
    check_replacement(AgentKind::Codex);
}

#[test]
fn task_hand_preserves_acp_ceiling() {
    check_replacement(AgentKind::Acp);
}

/// The fixture's writer in Auto with no parent, and a live lead whose start words stated `mode`.
fn led_writer(
    name: &str,
    mode: PermissionChoice,
) -> (
    std::sync::Mutex<Sessions>,
    ScratchDir,
    crate::ledger::Task,
    String,
    String,
) {
    let (registry, home, repo, task, from) = item_writer_fixture(name, AgentKind::Claude);
    approve_fake_claude(&home, &[]);
    let ledger = crate::ledger::Ledger::open(&home);
    ledger
        .set_rule(&repo, |rule| {
            rule.seats = "auto".into();
            Ok(())
        })
        .unwrap();
    let mut core = registry.lock().unwrap();
    let writer = &mut core.entries.get_mut(&from).unwrap().meta;
    writer.ran_mode = Some("auto".into());
    assert!(writer.parent.is_none());
    // Outside the writer's checkout, which has one writer.
    let place = home.join("lead");
    fs::create_dir_all(&place).unwrap();
    let lead = cat_as(&mut core, &place, AgentKind::Claude);
    core.entries.get_mut(&lead).unwrap().meta.start_mode = Some(mode);
    drop(core);
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.lead = Some(lead.clone());
            Ok(true)
        })
        .unwrap();
    let task = ledger.of_seat(&from).unwrap();
    (registry, home, task, from, lead)
}

#[test]
fn an_auto_writer_without_a_parent_is_replaced_under_a_manual_lead() {
    let (registry, home, task, from, lead) =
        led_writer("task-hand-manual-lead", PermissionChoice::Ask);
    let start = claude_start(&task.place, &["--permission-mode", "auto"]);
    let launch =
        writer::hand_launch(&registry.lock().unwrap(), start, Some(&from), Some(&lead)).unwrap();
    let mut prepared = writer::prepare_hand_launch(launch).unwrap();
    assert_eq!(prepared.stated_mode(), Some(PermissionChoice::Ask));
    assert_eq!(prepared.ran_mode.as_deref(), Some("manual"));
    let mut core = registry.lock().unwrap();
    writer::check_hand_launch(&mut core, &task, Some(&from), "auto", &mut prepared, true).unwrap();
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn a_refused_hand_keeps_the_old_writer() {
    let (registry, home, task, from, lead) =
        led_writer("task-hand-lowered-lead", PermissionChoice::Auto);
    let start = claude_start(&task.place, &[]);
    let launch =
        writer::hand_launch(&registry.lock().unwrap(), start, Some(&from), Some(&lead)).unwrap();
    let mut prepared = writer::prepare_hand_launch(launch).unwrap();
    let mut core = registry.lock().unwrap();
    assert_eq!(prepared.stated_mode(), Some(PermissionChoice::Auto));
    // The user lowers the lead before the old writer is stopped.
    core.entries.get_mut(&lead).unwrap().meta.start_mode = Some(PermissionChoice::Ask);
    let checked =
        writer::check_hand_launch(&mut core, &task, Some(&from), "auto", &mut prepared, true);
    assert_eq!(
        checked.unwrap_err(),
        "seat permissions tightened during hand-off; try again"
    );
    assert!(core.seat_now(&from).live);
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn a_lead_lowered_after_the_stop_does_not_refuse_the_new_writer() {
    let (registry, home, task, from, lead) =
        led_writer("task-hand-lowered-after", PermissionChoice::Auto);
    let start = claude_start(&task.place, &[]);
    let launch =
        writer::hand_launch(&registry.lock().unwrap(), start, Some(&from), Some(&lead)).unwrap();
    let mut prepared = writer::prepare_hand_launch(launch).unwrap();
    let check = |core: &mut Sessions, launch: &mut Launch, replacing| {
        writer::check_hand_launch(core, &task, Some(&from), "auto", launch, replacing)
    };
    check(&mut registry.lock().unwrap(), &mut prepared, true).unwrap();
    let lowered = lead.clone();
    AFTER_HANDOFF_STOP.set(Some(Box::new(move |registry| {
        let mut core = registry.lock().unwrap();
        core.entries.get_mut(&lowered).unwrap().meta.start_mode = Some(PermissionChoice::Ask);
    })));
    writer::stop_hand_writer(&registry, &task, &from).unwrap();
    let mut core = registry.lock().unwrap();
    assert_eq!(
        core.entries[&lead].meta.start_mode,
        Some(PermissionChoice::Ask)
    );
    check(&mut core, &mut prepared, false).unwrap();
    let new = prepared.replace(&mut core, &from).unwrap();
    prepared.committed = true;
    assert_eq!(new.start_mode, Some(PermissionChoice::Auto));
    drop(core);
    end_handoff(registry, home);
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
        writer::hand_launch(&sessions, start, Some(&from), None).unwrap()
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
