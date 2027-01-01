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

/// An ACP agent starts on another road than a terminal, and the seat moves before the next look at ended turns.
#[test]
fn turn_that_ended_just_before_a_hand_off_reaches_the_task() {
    let (registry, home, _repo, _task, from) =
        item_writer_fixture("handoff-ended-turn", AgentKind::Claude);
    let _log = approve_fake_acp(&home, &[]);
    {
        let mut core = registry.lock().unwrap();
        core.queue.acp_turn(&from, true).unwrap();
        core.queue.acp_turn(&from, false).unwrap();
    }
    let to = AgentKind::Acp;
    let reply = handoff_send(
        &registry,
        None,
        &from,
        to,
        Some("fake"),
        "go on",
        (None, None),
    );
    assert!(matches!(reply, Ok(Reply::Switched { .. })), "{reply:?}");
    let task = crate::ledger::Ledger::open(&home).list().unwrap().remove(0);
    end_handoff(registry, home);
    assert!(task.result.is_some_and(|r| r.first.is_some()));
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
    let writer = core.entries.get_mut(&from).unwrap();
    writer.observer.mode = Some(PermissionChoice::Auto);
    writer.meta.ran_mode = Some("auto".into());
    assert!(writer.meta.parent.is_none());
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
    // The words go down with the lead; the task keeps its new writer.
    assert_eq!(new.start_mode, Some(PermissionChoice::Ask));
    // The lead of the task is also the lead of the new writer's next run.
    assert_eq!(new.lineage.under, Some(lead));
    // A worker that names the old writer is held to the new one.
    let mut child = core.entries[&from].meta.clone();
    (child.id, child.parent) = ("child".into(), Some(from.clone()));
    core.insert_test_entry(child);
    let caller = crate::grants::Caller {
        id: "child".into(),
        project: task.place.clone(),
    };
    let auto = claude_start(&task.place, &["--permission-mode", "auto"]);
    let refused = core.launch_as(Some(&caller), auto, false).err().unwrap();
    assert!(refused.contains("mode of your lead, manual"), "{refused}");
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
    // The writer has stopped: the start is held to its ceiling and not refused.
    check(&mut prepared).unwrap();
    assert_eq!(prepared.limit.cap, PermissionChoice::Ask);
    end_handoff(registry, home);
}
