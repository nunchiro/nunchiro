use super::*;
use std::time::Duration;

fn turnover(c: &Chats) {
    let _ = team::turnover::run(&c.reg, &c.place, team::turnover::How::Now, Duration::ZERO);
}

fn handover(c: &Chats) {
    let _ = team::fresh_lead(&c.reg, &c.bot, team::Fresh::Handover, Duration::ZERO);
}

fn approval(c: &Chats) {
    let ledger = crate::ledger::Ledger::open(&c.home);
    let (t, _) = ledger
        .make(&c.place, Some(&c.bot), TASK, &[], false, 1)
        .unwrap();
    ledger.merge_ok(&t.id, "abcdef0123", 2).unwrap();
    let mut core = c.reg.lock().unwrap();
    core.merge_yes_on_resume(&c.old);
    core.merge_yes_on_resume(&c.here);
}

fn goal(c: &Chats) {
    c.reg.lock().unwrap().goal_wakes.push((
        c.bot.clone(),
        team::Goal(Some(c.place.clone()), TASK.into()),
    ));
    team::wake_goals(&c.reg);
}

fn hand(c: &Chats) {
    team::window(
        &c.reg,
        &c.home,
        team::Op::BotHand {
            id: c.bot.clone(),
            worktree: c.place.clone(),
            goal: Some(TASK.into()),
        },
    )
    .unwrap();
}

#[test]
fn bot_messages_choose_the_project_in_both_orders() {
    let sends: [fn(&Chats); 6] = [scheduled, goal, hand, turnover, handover, approval];
    for send in sends {
        for old_first in [true, false] {
            moved(old_first, true, |c| {
                send(c);
                assert!(!handed(&c.reg, &c.here).is_empty());
            });
        }
    }
}

#[test]
fn turnover_without_a_local_chat_sends_nothing() {
    moved(true, false, |c| {
        assert!(
            team::turnover::run(&c.reg, &c.place, team::turnover::How::Now, Duration::ZERO)
                .is_err()
        );
    });
}

#[test]
fn new_conversation_never_asks_the_former_project_to_hand_over() {
    moved(true, false, handover);
}

#[test]
fn only_the_resumed_chat_in_the_task_project_gets_the_approval() {
    moved(true, true, |c| {
        approval(c);
        assert!(handed(&c.reg, &c.here).iter().any(|s| s.contains(TASK)));
    });
}

#[test]
fn the_existing_core_line_gate_still_recognises_a_task_lead() {
    moved(true, true, |c| {
        let ledger = crate::ledger::Ledger::open(&c.home);
        ledger
            .make(&c.place, Some(&c.bot), TASK, &[], false, 1)
            .unwrap();
        ledger.set_place(&c.place, None, None, Some(true)).unwrap();
        let s = c.reg.lock().unwrap();
        assert!(s.core_may(&c.old).is_ok());
        assert!(s.core_may(&c.here).is_ok());
    });
}

#[test]
fn a_failed_due_start_keeps_its_reason_and_retry() {
    moved(true, false, |c| {
        let fired = schedule::fire(&c.reg, &AtomicBool::new(true), c.entry.next_ms, &|_| 0);
        assert_eq!(fired, vec![Err("core is stopping".into())]);
        let entry = c.reg.lock().unwrap().schedules.list().unwrap().remove(0);
        let last = entry.last.unwrap();
        assert_eq!(last.result, Some(Outcome::Failed));
        assert_eq!(last.reason.as_deref(), Some("core is stopping"));
        assert_eq!(entry.earlier.len(), 1);
        assert_eq!(entry.earlier[0].result, Some(Outcome::Failed));
    });
}

#[test]
fn run_now_restores_a_waiting_run_when_the_former_chat_is_busy() {
    moved(true, false, |c| {
        let key = format!("schedule:{}", c.entry.id);
        assert!(crate::pressure::hold(
            key.clone(),
            "Helper".into(),
            "Here".into(),
            crate::pressure::Asker::Schedule,
            2,
            Box::new(|_, _, _| unreachable!())
        ));
        assert!(schedule::run_now(&c.reg, &c.entry.id).is_err());
        assert!(crate::pressure::take_key(&key).is_some());
        let s = c.reg.lock().unwrap();
        assert!(!s.queue.has_schedule_failed(&c.entry.id));
        let entry = s.schedules.list().unwrap().remove(0);
        assert!(entry.earlier.is_empty());
        let last = entry.last.unwrap();
        assert_eq!(last.result, Some(Outcome::Held));
        let reason = last.reason.unwrap();
        assert!(
            reason.contains("north")
                && reason.contains("south")
                && reason.contains(crate::pressure::WAITING_SCHEDULE),
            "{reason}"
        );
    });
}

#[test]
fn a_replacement_follows_the_live_local_seat() {
    moved(true, true, |c| {
        let (mate, place) = Team::open(&c.home).seat(&c.bot).unwrap();
        let s = c.reg.lock().unwrap();
        let mut launch = s.launch(StartSession::empty(mate.kind, place));
        launch.limit.named = Some(None);
        let launch = launch.for_seat(&s, &mate, &team::Opener::Window, None);
        assert_eq!(launch.limit.follows.as_ref(), Some(&c.here));
        assert!(!launch.limit.anew);
    });
}

#[test]
fn undo_checks_the_local_seat_before_checking_the_old_conversation() {
    moved(true, true, |c| {
        let err = team::undo_fresh(&c.reg, &c.bot, &c.old, &c.here)
            .err()
            .unwrap();
        assert!(
            err.contains("old conversation cannot be continued"),
            "{err}"
        );
    });
}

#[test]
fn resume_ranks_only_local_history() {
    moved(false, true, |c| {
        let mut s = c.reg.lock().unwrap();
        for id in [&c.here, &c.old] {
            let m = &mut s.entries.get_mut(id).unwrap().meta;
            m.state = SessionState::Resumable;
            m.kind = AgentKind::Codex;
            m.agent_session_id = Some(id.clone());
        }
        let start = StartSession::empty(AgentKind::Codex, c.place.clone());
        assert_eq!(
            s.seat_to_resume(&c.bot, &start, None, None).as_ref(),
            Some(&c.here)
        );
    });
}
