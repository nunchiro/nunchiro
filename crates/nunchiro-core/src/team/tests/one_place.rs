//! A bot has one place at a time. After it got another one, its open seat of the earlier place takes no new work.
use super::*;

fn folder() -> PathBuf {
    fs::canonicalize(home()).unwrap()
}
/// The bot works in `project` from now.
fn moves(s: &Seats, id: &str, project: &Path) {
    let team = Team::open(&s.home);
    let mate = team.list().unwrap().into_iter().find(|m| m.id == id);
    let next = Teammate {
        project: Some(project.to_path_buf()),
        ..mate.unwrap()
    };
    team.save(Some(id.into()), next).unwrap();
}
fn scheduled(s: &Seats, id: &str, task: &str) -> Result<crate::api::Session, String> {
    let opener = Opener::Schedule("s1", crate::pressure::Who::Session);
    open_seat(&s.reg, id, Some(task), None, opener).map(|o| o.session)
}

#[test]
fn a_scheduled_task_opens_a_seat_in_the_bots_present_project() {
    let s = Seats::new();
    let other = folder();
    ticking(&s.reg, || {
        let (_, old) = lead_and_worker(&s);
        moves(&s, &s.helper, &other);
        let new = scheduled(&s, &s.helper, "water the plants").unwrap();
        assert_ne!(
            new.id, old.id,
            "the seat of the earlier project is not used"
        );
        assert_eq!(new.project, other);
        assert_ne!(
            new.parent, old.parent,
            "it does not report to the earlier Lead"
        );
        assert_eq!(
            s.state(&old.id),
            Ok(Closed),
            "one bot, one seat; the row stays"
        );
        assert_eq!(s.seat(&s.helper), Some(new.id));
    });
    s.end();
    let _ = fs::remove_dir_all(other);
}

#[test]
fn a_seat_at_work_in_the_earlier_project_is_not_disturbed() {
    let s = Seats::new();
    let other = folder();
    ticking(&s.reg, || {
        let old = s.open(&s.helper);
        s.hold(&old.id);
        moves(&s, &s.helper, &other);
        let refused = scheduled(&s, &s.helper, "water the plants")
            .expect_err("the task does not go into the seat of the earlier project");
        assert!(
            refused.contains("still at work in another project"),
            "{refused}"
        );
        assert_eq!(s.state(&old.id), Ok(Running));
        assert!(!s.logged().contains("water the plants"));
        assert!(s.row(&old.id).unwrap().send_queue.is_empty());
        // The owner's press without a task still shows the conversation that runs.
        let shown = open_seat(&s.reg, &s.helper, None, None, Opener::Window).unwrap();
        assert_eq!(shown.session.id, old.id);
        assert!(!shown.started);
    });
    s.end();
    let _ = fs::remove_dir_all(other);
}

#[test]
fn a_lead_gets_a_seat_of_its_own_project() {
    let s = Seats::new();
    let other = folder();
    let boss = Teammate {
        kind: AgentKind::Acp,
        agent: Some("fake".into()),
        lead: true,
        ..mate("Boss", Some(other.clone()))
    };
    let all = Team::open(&s.home).save(None, boss).unwrap();
    let boss = all.iter().find(|m| m.name == "Boss").unwrap().id.clone();
    ticking(&s.reg, || {
        let (_, old) = lead_and_worker(&s);
        moves(&s, &s.helper, &other);
        let caller = crate::grants::Caller {
            id: s.open(&boss).id,
            project: other.clone(),
        };
        let opener = Opener::Lead(&caller);
        let new = open_seat(&s.reg, &s.helper, Some("next task"), None, opener)
            .unwrap()
            .session;
        assert_ne!(
            new.id, old.id,
            "the seat of the earlier project is not used"
        );
        assert_eq!(new.project, other);
        assert_eq!(
            new.parent,
            Some(caller.id),
            "it reports to the Lead that asked"
        );
        assert_eq!(s.state(&old.id), Ok(Closed));
    });
    s.end();
    let _ = fs::remove_dir_all(other);
}

#[test]
fn a_new_conversation_in_another_project_leaves_the_earlier_lead() {
    let s = Seats::new();
    let other = folder();
    ticking(&s.reg, || {
        let (lead, old) = lead_and_worker(&s);
        assert_eq!(old.parent, Some(lead.id));
        moves(&s, &s.helper, &other);
        let new = s.now(&s.helper).unwrap();
        assert_eq!(new.project, other);
        assert_ne!(
            new.parent, old.parent,
            "it does not report to the earlier Lead"
        );
    });
    s.end();
    let _ = fs::remove_dir_all(other);
}

fn plain_seat(s: &Seats, project: &Path, bot: &str) -> String {
    let start = crate::api::StartSession {
        label: "seat".into(),
        args: vec!["fake".into()],
        ..crate::api::StartSession::empty(AgentKind::Acp, project.to_path_buf())
    };
    let mut launch = s
        .reg
        .lock()
        .unwrap()
        .launch_as(None, start, false)
        .unwrap()
        .owner_start()
        .prepare()
        .unwrap();
    let id = launch
        .start_as(&mut s.reg.lock().unwrap(), None, Admission::Tab)
        .unwrap()
        .id;
    launch.committed = true;
    s.reg.lock().unwrap().seat_session(&id, bot, None).unwrap();
    s.say(&id, "ready");
    s.idle(&id);
    id
}

#[test]
fn a_due_schedule_for_a_busy_bot_elsewhere_fails_with_card_and_run_now_keeps_existing_waiter() {
    use crate::schedule::{Outcome, Run, fire, run_now};
    use std::sync::atomic::AtomicBool;
    let s = Seats::new();
    let other = folder();
    ticking(&s.reg, || {
        let old = s.open(&s.helper);
        s.hold(&old.id);
        moves(&s, &s.helper, &other);
        let run = Run {
            kind: AgentKind::Acp,
            project: other.clone(),
            label: "Helper".into(),
            model: None,
            effort: None,
            task: Some("water the plants".into()),
            teammate: Some(s.helper.clone()),
            level: None,
        };
        let entry = s
            .reg
            .lock()
            .unwrap()
            .schedules
            .add(
                run,
                "00:00".into(),
                false,
                None,
                &Default::default(),
                0,
                &|_| 0,
            )
            .unwrap();
        let _ = fire(&s.reg, &AtomicBool::new(false), entry.next_ms, &|_| 0);
        let updated = s
            .reg
            .lock()
            .unwrap()
            .schedules
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.id == entry.id)
            .unwrap();
        let last = updated.last.expect("last run recorded");
        assert_eq!(last.result, Some(Outcome::Failed), "never held forever");
        assert!(
            last.reason
                .as_deref()
                .unwrap_or_default()
                .contains("still at work in another project"),
            "{last:?}"
        );
        assert_eq!(updated.earlier.len(), 1, "due run retried once");
        assert!(
            s.reg
                .lock()
                .unwrap()
                .failed_runs()
                .iter()
                .any(|f| f.schedule == entry.id),
            "failure card raised"
        );
        let key = format!("schedule:{}", entry.id);
        let err = run_now(&s.reg, &entry.id).unwrap_err();
        assert!(err.contains("still at work in another project"), "{err}");
        assert!(
            crate::pressure::take_key(&key).is_none(),
            "run_now created no waiter"
        );
        let without = s
            .reg
            .lock()
            .unwrap()
            .schedules
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.id == entry.id)
            .unwrap();
        assert_eq!(without.last.unwrap().result, Some(Outcome::Failed));
        crate::pressure::hold(
            key.clone(),
            "Helper".into(),
            "other".into(),
            crate::pressure::Asker::Schedule,
            2,
            Box::new(|_, _, _| Ok(String::new())),
        );
        let err = run_now(&s.reg, &entry.id).unwrap_err();
        assert!(err.contains("still at work in another project"), "{err}");
        assert!(
            crate::pressure::take_key(&key).is_some(),
            "run_now restored the waiting run"
        );
        let after = s
            .reg
            .lock()
            .unwrap()
            .schedules
            .list()
            .unwrap()
            .into_iter()
            .find(|e| e.id == entry.id)
            .unwrap();
        let after_last = after.last.unwrap();
        assert_eq!(after_last.result, Some(Outcome::Held));
        let reason = after_last.reason.unwrap();
        assert!(
            reason.contains("still at work in another project")
                && reason.contains(crate::pressure::WAITING_SCHEDULE),
            "{reason}"
        );
    });
    s.end();
    let _ = fs::remove_dir_all(other);
}

#[test]
fn a_changed_project_during_start_uses_its_own_error_not_held_here() {
    let s = Seats::new();
    let other = folder();
    moves(&s, &s.helper, &other);
    let opener = Opener::Schedule("s1", crate::pressure::Who::Session);
    let err = open_seat(
        &s.reg,
        &s.helper,
        Some("water the plants"),
        None,
        Opening::Message(opener, Some(&s.proj)),
    )
    .err()
    .expect("project changed");
    assert!(err.contains("changed projects"), "{err}");
    assert!(!err.starts_with(HELD_HERE), "{err}");
    assert!(!crate::pressure::is_held(&err), "{err}");
    s.end();
    let _ = fs::remove_dir_all(other);
}

#[test]
fn a_home_bot_on_a_linked_home_opens_before_team_home_exists() {
    let root = home();
    let real = root.join("real");
    let link = root.join("link");
    // Data folder is a real dir under a symlinked ancestor (like macOS /var -> /private/var),
    // because store::private_dir and DailyLock refuse a data folder that is itself a symlink.
    let real_data = real.join("data");
    let data = link.join("data");
    fs::create_dir_all(real_data.join("daily-workspace")).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/acp/fake_agent.py"
    );
    let log = real_data.join("daily-workspace/agent.log");
    let shown = log.display().to_string();
    fs::write(
        data.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [{fake:?}, {shown:?}, \"load\"]\nenv = []\n"
        ),
    )
    .unwrap();
    let hash = crate::approval::agent_status(&data, "fake").unwrap().hash;
    crate::approval::grant_agent(&data, "fake", &hash).unwrap();
    let chief = Teammate {
        kind: AgentKind::Acp,
        agent: Some("fake".into()),
        lead: true,
        ..mate("Chief", None)
    };
    let id = Team::open(&data).save(None, chief).unwrap()[0].id.clone();
    // Locked Home ACP bots default to native_mcp=Off and refuse unproved runtimes; opt the test seat into Inherit while keeping the Home lock.
    crate::team::grants::save(
        &data,
        &id,
        &crate::team::grants::BotGrants {
            native_mcp: Some(crate::api::NativeMcp::Inherit),
            ..Default::default()
        },
    )
    .unwrap();
    fs::remove_dir_all(data.join("team/home")).unwrap();
    assert!(!data.join("team/home").exists());
    assert_eq!(Team::open(&data).home(), real_data.join("team/home"));

    let reg = std::sync::Mutex::new(crate::sessions::Sessions::open(&data).unwrap());
    ticking(&reg, || {
        let fresh = fresh_lead(&reg, &id, Fresh::Close, std::time::Duration::from_secs(30))
            .unwrap()
            .session;
        assert_eq!(fresh.project, real_data.join("team/home"));
        until("the fresh seat is idle", || {
            reg.lock().unwrap().seat_idle(&fresh.id)
        });
        reg.lock().unwrap().close(&fresh.id, true, false).unwrap();
        fs::remove_dir_all(data.join("team/home")).unwrap();
        assert!(!data.join("team/home").exists());

        reg.lock()
            .unwrap()
            .goal_wakes
            .push((id.clone(), Goal(None, "tidy memory now".into())));
        wake_goals(&reg);
        until("the tidy prompt reached the Home bot", || {
            fs::read_to_string(&log)
                .unwrap_or_default()
                .contains("tidy memory now")
        });
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_linked_team_home_to_an_existing_folder_lists_and_opens_a_home_bot() {
    let root = home();
    let data = root.join("data");
    let target = root.join("external-home");
    fs::create_dir_all(data.join("team")).unwrap();
    fs::create_dir_all(&target).unwrap();
    let real_target = fs::canonicalize(&target).unwrap();
    std::os::unix::fs::symlink(&real_target, data.join("team/home")).unwrap();

    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/acp/fake_agent.py"
    );
    let log = root.join("agent.log");
    let shown = log.display().to_string();
    fs::write(
        data.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [{fake:?}, {shown:?}, \"load\"]\nenv = []\n"
        ),
    )
    .unwrap();
    let hash = crate::approval::agent_status(&data, "fake").unwrap().hash;
    crate::approval::grant_agent(&data, "fake", &hash).unwrap();

    let reg = std::sync::Mutex::new(crate::sessions::Sessions::open(&data).unwrap());
    let Reply::Team { home: folder, .. } = window(&reg, &data, Op::TeamList).unwrap() else {
        panic!("not a team reply");
    };
    assert_eq!(folder, real_target);
    assert_eq!(Team::open(&data).home(), real_target);

    let chief = Teammate {
        kind: AgentKind::Acp,
        agent: Some("fake".into()),
        lead: true,
        ..mate("Chief", None)
    };
    let id = Team::open(&data).save(None, chief).unwrap()[0].id.clone();
    crate::team::grants::save(
        &data,
        &id,
        &crate::team::grants::BotGrants {
            native_mcp: Some(crate::api::NativeMcp::Inherit),
            ..Default::default()
        },
    )
    .unwrap();
    ticking(&reg, || {
        let opened = open_seat(&reg, &id, None, None, Opener::Window).unwrap();
        assert_eq!(opened.session.project, real_target);
        assert_eq!(Team::open(&data).place(&opened.session.project), None);
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn retiring_elsewhere_closes_all_idle_chats_of_the_bot() {
    let s = Seats::new();
    let mid = folder();
    let other = folder();
    ticking(&s.reg, || {
        let first = s.open(&s.helper);
        let second = plain_seat(&s, &mid, &s.helper);
        moves(&s, &s.helper, &other);
        let third = scheduled(&s, &s.helper, "water the plants").unwrap();
        assert_eq!(third.project, other);
        assert_eq!(s.state(&first.id), Ok(Closed));
        assert_eq!(s.state(&second), Ok(Closed));
    });
    s.end();
    let _ = fs::remove_dir_all(mid);
    let _ = fs::remove_dir_all(other);
}

#[test]
fn turnover_run_clears_asking_on_project_seat_when_earlier_seat_sorts_first() {
    let s = Seats::with(", \"held\"");
    let other = folder();
    ticking(&s.reg, || {
        let a = plain_seat(&s, &s.proj, &s.lead);
        let b = plain_seat(&s, &other, &s.lead);
        let ((_, _l_a), (proj_b, l_b)) = if a < b {
            ((s.proj.clone(), a), (other.clone(), b))
        } else {
            ((other.clone(), b), (s.proj.clone(), a))
        };
        moves(&s, &s.lead, &proj_b);
        let res = std::thread::scope(|scope| {
            let h = scope.spawn(|| {
                crate::team::turnover::run(
                    &s.reg,
                    &proj_b,
                    crate::team::turnover::How::Now,
                    std::time::Duration::from_secs(30),
                )
            });
            until("asking shown on B", || {
                matches!(
                    crate::team::turnover::shown(&s.home, &l_b),
                    Some(crate::team::turnover::Turnover::Asking { .. })
                )
            });
            s.reg.lock().unwrap().close(&l_b, true, false).unwrap();
            h.join().unwrap()
        });
        assert!(res.is_err());
        assert!(
            crate::team::turnover::shown(&s.home, &l_b).is_none(),
            "B must not stay stuck in Asking"
        );
    });
    s.end();
    let _ = fs::remove_dir_all(other);
}

#[test]
fn a_recorded_worktree_bot_with_no_open_chat_gets_its_task() {
    let s = Seats::new();
    let (wt_root, wt, _) = recorded_worktrees(&s);
    moves(&s, &s.helper, &wt);
    ticking(&s.reg, || {
        let opened = send_to_bot(&s.reg, &s.helper, "water the plants".into()).unwrap();
        assert!(opened.started);
        assert_eq!(opened.session.project, s.proj);
        assert_eq!(opened.session.cwd, wt);
        until("the task reached the worktree bot", || {
            s.logged().contains("water the plants")
        });
    });
    s.end();
    let _ = fs::remove_dir_all(wt_root);
}

fn recorded_worktrees(s: &Seats) -> (PathBuf, PathBuf, PathBuf) {
    let wt_root = folder();
    let (wt_a, wt_b) = (wt_root.join("feat"), wt_root.join("next"));
    fs::create_dir_all(&wt_a).unwrap();
    fs::create_dir_all(&wt_b).unwrap();
    let row = |path: &Path, name: &str| {
        serde_json::json!({
            "project": s.proj,
            "path": path,
            "branch": name,
            "label": name,
            "root": wt_root,
        })
    };
    fs::write(
        s.home.join("worktrees.json"),
        serde_json::json!({
            "version": 1,
            "worktrees": [row(&wt_a, "feat"), row(&wt_b, "next")]
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        s.reg.lock().unwrap().recorded_worktree_project(&wt_a),
        Some(s.proj.clone())
    );
    (wt_root, wt_a, wt_b)
}

#[test]
fn a_recorded_worktree_bot_with_an_idle_chat_reuses_it_for_a_second_task() {
    let s = Seats::new();
    let (wt_root, wt_a, wt_b) = recorded_worktrees(&s);
    moves(&s, &s.helper, &wt_a);
    let chat = ticking(&s.reg, || {
        let first = send_to_bot(&s.reg, &s.helper, "first task".into()).unwrap();
        assert!(first.started);
        until("the first task reached the bot", || {
            s.logged().contains("first task")
        });
        s.idle(&first.session.id);
        let conv = s.row(&first.session.id).unwrap().agent_session_id;

        let second = send_to_bot(&s.reg, &s.helper, "second task".into()).unwrap();
        assert!(!second.started, "the open chat is reused");
        assert_eq!(second.session.id, first.session.id, "same session");
        assert_eq!(
            s.row(&second.session.id).unwrap().agent_session_id,
            conv,
            "same conversation"
        );
        assert_eq!(s.state(&first.session.id), Ok(Running), "nothing closed");
        assert_eq!(
            (s.reg.lock().unwrap()).seat_in(&first.session.id, &s.proj),
            Some(first.session.id.clone()),
            "news of the repository's tasks reach it"
        );
        until("the second task reached the bot", || {
            s.logged().contains("second task")
        });
        first.session.id
    });
    // After a restart a start finds an earlier run by the exact path only, so no ended chat is chosen that it misses.
    s.reg
        .lock()
        .unwrap()
        .set_state_for_test(&chat, crate::api::SessionState::Resumable);
    let row = s.row(&chat).unwrap();
    assert!(row.agent_session_id.is_some());
    for (place, finds) in [(&s.proj, true), (&wt_a, false), (&wt_b, false)] {
        let start = crate::api::StartSession::empty(row.kind, place.clone());
        let core = s.reg.lock().unwrap();
        let found = core.seat_to_resume(&s.helper, &start, row.level, None);
        assert_eq!(
            found,
            row.agent_session_id.clone().filter(|_| finds),
            "{place:?}"
        );
    }
    s.end();
    let _ = fs::remove_dir_all(wt_root);
}

#[test]
fn a_scheduled_task_reaches_a_busy_recorded_worktree_chat() {
    let s = Seats::new();
    let (wt_root, wt_a, _) = recorded_worktrees(&s);
    moves(&s, &s.helper, &wt_a);
    ticking(&s.reg, || {
        let first = s.open(&s.helper);
        assert_eq!(first.project, s.proj);
        assert_eq!(first.cwd, wt_a);
        s.hold(&first.id);
        let ran = scheduled(&s, &s.helper, "water the plants")
            .expect("busy chat in the same worktree takes the scheduled task");
        assert_eq!(ran.id, first.id, "same busy chat, not another project");
        assert_eq!(s.state(&first.id), Ok(Running));
        let row = s.row(&first.id).unwrap();
        assert!(
            row.send_queue
                .iter()
                .chain(&row.send_log)
                .any(|q| q.content.contains("water the plants")),
            "scheduled task queued on the busy chat"
        );
    });
    s.end();
    let _ = fs::remove_dir_all(wt_root);
}

/// As a start does it: the repository and its recorded worktrees are one place, so the busy chat takes the message.
#[test]
fn the_worktrees_of_one_repository_are_one_place() {
    let s = Seats::new();
    let (wt_root, wt_a, wt_b) = recorded_worktrees(&s);
    moves(&s, &s.helper, &wt_a);
    ticking(&s.reg, || {
        let old = s.open(&s.helper);
        s.hold(&old.id);
        moves(&s, &s.helper, &wt_b);
        assert_eq!(elsewhere(&s.reg.lock().unwrap(), &s.helper, &wt_b), None);
        let sent = send_to_bot(&s.reg, &s.helper, "task for next".into()).unwrap();
        assert_eq!((sent.started, sent.session.id), (false, old.id));
    });
    s.end();
    let _ = fs::remove_dir_all(wt_root);
}

#[test]
fn a_fresh_lead_in_a_recorded_worktree_hands_over_from_its_old_chat() {
    let s = Seats::new();
    let (wt_root, wt_a, _) = recorded_worktrees(&s);
    moves(&s, &s.lead, &wt_a);
    ticking(&s.reg, || {
        let old = s.open(&s.lead);
        assert_eq!(old.project, s.proj);
        assert_eq!(old.cwd, wt_a);
        let fresh = fresh_lead(
            &s.reg,
            &s.lead,
            Fresh::Handover,
            std::time::Duration::from_secs(30),
        )
        .unwrap();
        assert!(fresh.started && fresh.session.id != old.id);
        assert_eq!(fresh.session.project, s.proj);
        assert_eq!(fresh.session.cwd, wt_a);
        assert_eq!(s.state(&old.id), Ok(Closed), "the old chat closed");
        until("the new seat took over", || {
            s.logged().contains("You take over")
        });
        assert_eq!(
            s.logged().matches(HANDED).count(),
            1,
            "the old chat received the handover prompt"
        );
    });
    s.end();
    let _ = fs::remove_dir_all(wt_root);
}

#[test]
fn a_repository_bot_running_in_a_recorded_worktree_stays_at_the_repository_place() {
    let s = Seats::new();
    let (wt_root, wt_a, _) = recorded_worktrees(&s);
    ticking(&s.reg, || {
        let chat = plain_seat(&s, &wt_a, &s.helper);
        let row = s.row(&chat).unwrap();
        assert_eq!((&row.project, &row.cwd), (&s.proj, &wt_a));
        let core = s.reg.lock().unwrap();
        assert_eq!(
            core.seat_in(&s.helper, &s.proj).as_deref(),
            Some(chat.as_str())
        );
        assert_eq!(core.seat_in(&s.helper, &wt_a), Some(chat));
        assert_eq!(elsewhere(&core, &s.helper, &s.proj), None);
    });
    s.end();
    let _ = fs::remove_dir_all(wt_root);
}

#[test]
fn approving_a_goal_waits_while_the_lead_is_busy_elsewhere_and_sends_once_idle() {
    use crate::api::{ApprovalReq, Request};
    use crate::queue::Answer;
    let s = Seats::with(", \"held\"");
    let dir = folder();
    let other = dir.join("south");
    fs::create_dir_all(&other).unwrap();
    ticking(&s.reg, || {
        let old = s.open(&s.lead);
        s.say(&old.id, "read handoff.md");
        until("the old lead is busy", || {
            s.reg.lock().unwrap().seat_busy(&old.id)
        });
        moves(&s, &s.lead, &other);
        let card = s
            .reg
            .lock()
            .unwrap()
            .ask_goal(
                "home",
                other.clone(),
                s.lead.clone(),
                "Chief".into(),
                "Ship the fix".into(),
            )
            .unwrap();
        let send = || {
            s.reg
                .lock()
                .unwrap()
                .handle(Request::Approval(ApprovalReq::Answer {
                    item: card.clone(),
                    answer: Answer::AllowOnce,
                    confirmed: true,
                }))
        };
        let err = send().expect_err("refused while the lead is busy in the earlier project");
        let earlier = crate::pressure::place_name(&s.proj);
        assert!(
            err.contains("south")
                && err.contains(&earlier)
                && err.contains("still at work in another project"),
            "{err}"
        );
        {
            let core = s.reg.lock().unwrap();
            assert!(core.queue.owner_decision(&card).is_some(), "card stays");
            assert!(core.goal_wakes.is_empty(), "no goal queued");
        }
        assert!(
            crate::room::Log::open(&s.home, &other)
                .read()
                .unwrap()
                .is_empty(),
            "nothing written to the room"
        );

        fs::write(s.log.with_extension("log.go"), "").unwrap();
        s.idle(&old.id);
        send().unwrap();
        {
            let core = s.reg.lock().unwrap();
            assert!(core.queue.owner_decision(&card).is_none(), "card answered");
            assert_eq!(core.goal_wakes.len(), 1, "goal queued");
        }
        let room = crate::room::Log::open(&s.home, &other).read().unwrap();
        assert_eq!(room.len(), 1);
        assert!(room[0].body.contains("Ship the fix"));
        wake_goals(&s.reg);
        until("the goal reached the lead in the new project", || {
            s.logged().contains("Ship the fix")
        });
        assert_eq!(s.state(&old.id), Ok(Closed));
        assert!(s.reg.lock().unwrap().seat_in(&s.lead, &other).is_some());
    });
    s.end();
    let _ = fs::remove_dir_all(dir);
}
