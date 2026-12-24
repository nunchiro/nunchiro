//! An outward request of an ACP agent that nobody answered: refused over the protocol, and the agent's turn goes on.
use super::*;
use crate::api::SessionReq;

#[test]
fn an_acp_agent_goes_on_after_its_outward_request_was_refused() {
    let home = scratch("unanswered-acp");
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    ledger
        .set_rule(&project, |p| {
            p.profile = Some("unattended".into());
            Ok(())
        })
        .unwrap();
    let (id, _) = next_switch_tests::start_fake_acp(&home, &project, &mut core, &[]);
    let sent = home.join("sent");
    core.handle(Request::Session(SessionReq::AgentSend {
        id: id.clone(),
        text: format!("outward:{}", sent.display()),
    }))
    .unwrap();
    let ticks = |core: &mut Sessions, until: &dyn Fn(&Sessions) -> bool| {
        for _ in 0..500 {
            core.tick().unwrap();
            if until(core) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    };
    assert!(ticks(&mut core, &|c| !c.queue.items_of(&id).is_empty()));
    assert!(core.queue.attention(&id).working);
    let asked = core.queue.items_of(&id).remove(0).observed_at;
    core.unattended_denies(asked + 10 * 60_000);
    assert!(core.queue.items_of(&id).is_empty(), "refused");
    let room = crate::room::Log::open(&home, &project).read().unwrap();
    let lines: Vec<&str> = room.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(lines, ["Timed out without approval: Publish."]);
    assert!(
        ticks(&mut core, &|c| !c.queue.attention(&id).working),
        "the turn went on to its end"
    );
    assert!(!sent.exists(), "nothing ran");
    let _ = core.handle(Request::Stop);
}

#[test]
fn an_acp_mode_switch_is_never_refused() {
    let home = scratch("unanswered-mode");
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    ledger
        .set_rule(&project, |p| {
            p.profile = Some("unattended".into());
            Ok(())
        })
        .unwrap();
    let (id, log) = next_switch_tests::start_fake_acp(&home, &project, &mut core, &[]);
    // On an open task, so the core may write to the session.
    let (task, _) = ledger.make(&project, None, "x", &[], true, 1).unwrap();
    ledger
        .seat_on(&task.id, &id, "Builder", None, 1, &|_| true)
        .unwrap();
    let until = |core: &mut Sessions, what: &str, done: &dyn Fn(&Sessions) -> bool| {
        for _ in 0..500 {
            core.tick().unwrap();
            if done(core) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("{what}");
    };
    let room = || crate::room::Log::open(&home, &project).read().unwrap();
    let text = "This outward action was refused because nobody answered within 10 minutes.";
    let heard = || fs::read_to_string(&log).unwrap().contains(text);
    for (prompt, stays) in [
        ("untitled:switch_mode", true),
        ("leave-plan:auto", true),
        ("untitled:execute", false),
    ] {
        core.handle(Request::Session(SessionReq::AgentSend {
            id: id.clone(),
            text: prompt.into(),
        }))
        .unwrap();
        until(&mut core, prompt, &|c| !c.queue.items_of(&id).is_empty());
        let item = core.queue.items_of(&id).remove(0);
        let raised = core.unattended_denies(item.observed_at + 11 * 60_000);
        assert!(raised.is_empty(), "{prompt}");
        assert_eq!(
            core.queue.items_of(&id).len(),
            usize::from(stays),
            "{prompt}"
        );
        assert_eq!(room().len(), usize::from(!stays), "{prompt}");
        if stays {
            core.answer(&item.id, queue::Answer::Deny, true).unwrap();
            until(&mut core, prompt, &|c| !c.queue.attention(&id).working);
            assert!(!heard(), "{prompt}");
        }
    }
    until(&mut core, "the agent got the text", &|_| heard());
    let _ = core.handle(Request::Stop);
}

/// The refusal holds the ledger's lock, so no channel may take that lock again on its way.
#[test]
fn a_tool_permission_on_an_open_task_is_refused_over_each_channel() {
    for channel in ["hook", "screen", "acp"] {
        let (mut core, id, home) = if channel == "acp" {
            let home = scratch("unanswered-task-acp");
            let mut core = Sessions::open(&home).unwrap();
            let project = fs::canonicalize(&home).unwrap();
            let (id, _) = next_switch_tests::start_fake_acp(&home, &project, &mut core, &[]);
            let text = format!("edit:{}", project.join("edited").display());
            let send = SessionReq::AgentSend {
                id: id.clone(),
                text,
            };
            core.handle(Request::Session(send)).unwrap();
            (core, id, home)
        } else {
            let drawn = if channel == "screen" {
                dialog_after(0)
            } else {
                vec![]
            };
            let body = "cat > got <&0 &\ncat burst\n";
            let (mut core, id, home) = launch_script("unanswered-task", &drawn, body);
            core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
            if channel == "hook" {
                core.handle(Request::Session(SessionReq::Hook {
                    id: id.clone(),
                    event: "PermissionRequest".into(),
                    payload: serde_json::json!({
                        "tool_name": "Bash",
                        "tool_input": {"command": "rm -r build"},
                        "nunchiro_event_id": "ev",
                        "nunchiro_hold": true,
                    }),
                }))
                .unwrap();
                let now = queue::now_ms();
                core.queue.connect(now);
                assert!(core.queue.begin_hook("ev", now));
                assert!(core.queue.hold_hook_for(Some(&id), "ev", now));
            }
            (core, id, home)
        };
        let project = core.entries[&id].meta.project.clone();
        let ledger = crate::ledger::Ledger::open(&home);
        ledger
            .set_rule(&project, |p| {
                p.deny_after_min = Some(15);
                p.auto = true;
                Ok(())
            })
            .unwrap();
        let (task, _) = ledger.make(&project, None, "x", &[], true, 1).unwrap();
        ledger
            .seat_on(&task.id, &id, "Builder", None, 1, &|_| true)
            .unwrap();
        for _ in 0..500 {
            if !core.queue.items_of(&id).is_empty() {
                break;
            }
            core.tick().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let at = core.queue.items_of(&id).remove(0).observed_at + 15 * 60_000;
        let (ended, end) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let raised = core.unattended_denies(at);
            let _ = ended.send((core, raised));
        });
        let (mut core, raised) = end
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap_or_else(|_| panic!("{channel}: the refusal waits for its own lock"));
        assert_eq!(raised.len(), 1, "{channel}");
        assert!(raised[0].1.contains("denied it"), "{channel}: {raised:?}");
        assert!(core.queue.items_of(&id).is_empty(), "{channel}");
        let _ = fs::write(home.join("stop"), "");
        let _ = core.handle(Request::Stop);
    }
}
