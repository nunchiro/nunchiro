//! The user restarts a Lead that runs, in one request: from the card of a folder that macOS does not let it read, from the
//! line of a holder that is too old, or to use a changed setting.
use super::*;
use crate::api::{Blocked, BlockedReason, HolderStatus};

#[cfg(feature = "measure")]
type Before = fn(&Led);
type Change = fn(&mut Session);

impl Led {
    /// macOS does not let `id` read its folder.
    fn no_folder_access(&self, id: &str) {
        let mut core = self.p.core();
        let row = &mut core.entries.get_mut(id).unwrap().meta;
        row.blocked = Some(Blocked {
            reason: BlockedReason::FileAccess,
            path: row.cwd.clone(),
        });
    }
    /// The Lead needs a restart after an update.
    #[cfg(feature = "measure")]
    fn old_holder(&self) {
        let mut core = self.p.core();
        let row = &mut core.entries.get_mut(&self.p.lead).unwrap().meta;
        row.holder_status = Some(HolderStatus::NeedsRestart);
    }
    /// The user restarts `id`, whose agent runs.
    fn restarted(&self, id: &str) -> Result<Session, String> {
        let fix = serde_json::from_value(json!("restart_running")).map_err(|e| e.to_string())?;
        started(handoff_acp::problem_fix(&self.p.reg, None, id, fix))
    }
    /// The restart of `id` is refused: its agent runs on, and nothing is written.
    fn refused(&self, id: &str, why: &str, case: &str) {
        let held = self.holds();
        let refusal = self.restarted(id).map(|s| s.id).unwrap_err();
        assert!(refusal.contains(why), "{case}: {refusal}");
        assert!(self.p.runs(id), "{case}");
        assert!(self.p.core().entries[id].pty.is_some(), "{case}");
        assert!(self.holds() == held, "{case}");
        self.leads(&self.p.lead, case);
    }
    /// `change` comes after the next start is prepared, and before the lock that makes it.
    fn meanwhile(change: impl FnOnce(&mut Sessions) + 'static) {
        IN_PREPARE.set(Some(Box::new(move || {
            IN_REFRESH.set(Some((0, Box::new(change))));
        })));
    }
    /// The user types at the Lead: what others send waits.
    fn user_types(&self) {
        let id = self.p.lead.clone();
        let typing = Request::Chat(crate::api::ChatReq::Typing { id });
        self.p.core().handle(typing).unwrap();
    }
    /// The last key of the user is long enough ago.
    fn typing_ends(&self) {
        let mut core = self.p.core();
        let entry = core.entries.get_mut(&self.p.lead).unwrap();
        entry.delivery.typing_until = None;
    }
    /// The Lead restarts, and `body` runs while its agent stops. No result: nothing let it run then.
    fn while_it_stops<T>(&self, body: impl FnOnce() -> T) -> (Option<T>, Result<Session, String>) {
        let (stops, stopping) = std::sync::mpsc::channel();
        let (go, goes_on) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|threads| {
            let restart = threads.spawn(move || {
                exit_proof::DURING_CLOSE_HANDLE_STOP.set(Some(Box::new(move || {
                    let _ = stops.send(());
                    let _ = goes_on.recv();
                })));
                self.restarted(&self.p.lead)
            });
            let seen = stopping.recv().is_ok().then(body);
            drop(go);
            (seen, restart.join().unwrap())
        })
    }
    /// The permission that the user chose for new Codex sessions.
    fn chosen(&self, mode: PermissionChoice) {
        let mut core = self.p.core();
        core.set_agent_permission(AgentKind::Codex, mode, None)
            .unwrap();
    }
    /// Another session has the conversation of the Lead too.
    #[cfg(feature = "measure")]
    fn twin(&self) -> String {
        let (twin, conversation) = (self.p.other("twin"), self.lead().agent_session_id);
        let mut core = self.p.core();
        core.entries.get_mut(&twin).unwrap().meta.agent_session_id = conversation;
        twin
    }
}

#[cfg(feature = "measure")]
#[test]
fn a_lead_that_the_user_restarts_while_it_runs_stays_the_lead() {
    let cases: [(&str, Before); 5] = [
        ("folder", |l| l.no_folder_access(&l.p.lead)),
        ("holder", Led::old_holder),
        ("works", |l| {
            l.no_folder_access(&l.p.lead);
            l.p.core().queue.acp_turn(&l.p.lead, true).unwrap();
        }),
        ("holder-works", |l| {
            l.old_holder();
            l.p.core().queue.acp_turn(&l.p.lead, true).unwrap();
        }),
        ("idle", |_| {}),
    ];
    for kind in [AgentKind::Codex, AgentKind::Claude] {
        for (case, before) in cases {
            let l = Led::new(&format!("lead-running-{kind:?}-{case}"), kind);
            crate::team::mark_outside(&l.p.home, &l.p.lead, Source::Web).unwrap();
            before(&l);
            let conversation = l.lead().agent_session_id;
            let new = l
                .restarted(&l.p.lead)
                .unwrap_or_else(|e| panic!("{kind:?}, {case}: {e}"));
            assert_eq!(new.agent_session_id, conversation, "{kind:?}, {case}");
            let mark = l.p.core().read_outside(&new.id);
            assert_eq!(mark, Some(Source::Web), "{kind:?}, {case}");
            assert!(!l.p.core().entries.contains_key(&l.p.lead), "{case}");
            assert_eq!(l.end(&new.id), KEPT, "{kind:?}, {case}");
        }
    }
}

/// The window closes and starts them, as before. The refusal comes before anything is touched.
#[test]
fn every_other_session_is_left_to_the_window() {
    let row = |l: &Led, change: Change| {
        change(&mut l.p.core().entries.get_mut(&l.p.lead).unwrap().meta);
    };
    let cases: [(&str, Change); 3] = [
        ("no conversation", |m| m.agent_session_id = None),
        ("a side chat", |m| m.side_chat = true),
        ("a bot", |m| m.teammate = Some("bot".into())),
    ];
    for (n, (case, change)) in cases.into_iter().enumerate() {
        let l = Led::new(&format!("window-restarts-{n}"), AgentKind::Codex);
        l.no_folder_access(&l.p.lead);
        row(&l, change);
        l.refused(&l.p.lead, "restart_in_window:", case);
        l.p.end();
    }
    let l = Led::new("window-restarts-others", AgentKind::Codex);
    for id in [l.p.worker.clone(), l.p.other("other")] {
        l.no_folder_access(&id);
        l.refused(&id, "restart_in_window:", "no Lead");
    }
    let gone = l.restarted("no-such-session").map(|s| s.id).unwrap_err();
    assert!(gone.starts_with("restart_in_window:"), "{gone}");
    l.p.end();
}

/// Each refusal comes before the stop.
#[cfg(feature = "measure")]
#[test]
fn a_restart_that_is_refused_stops_nothing() {
    let cases: [(&str, Before, &str); 10] = [
        (
            "works",
            |l| {
                l.p.core().entries.get_mut(&l.p.lead).unwrap().meta.blocked = None;
                l.p.core().queue.acp_turn(&l.p.lead, true).unwrap();
            },
            "is busy: not closed",
        ),
        (
            "stops already",
            |l| {
                let lead = l.p.lead.clone();
                l.p.core().close_hold.handoff_stopping.insert(lead);
            },
            "is busy: not closed",
        ),
        (
            "runs twice",
            |l| drop(l.twin()),
            "conversation is already running",
        ),
        (
            "runs twice, and one row says that it ended",
            |l| {
                let twin = l.twin();
                l.p.core().entries.get_mut(&twin).unwrap().meta.state = SessionState::Exited;
            },
            "conversation is already running",
        ),
        (
            "too many conversations",
            |l| {
                let twin = l.twin();
                let mut core = l.p.core();
                ends(&mut core, &twin);
                for id in [&twin, &l.p.lead] {
                    let earlier = (0..40).map(|n| format!("conv-{n}-{id}")).collect();
                    core.entries
                        .get_mut(id)
                        .unwrap()
                        .meta
                        .prior_agent_session_ids = earlier;
                }
            },
            "too many prior conversations",
        ),
        (
            "cleared",
            |l| {
                let lead = l.p.lead.clone();
                Led::meanwhile(move |core| {
                    let row = &mut core.entries.get_mut(&lead).unwrap().meta;
                    let before = row.agent_session_id.replace("conv-after-the-clear".into());
                    row.prior_agent_session_ids.extend(before);
                });
            },
            "the session changed before the restart; try again",
        ),
        (
            "another model",
            |l| {
                let lead = l.p.lead.clone();
                Led::meanwhile(move |core| {
                    core.entries.get_mut(&lead).unwrap().meta.model = Some("gpt-6-luna".into());
                });
            },
            "the session changed before the restart; try again",
        ),
        (
            "its conversation is a side chat now",
            |l| {
                let twin = l.twin();
                let mut core = l.p.core();
                ends(&mut core, &twin);
                core.entries.get_mut(&twin).unwrap().meta.side_chat = true;
            },
            "Side chat is temporary",
        ),
        (
            "needs the Home lock now",
            |l| {
                let (seat, proj) = (l.p.home.join("team/home"), l.p.proj.clone());
                Led::meanwhile(move |_| {
                    let _ = fs::remove_dir_all(&seat);
                    fs::create_dir_all(seat.parent().unwrap()).unwrap();
                    std::os::unix::fs::symlink(&proj, &seat).unwrap();
                });
            },
            "the Home seat lock is missing",
        ),
        (
            "an approved argument that Codex may not get",
            |l| {
                use crate::approval::{command_check, command_grant};
                let bin = l.p.home.join("bin/codex").display().to_string();
                let args = ["-c", "check_for_update_on_startup=false"].map(String::from);
                let kind = AgentKind::Codex;
                let check = command_check(&l.p.home, kind, bin, args.into(), vec![]).unwrap();
                command_grant(&l.p.home, kind, check.hash.as_deref().unwrap()).unwrap();
            },
            "cannot set check_for_update_on_startup",
        ),
    ];
    for (n, (case, before, why)) in cases.into_iter().enumerate() {
        let l = Led::new(&format!("lead-running-refused-{n}"), AgentKind::Codex);
        l.no_folder_access(&l.p.lead);
        before(&l);
        l.refused(&l.p.lead, why, case);
        l.p.end();
    }
}

/// A Codex session without MCP servers of the user runs on a Codex home of its own. It still runs after a refusal.
#[test]
fn a_restart_that_is_refused_leaves_the_codex_home_as_it_is() {
    let l = Led::new("lead-running-codex-home", AgentKind::Codex);
    l.no_folder_access(&l.p.lead);
    let own = crate::sandbox::daily::seat_codex_home(&l.p.home, &l.p.lead).unwrap();
    let skill = own.join("skills/mine/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, "mine").unwrap();
    {
        let mut core = l.p.core();
        let row = &mut core.entries.get_mut(&l.p.lead).unwrap().meta;
        (row.no_mcp, row.codex_home) = (true, Some(own));
    }
    let lead = l.p.lead.clone();
    Led::meanwhile(move |core| {
        core.entries.get_mut(&lead).unwrap().meta.model = Some("gpt-6-luna".into());
    });
    l.refused(&l.p.lead, "the session changed", "its own Codex home");
    assert_eq!(fs::read_to_string(&skill).unwrap(), "mine");
    l.p.end();
}

/// The agent of an ended session is not restarted this way: its own card or Resume does it.
#[test]
fn a_restart_of_a_running_agent_needs_one() {
    let l = Led::new("lead-running-ended", AgentKind::Codex);
    l.agent_ends();
    let done = l.restarted(&l.p.lead).map(|s| s.id);
    assert_eq!(done, Err("agent is not running".to_string()));
    l.leads(&l.p.lead, "its agent ended");
    l.p.end();
}

/// The old agent does not stop: its holder does not answer, and nobody knows which process it is. When it ends later, the
/// core does not close the session.
#[test]
fn a_lead_whose_agent_does_not_stop_stays_the_lead() {
    use std::os::unix::process::CommandExt;
    let l = Led::new("lead-running-no-stop", AgentKind::Codex);
    let mut agent = std::process::Command::new("/bin/sleep");
    let mut agent = agent.arg("60").process_group(0).spawn().unwrap();
    {
        let mut core = l.p.core();
        let entry = core.entries.get_mut(&l.p.lead).unwrap();
        entry.pty.take().unwrap().stop().unwrap();
        entry.meta.holder_status = Some(HolderStatus::NeedsRestart);
        entry.stale = Some(Stale {
            record: crate::holder::Record {
                socket: l.p.home.join("no-holder.sock"),
                protocol: 0,
                pid: 0,
                started: 0,
            },
            pid: agent.id(),
            started: None,
            run_start: 0,
            retry: std::time::Instant::now() + std::time::Duration::from_secs(60),
            busy: 0,
        });
    }
    let done = l.restarted(&l.p.lead).map(|s| s.id);
    let stops = l.p.core().close_hold.handoff_stopping.contains(&l.p.lead);
    assert!(!stops, "what waits can go to the agent again");
    let still = agent.try_wait().unwrap().is_none();
    l.leads(&l.p.lead, "the agent did not stop");
    agent.kill().unwrap();
    agent.wait().unwrap();
    let silent = "session holder did not answer; the agent still runs";
    assert_eq!(done, Err(silent.to_string()));
    assert!(still);
    l.p.core().refresh().unwrap();
    let state = l.p.core().entries.get(&l.p.lead).map(|e| e.meta.state);
    assert!(!matches!(state, None | Some(SessionState::Closed)));
    l.leads(&l.p.lead, "the agent ended later");
    l.p.end();
}

/// The new agent does not start after the old one stopped: the session stays, and the user can resume it.
#[test]
fn a_lead_whose_restart_fails_stays_the_lead() {
    let l = Led::new("lead-running-no-start", AgentKind::Codex);
    l.no_folder_access(&l.p.lead);
    l.a_line_waits();
    let artifacts = l.p.home.join("artifacts");
    let place = artifacts.clone();
    Led::meanwhile(move |_| {
        let _ = fs::remove_dir_all(&place);
        fs::write(&place, "no folder").unwrap();
    });
    l.restarted(&l.p.lead).unwrap_err();
    assert!(!l.p.runs(&l.p.lead), "the old agent stopped");
    l.leads(&l.p.lead, "the new agent did not start");
    fs::remove_file(artifacts).unwrap();
    let new = l.resume();
    assert_eq!(l.end(&new), KEPT);
}

/// A line of its worker and a message of the user waited for the Lead: its next session has each of them once.
#[test]
fn what_waits_for_the_lead_goes_to_its_next_session() {
    let l = Led::new("lead-running-waits", AgentKind::Codex);
    l.no_folder_access(&l.p.lead);
    l.a_line_waits();
    let text = "also check the second folder";
    let sent =
        l.p.core()
            .begin_send("user", &l.p.lead, text.into(), vec![], true, "queued");
    sent.unwrap();
    let new = l.restarted(&l.p.lead).unwrap().id;
    for _ in 0..3 {
        l.p.core().wake_parents();
    }
    assert_eq!(l.lines_of_worker(&new), 1);
    let row = l.row(&new);
    let sends = row.send_queue.iter().chain(&row.send_log);
    let mine: Vec<_> = sends.filter(|s| s.content == text).collect();
    assert_eq!(mine.len(), 1);
    assert_ne!(mine[0].status, "canceled");
    l.p.end();
}

/// The stop of an agent can take seconds. The core answers other requests in that time, and the Lead still counts as
/// running, so nothing takes its place.
#[test]
fn the_core_answers_while_the_agent_of_a_restart_stops() {
    let l = Led::new("lead-running-off-lock", AgentKind::Codex);
    l.no_folder_access(&l.p.lead);
    let (seen, new) = l.while_it_stops(|| {
        let core = l.p.reg.try_lock().ok()?;
        Some(core.seat_now(&l.p.lead).live)
    });
    assert_eq!(seen, Some(Some(true)));
    l.leads(&new.unwrap().id, "after the stop");
    l.p.end();
}

/// A worker ends its turn while the agent of the Lead stops: the next session of the Lead hears it.
#[test]
fn a_worker_that_ends_its_turn_while_the_lead_stops_is_heard() {
    let l = Led::new("lead-running-hears", AgentKind::Codex);
    l.no_folder_access(&l.p.lead);
    let (seen, new) = l.while_it_stops(|| {
        l.worker_turn();
        l.p.core().wake_parents();
    });
    let new = new.unwrap().id;
    assert!(seen.is_some());
    for _ in 0..3 {
        l.p.core().wake_parents();
    }
    assert_eq!(l.lines_of_worker(&new), 1);
    l.p.end();
}

/// What waits while the user types is due when the typing ends. When the agent of the Lead stops then, it goes to the next
/// session of the Lead. The message of the user goes first. The first case has no restart: the agent gets that message.
#[test]
fn what_is_due_while_the_lead_stops_goes_to_its_next_session() {
    for restarts in [false, true] {
        let l = Led::new(&format!("lead-running-due-{restarts}"), AgentKind::Codex);
        l.no_folder_access(&l.p.lead);
        l.user_types();
        l.worker_turn();
        l.p.core().wake_parents();
        let text = "also check the fourth folder";
        let sent =
            l.p.core()
                .begin_send("user", &l.p.lead, text.into(), vec![], true, "queued");
        sent.unwrap();
        let sends = |id: &str| -> Vec<_> {
            let row = l.row(id);
            let sends = row.send_queue.iter().chain(&row.send_log);
            sends
                .map(|s| (s.sender.clone(), s.status.clone()))
                .collect()
        };
        let both =
            ["user", l.p.worker.as_str()].map(|from| (from.to_string(), "queued".to_string()));
        assert_eq!(sends(&l.p.lead), both, "both wait while the user types");
        let due = || {
            l.typing_ends();
            for _ in 0..2 {
                l.p.core().flush_delivery().unwrap();
            }
        };
        if restarts {
            let (seen, new) = l.while_it_stops(due);
            assert!(seen.is_some());
            assert_eq!(sends(&new.unwrap().id), both);
        } else {
            due();
            let first = ("user".to_string(), "delivered".to_string());
            assert!(sends(&l.p.lead).contains(&first), "{:?}", sends(&l.p.lead));
        }
        l.p.end();
    }
}

/// The core starts to stop while the agent of the Lead stops: no new agent starts.
#[test]
fn a_lead_does_not_start_again_in_a_core_that_stops() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let l = Led::new("lead-running-core-stops", AgentKind::Codex);
    l.no_folder_access(&l.p.lead);
    let stopping = std::sync::Arc::new(AtomicBool::new(false));
    let stops = stopping.clone();
    exit_proof::DURING_CLOSE_HANDLE_STOP.set(Some(Box::new(move || {
        stops.store(true, Ordering::SeqCst);
    })));
    let fix = Fix::RestartRunning;
    let done = handoff_acp::problem_fix(&l.p.reg, Some(&*stopping), &l.p.lead, fix);
    let done = started(done).map(|s| s.id);
    assert_eq!(done, Err("core is stopping".to_string()));
    assert!(!l.p.runs(&l.p.lead));
    l.leads(&l.p.lead, "the core stops");
    l.p.end();
}

/// A core that is killed at any moment of a restart has stored the message that waits, once. It can be canceled there: the
/// next core cancels what was queued too, and shows it with its text.
#[test]
fn a_message_that_waits_is_in_each_save_of_a_restart() {
    use crate::sessions::persist::AFTER_SAVE;
    type Restart = fn(&Led) -> Result<String, String>;
    let ways: [(&str, Restart); 2] = [
        ("restart", |l| l.restarted(&l.p.lead).map(|s| s.id)),
        ("switch", |l| l.p.try_switch(&l.p.lead)),
    ];
    for (case, restart) in ways {
        let l = Led::new(&format!("lead-running-stored-{case}"), AgentKind::Codex);
        if case == "restart" {
            l.no_folder_access(&l.p.lead);
        }
        let text = "also check the third folder";
        let sent =
            l.p.core()
                .begin_send("user", &l.p.lead, text.into(), vec![], true, "queued");
        sent.unwrap();
        let saves = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        let seen = saves.clone();
        AFTER_SAVE.set(Some(Box::new(move |home| {
            let stored = fs::read(home.join("sessions.json")).unwrap();
            let stored: Value = serde_json::from_slice(&stored).unwrap();
            let rows = stored["sessions"].as_array().unwrap().iter();
            let lists = rows.flat_map(|row| [&row["send_queue"], &row["send_log"]]);
            let sends = lists.flat_map(|list| list.as_array().into_iter().flatten());
            let mine = sends.filter(|s| s["content"] == text);
            let states: Vec<_> = mine.map(|s| s["status"].clone()).collect();
            seen.borrow_mut().push(states);
        })));
        let new = restart(&l);
        AFTER_SAVE.set(None);
        let new = l.row(&new.unwrap());
        let saves = saves.take();
        let once = |s: &Vec<Value>| *s == ["queued"] || *s == ["canceled"];
        assert!(saves.iter().all(once), "{case}: {saves:?}");
        assert_eq!(*saves.last().unwrap(), ["queued"], "{case}: {saves:?}");
        let sends = new.send_queue.iter().chain(&new.send_log);
        let mine: Vec<_> = sends.filter(|s| s.content == text).collect();
        assert_eq!(mine.len(), 1, "{case}");
        assert_eq!(mine[0].status, "queued", "{case}");
        l.p.end();
    }
}

/// The lowest counts for Codex: the mode of the session, and what the user chose for new sessions, also when that changes
/// during the restart. A mode that is not known counts as Ask.
#[test]
fn a_lead_that_restarts_has_the_lowest_mode() {
    let cases = [
        (Some(Ask), Auto, Ask),
        (Some(Auto), Ask, Ask),
        (Some(Auto), Auto, Auto),
        (None, Auto, Ask),
    ];
    let at_most = |l: &Led, new: Result<Session, String>, limit, case: &str| {
        let mode = l.row(&new.unwrap().id).start_mode;
        let held = |mode| crate::caps::rank(mode) <= crate::caps::rank(limit);
        assert!(mode.is_some_and(held), "{case}: {mode:?}");
        mode
    };
    for (n, (ran, chosen, limit)) in cases.into_iter().enumerate() {
        let l = Led::new(&format!("lead-running-mode-{n}"), AgentKind::Codex);
        l.chosen(chosen);
        l.ran_in(ran);
        let case = format!("it ran in {ran:?}, chosen is {chosen:?}");
        let mode = at_most(&l, l.restarted(&l.p.lead), limit, &case);
        assert!(ran != Some(chosen) || mode == Some(chosen), "{case}");
        l.p.end();
    }
    for stops in [false, true] {
        let l = Led::new(&format!("lead-running-lowered-{stops}"), AgentKind::Codex);
        l.chosen(Auto);
        l.ran_in(Some(Auto));
        let new = if stops {
            l.while_it_stops(|| l.chosen(Ask)).1
        } else {
            Led::meanwhile(|core| {
                let lower = core.set_agent_permission(AgentKind::Codex, Ask, None);
                lower.unwrap();
            });
            l.restarted(&l.p.lead)
        };
        at_most(&l, new, Ask, "the user lowers the setting");
        l.p.end();
    }
}
