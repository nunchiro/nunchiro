//! U3 in a registry: an owner-held item's prompt is never denied (MF-7), and a prompt the core cannot deny is raised
//! once, not retried every second (SF-6).
use super::*;

/// A registry with one live session (`/bin/sleep`, read as Claude) named Lead and on no task, in the home's own place,
/// set to `profile`.
fn lead(profile: &str) -> (PathBuf, Sessions, String) {
    let home = std::env::temp_dir().join(format!("ns-u3-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let id = seat(&mut core, &home, profile);
    (home, core, id)
}
/// One more such session, in the place `project`.
fn seat(core: &mut Sessions, project: &Path, profile: &str) -> String {
    let mut launch = core
        .launch(crate::api::StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: project.to_path_buf(),
            worktree: false,
            label: String::new(),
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
    let meta = &mut core.entries.get_mut(&id).unwrap().meta;
    (meta.kind, meta.label) = (AgentKind::Claude, "Lead".into());
    crate::ledger::Ledger::open(&core.home)
        .set_rule(project, |p| {
            p.profile = Some(profile.into());
            Ok(())
        })
        .unwrap();
    id
}

/// `lead`, as the writer seat of an open task.
fn seated(profile: &str) -> (PathBuf, Sessions, String, String) {
    let (home, core, id) = lead(profile);
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&home, None, "x", &[], true, 1).unwrap();
    ledger
        .seat_on(&task.id, &id, "Builder", None, 1, &|_| true)
        .unwrap();
    (home, core, id, task.id)
}

fn done(mut core: Sessions, home: PathBuf) {
    let _ = core.handle(crate::api::Request::Stop);
    drop(core);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn policy_mf7_sf6_u3_skips_owner_custody_and_raises_an_undeniable_prompt_once() {
    let (home, mut core, id, task) = seated("unattended");
    let ledger = crate::ledger::Ledger::open(&home);
    let hold = |holder: CustodyHolder| {
        ledger
            .change_task_with_wakes(&task, |t, _| {
                t.custody.holder = holder;
                Ok(true)
            })
            .unwrap();
    };
    // An ACP-sourced prompt with no ACP client: the core cannot deny it (no protocol, no screen proof).
    core.queue
        .acp_ask(&id, queue::Kind::Permission, "Run cargo test".into())
        .unwrap();
    let late = queue::now_ms() + 11 * 60_000;
    hold(CustodyHolder::Owner);
    assert!(
        core.unattended_denies(late).is_empty(),
        "the owner holds the item"
    );
    hold(CustodyHolder::default());
    let first = core.unattended_denies(late);
    assert_eq!(first, vec![(id.clone(), UNDENIED)]);
    assert!(
        core.unattended_denies(late + 1_000).is_empty(),
        "not retried every second"
    );
    done(core, home);
}

/// SF-1: the U2 gate blocks a dirty writer's turn end only where the policy drives; a `classic` place with its
/// bundle is still `advance.rs`'s.
#[test]
fn policy_sf1_settle_gate_leaves_a_classic_place_to_auto_advance() {
    for (profile, blocks) in [("classic", false), ("unattended", true)] {
        let (home, core, id, _) = seated(profile);
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
                .args(args)
                .current_dir(&home)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(home.join("a.txt"), "1").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "-qm", "one"]);
        std::fs::write(home.join("a.txt"), "2").unwrap();
        let registry = std::sync::Mutex::new(core);
        let block = crate::policy::gate::on_stop(&home, &registry, &id, "Stop");
        assert_eq!(block.is_some(), blocks, "{profile}");
        done(registry.into_inner().unwrap(), home);
    }
}

/// SF-3: the policy's `needs_you` never replaces an ask already open on the item; with none open it raises its own,
/// asked as `policy:<place>`.
#[test]
fn policy_sf3_needs_you_keeps_an_open_ask() {
    for agent_asked in [true, false] {
        let (home, mut core, id, task) = seated("unattended");
        core.queue
            .acp_ask(&id, queue::Kind::Permission, "Run cargo test".into())
            .unwrap();
        let ledger = crate::ledger::Ledger::open(&home);
        if agent_asked {
            let ask =
                crate::ledger::Ask::new("ask-a", "Which file?", vec![], id.clone(), 1).unwrap();
            ledger
                .change_task_with_wakes(&task, |t, _| {
                    t.set_ask(ask.clone())?;
                    Ok(true)
                })
                .unwrap();
        }
        let registry = std::sync::Mutex::new(core);
        crate::policy::run::pass(&registry, &home, queue::now_ms() + 11 * 60_000);
        let now = ledger
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task)
            .unwrap();
        let ask = now.ask.expect("the item reads needs_you");
        match agent_asked {
            true => assert_eq!(ask.id, "ask-a", "the agent's question stays"),
            false => assert_eq!(ask.by, crate::policy::identity(&home)),
        }
        done(registry.into_inner().unwrap(), home);
    }
}

/// Nobody answered in time, and the core itself asks the owner about the task. No session asks, and still there is one
/// card, also after a start of the core. It says who asks, and the owner's answer closes it.
#[test]
fn a_question_of_the_core_itself_gets_its_card() {
    let (home, mut core, id, task) = seated("unattended");
    core.queue
        .acp_ask(&id, queue::Kind::Permission, "Run cargo test".into())
        .unwrap();
    let registry = Mutex::new(core);
    crate::policy::run::pass(&registry, &home, queue::now_ms() + 11 * 60_000);
    let mut core = registry.into_inner().unwrap();
    let ask = || {
        let all = crate::ledger::Ledger::open(&home).list().unwrap();
        all.into_iter().find(|t| t.id == task).unwrap().ask
    };
    let asked = ask().expect("the question is stored");
    let cards = core.queue.owner_items();
    assert_eq!(cards.len(), 1, "one card for: {}", asked.text);
    let Some(queue::OwnerAsk::ItemAsk { ask_id, by, .. }) = &cards[0].owner else {
        panic!("the question's card");
    };
    assert_eq!((ask_id, by), (&asked.id, &crate::policy::identity(&home)));
    assert!(!core.entries.contains_key(&cards[0].session_id));
    let stored = queue::Queue::open(&home).unwrap().owner_items();
    assert_eq!(stored.len(), 1, "after a start");
    let words = queue::Answer::DenyWith {
        text: "Go on".into(),
    };
    core.answer(&cards[0].id, words, false).unwrap();
    assert!(ask().is_none() && core.queue.owner_items().is_empty());
    done(core, home);
}

/// A home with one open task for each `(question id, who asks)`. Each question stands on its task and has no card.
fn stored_questions(asks: &[(&str, &str)]) -> (PathBuf, crate::ledger::Ledger, Vec<String>) {
    let home = std::env::temp_dir().join(format!("ns-ask-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    let mut tasks = vec![];
    for (ask, by) in asks {
        let (task, _) = ledger.make(&home, None, ask, &[], true, 1).unwrap();
        let ask = crate::ledger::Ask::new(*ask, "Which port?", vec![], *by, 1).unwrap();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.set_ask(ask.clone())?;
                Ok(true)
            })
            .unwrap();
        tasks.push(task.id);
    }
    (home, ledger, tasks)
}
/// The cards of questions about a task: the id of the card and of its question.
fn question_cards(core: &Sessions) -> Vec<(String, String)> {
    let mut all = vec![];
    for item in core.queue.owner_items() {
        if let Some(queue::OwnerAsk::ItemAsk { ask_id, .. }) = item.owner {
            all.push((item.id, ask_id));
        }
    }
    all
}
fn questions_shown(core: &Sessions) -> Vec<String> {
    question_cards(core).into_iter().map(|(_, q)| q).collect()
}

/// A version before stored a question of the core itself on the task, but no card. The next start shows one card for it,
/// a further start shows no second one, and the owner's answer closes both. A closed task and a task without a question
/// get no card.
#[test]
fn a_question_stored_without_a_card_gets_one_at_the_start() {
    let (home, ledger, tasks) =
        stored_questions(&[("ask-old", "policy:/x"), ("ask-closed", "policy:/x")]);
    ledger.make(&home, None, "y", &[], true, 1).unwrap();
    ledger.close(&tasks[1], "done", 2).unwrap();
    let kept = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == tasks[1]);
    assert!(
        kept.unwrap().ask.is_some(),
        "a closed task keeps its question"
    );
    let mut core = Sessions::open(&home).unwrap();
    let first = question_cards(&core);
    assert_eq!(questions_shown(&core), ["ask-old"], "one card at the start");
    let _ = core.handle(crate::api::Request::Stop);
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(question_cards(&core), first, "the same card later");
    let words = queue::Answer::DenyWith {
        text: "8080".into(),
    };
    core.answer(&first[0].0, words, false).unwrap();
    drop(core);
    let core = Sessions::open(&home).unwrap();
    let open = |t: &crate::ledger::Task| t.closed.is_none() && t.ask.is_some();
    assert!(!ledger.list().unwrap().iter().any(open));
    assert!(question_cards(&core).is_empty(), "answered");
    done(core, home);
}

/// The answer is stored first, and the start could not write it on the task yet: this question gets no card, the open
/// one beside it does.
#[test]
fn a_question_with_a_stored_answer_gets_no_card_at_the_start() {
    let (home, ledger, tasks) =
        stored_questions(&[("ask-answered", "s-asker"), ("ask-open", "s-asker")]);
    let ask = ledger.list().unwrap().remove(0).ask.unwrap();
    assert_eq!(ask.id, "ask-answered");
    let row = serde_json::json!({"task": tasks[0], "place": home, "ask": ask, "answer": "8080",
        "state": "waiting", "send_id": null, "incarnation": null});
    let file = home.join("task-answers.json");
    let rows = serde_json::json!({"version": 1, "rows": [row]});
    std::fs::write(&file, rows.to_string()).unwrap();
    // A folder in the place of the lock: the start takes no stored answer up.
    let lock = home.join(".task-answers.lock");
    let _ = std::fs::remove_file(&lock);
    std::fs::create_dir(&lock).unwrap();
    let core = Sessions::open(&home).unwrap();
    assert!(ledger.list().unwrap()[0].ask.is_some(), "not taken up yet");
    assert_eq!(
        questions_shown(&core),
        ["ask-open"],
        "the answered one stays away"
    );
    drop(core);
    std::fs::remove_dir(&lock).unwrap();
    let core = Sessions::open(&home).unwrap();
    assert!(ledger.list().unwrap()[0].ask.is_none(), "taken up");
    assert_eq!(questions_shown(&core), ["ask-open"]);
    done(core, home);
}

/// A damaged file of answers is set aside. At this start nobody knows which question has an answer, so none is shown.
#[test]
fn a_damaged_file_of_answers_gives_no_card_at_this_start() {
    for bad in [
        "{",
        r#"{"version":2,"rows":[]}"#,
        r#"{"version":1,"rows":[{}]}"#,
    ] {
        let (home, _, _) = stored_questions(&[("ask-old", "s-asker"), ("ask-core", "core")]);
        std::fs::write(home.join("task-answers.json"), bad).unwrap();
        let core = Sessions::open(&home).unwrap();
        assert_eq!(questions_shown(&core), [""; 0], "{bad}");
        assert!(!home.join("task-answers.json").exists(), "set aside");
        drop(core);
        // The file is gone at the next start, which asks once more.
        let core = Sessions::open(&home).unwrap();
        assert_eq!(questions_shown(&core), ["ask-old", "ask-core"], "{bad}");
        done(core, home);
    }
}

/// All cards of one start go into the queue in one write, and no more than it holds.
#[test]
fn stored_questions_are_shown_in_one_write() {
    let writes = |count: usize| {
        let ids: Vec<String> = (0..count).map(|n| format!("ask-{n}")).collect();
        let asks: Vec<(&str, &str)> = ids.iter().map(|id| (id.as_str(), "core")).collect();
        let (home, _, _) = stored_questions(&asks);
        let core = Sessions::open(&home).unwrap();
        // Another card of the core can stand there already.
        let (all, shown) = (core.queue.owner_items().len(), questions_shown(&core).len());
        assert_eq!(shown, count.min(64 - (all - shown)));
        let stored = queue::Queue::open(&home).unwrap().owner_items();
        assert_eq!(stored.len(), all, "in the file");
        let writes = core.queue.revision();
        done(core, home);
        writes
    };
    let one = writes(1);
    assert_eq!(writes(3), one);
    assert_eq!(writes(66), one);
}

/// One stored question whose card the queue refuses does not keep the next one from its card.
#[test]
fn a_question_whose_card_is_refused_holds_back_no_other() {
    let (home, _, _) = stored_questions(&[("ask-refused", "no session id"), ("ask-next", "core")]);
    let core = Sessions::open(&home).unwrap();
    assert_eq!(questions_shown(&core), ["ask-next"]);
    done(core, home);
}

/// The request that asks the owner `text` on `task`.
fn asks(home: &Path, task: &str, text: &str) -> crate::ledger::TaskAsk {
    crate::ledger::TaskAsk {
        operation: "ask".into(),
        id: Some(task.into()),
        text: text.into(),
        accept: vec![],
        project: Some(home.into()),
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    }
}

/// A question is stored first and shown under a later lock. When the user answered it in between and another thread
/// asked and showed the next one, the late card does not replace that one. Nor does a question that keeps an open one.
#[test]
fn a_question_shown_late_replaces_no_newer_one() {
    let (home, core, id, task) = seated("unattended");
    let ledger = crate::ledger::Ledger::open(&home);
    let mut who = crate::policy::run::who(&home, None);
    who.session = Some(id.clone());
    let registry = Mutex::new(core);
    let ask = |text: &str, keep_open: bool| {
        let ask = asks(&home, &task, text);
        crate::ledger::item_ops::store_ask(&registry, &ledger, &who, &ask, keep_open, 2)
    };
    let open = || ledger.list().unwrap().remove(0).ask;
    std::thread::scope(|s| {
        let mut sessions = registry.lock().unwrap();
        let late = s.spawn(|| ask("Which port?", false));
        let stored = &mut || open().is_some();
        crate::sessions::tests::wait_for("the first question is stored", stored);
        let next = crate::ledger::Ask::new("ask-b", "Which host?", vec![], id.clone(), 2).unwrap();
        let now = ledger
            .change_task_with_wakes(&task, |t, _| {
                t.ask = None;
                t.set_ask(next.clone())?;
                Ok(true)
            })
            .unwrap();
        sessions.ask_item(&id, &now, &next).unwrap();
        drop(sessions);
        late.join().unwrap().unwrap();
    });
    let stays = |when: &str| {
        let cards = registry.lock().unwrap().queue.owner_items();
        assert_eq!(cards.len(), 1, "{when}");
        let Some(queue::OwnerAsk::ItemAsk { ask_id, .. }) = &cards[0].owner else {
            panic!("the question's card");
        };
        assert_eq!(ask_id, "ask-b", "{when}");
        assert_eq!(open().unwrap().id, "ask-b", "{when}");
    };
    stays("shown late");
    let kept = ask("Which path?", true).unwrap_err();
    assert!(kept.contains("open already"), "{kept}");
    stays("kept open");
    done(registry.into_inner().unwrap(), home);
}

/// The ledger is read again before a stored question is shown. When that read fails, the question still gets its card.
#[test]
fn a_question_is_shown_when_the_ledger_cannot_be_read_again() {
    let (home, core, id, task) = seated("unattended");
    let ledger = crate::ledger::Ledger::open(&home);
    let mut who = crate::policy::run::who(&home, None);
    who.session = Some(id);
    let registry = Mutex::new(core);
    let ask = asks(&home, &task, "Which port?");
    std::thread::scope(|s| {
        let sessions = registry.lock().unwrap();
        let store = || crate::ledger::item_ops::store_ask(&registry, &ledger, &who, &ask, false, 2);
        let late = s.spawn(store);
        let stored = &mut || ledger.list().unwrap()[0].ask.is_some();
        crate::sessions::tests::wait_for("the question is stored", stored);
        // Waits for the ledger's lock, so the thread's own change is over before the file breaks.
        ledger
            .change_task_with_wakes(&task, |_, _| Ok(false))
            .unwrap();
        std::fs::write(home.join("ledger.json"), "not JSON").unwrap();
        drop(sessions);
        assert_eq!(late.join().unwrap().map(|_| ()), Ok(()));
    });
    assert_eq!(registry.lock().unwrap().queue.owner_items().len(), 1);
    done(registry.into_inner().unwrap(), home);
}

/// MF-4: a pending replacement is stored on the item, so a core that restarts still follows it up: with no exit
/// proof past `STOP_PROOF_MS` the item reads `needs_you` (stop_unknown) and the record goes; an item the owner holds
/// gets no replacement and no ask.
#[test]
fn policy_mf4_a_stored_pending_replacement_is_followed_up_after_a_restart() {
    for owner in [false, true] {
        let (home, core, _, task) = seated("unattended");
        let ledger = crate::ledger::Ledger::open(&home);
        let pending = crate::policy::PendingReplace {
            old: "gone-session".into(),
            name: "Builder".into(),
            kind: None,
            proc_id: None,
            at: 1,
        };
        ledger
            .change_task_with_wakes(&task, |t, _| {
                t.replacing = Some(pending.clone());
                if owner {
                    t.custody.holder = CustodyHolder::Owner;
                }
                Ok(true)
            })
            .unwrap();
        let read = || {
            ledger
                .list()
                .unwrap()
                .into_iter()
                .find(|t| t.id == task)
                .unwrap()
        };
        assert_eq!(read().replacing, Some(pending.clone()), "stored");
        let registry = std::sync::Mutex::new(core);
        // A clock just past the proof wait (and far before the seat's own activity: nothing else fires).
        crate::policy::run::pass(&registry, &home, 1 + 2 * 60_000);
        let now = read();
        assert_eq!(now.replacing, None, "followed up once");
        match owner {
            false => assert!(now.ask.unwrap().text.contains("stop_unknown")),
            true => assert!(now.ask.is_none(), "the owner holds it"),
        }
        done(registry.into_inner().unwrap(), home);
    }
}

const MIN: u64 = 60_000;
const PUBLISH: &str = "npm publish --otp 123456 ./secret-dir";
const REFUSED: &str = "This outward action was refused because nobody answered within 10 minutes. It is still not \
     allowed. Do not try it another way. Go on with other work; the owner can allow it when you ask again later.";

/// The session's permission hook asks for one tool call and is held as the server holds it. False: it was not held.
fn ask(core: &mut Sessions, id: &str, event: &str, call: (&str, serde_json::Value)) -> bool {
    core.handle(crate::api::Request::Session(crate::api::SessionReq::Hook {
        id: id.into(),
        event: "PermissionRequest".into(),
        payload: serde_json::json!({
            "tool_name": call.0,
            "tool_input": call.1,
            "nunchiro_event_id": event,
            "nunchiro_hold": true,
        }),
    }))
    .unwrap();
    let now = queue::now_ms();
    core.queue.begin_hook(event, now) && core.queue.hold_hook_for(Some(id), event, now)
}
fn bash(command: &str) -> (&'static str, serde_json::Value) {
    ("Bash", serde_json::json!({ "command": command }))
}
/// `ask` for a shell command, with a window connected.
fn asked(core: &mut Sessions, id: &str, event: &str, command: &str) -> queue::Decision {
    core.queue.connect(queue::now_ms());
    assert!(ask(core, id, event, bash(command)));
    let mut items = core.queue.items_of(id);
    items.retain(|i| i.hook_event_id.as_deref() == Some(event));
    items.remove(0)
}
fn room(home: &Path) -> Vec<String> {
    let lines = crate::room::Log::open(home, home).read().unwrap();
    assert!(lines.iter().all(|m| m.to == crate::room::PERSON));
    lines.into_iter().map(|m| m.body).collect()
}
fn custody(home: &Path, task: &str, holder: CustodyHolder) {
    crate::ledger::Ledger::open(home)
        .change_task_with_wakes(task, |t, _| {
            t.custody.holder = holder;
            Ok(true)
        })
        .unwrap();
}

#[test]
fn lead_continues_after_unanswered_outward() {
    let (home, mut core, id) = lead("unattended");
    let item = asked(&mut core, &id, "ev", PUBLISH);
    core.unattended_denies(item.observed_at + 10 * MIN - 1);
    assert!(core.queue.hook_response("ev").is_none(), "before the wait");
    assert!(room(&home).is_empty());
    let raised = core.unattended_denies(item.observed_at + 10 * MIN);
    assert!(raised.is_empty(), "no item is held up: {raised:?}");
    let answer = core.queue.hook_response("ev").expect("refused");
    let decision = &answer["hookSpecificOutput"]["decision"];
    assert_eq!(
        *decision,
        serde_json::json!({"behavior": "deny", "message": REFUSED}),
        "no interrupt: the turn goes on"
    );
    assert_eq!(room(&home), ["Timed out without approval: Publish, npm."]);
    assert!(core.queue.items_of(&id).is_empty());
    done(core, home);
}

#[test]
fn the_refusal_names_the_wait_of_the_place() {
    let (home, mut core, id) = lead("unattended");
    crate::ledger::Ledger::open(&home)
        .set_rule(&home, |p| {
            p.deny_after_min = Some(15);
            Ok(())
        })
        .unwrap();
    let item = asked(&mut core, &id, "ev", PUBLISH);
    core.unattended_denies(item.observed_at + 14 * MIN);
    assert!(core.queue.hook_response("ev").is_none());
    core.unattended_denies(item.observed_at + 15 * MIN);
    let answer = core.queue.hook_response("ev").expect("refused");
    let text = answer["hookSpecificOutput"]["decision"]["message"].to_string();
    assert!(text.contains("within 15 minutes"), "{text}");
    done(core, home);
}

#[test]
fn outward_refused_only_through_its_live_channel() {
    let (home, mut core, id) = lead("unattended");
    // Its hook has returned: the prompt is only on the agent's screen.
    let gone = asked(&mut core, &id, "ev", PUBLISH);
    core.queue.end_hook("ev");
    core.unattended_denies(gone.observed_at + 11 * MIN);
    assert_eq!(core.queue.items_of(&id).len(), 1);
    core.queue.remove(&gone.id).unwrap();
    // An ACP request with no client behind it.
    core.queue
        .acp_ask(&id, queue::Kind::Permission, PUBLISH.into())
        .unwrap();
    core.unattended_denies(queue::now_ms() + 11 * MIN);
    assert_eq!(core.queue.items_of(&id).len(), 1);
    assert!(room(&home).is_empty(), "nothing was refused");
    done(core, home);
}

#[test]
fn outward_line_holds_no_arguments() {
    let mail = serde_json::json!({"to": "someone@example.org", "body": "hunter2"});
    let cases = [
        (bash(PUBLISH), "Publish, npm"),
        (
            bash("cd hunter2 && gh release create hunter2 --notes hunter2"),
            "Publish, gh",
        ),
        (
            bash("gh release list --limit 3 && gh repo view wren/lark --json visibility"),
            "Publish, gh",
        ),
        // A program that is not on the list, and a command that cannot be read word by word: the kind only.
        (bash("./hunter2 publish"), "Publish"),
        (bash("npm publish \"$(cat hunter2)\""), "Publish"),
        (bash("npm publish '16 << 20'"), "Publish"),
        (
            ("mcp__claude_ai_Gmail__send_message", mail),
            "Send mail, claude_ai_Gmail",
        ),
    ];
    for (call, said) in cases {
        let (home, mut core, id) = lead("unattended");
        core.queue.connect(queue::now_ms());
        assert!(ask(&mut core, &id, "ev", call));
        core.unattended_denies(queue::now_ms() + 11 * MIN);
        assert_eq!(
            room(&home),
            [format!("Timed out without approval: {said}.")]
        );
        done(core, home);
    }
}

#[test]
fn no_room_line_no_refusal() {
    let (home, mut core, id) = lead("unattended");
    let dir = crate::room::Log::open(&home, &home).dir().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let line = "x".repeat(1023) + "\n";
    let full = line.repeat(crate::room::LOG_MAX_BYTES as usize / line.len());
    std::fs::write(dir.join("log.jsonl"), full).unwrap();
    let item = asked(&mut core, &id, "ev", PUBLISH);
    core.unattended_denies(item.observed_at + 11 * MIN);
    assert!(core.queue.hook_response("ev").is_none(), "a full Room");
    assert_eq!(core.queue.items_of(&id).len(), 1);
    std::fs::remove_file(dir.join("log.jsonl")).unwrap();
    core.unattended_denies(item.observed_at + 12 * MIN);
    assert!(core.queue.hook_response("ev").is_some(), "tried again");
    assert_eq!(room(&home).len(), 1);
    done(core, home);
}

#[test]
fn refusal_and_allow_at_the_same_moment_have_one_winner() {
    let (home, core, id) = lead("unattended");
    let core = std::sync::Mutex::new(core);
    let mut refused = 0;
    for n in 0..20 {
        let event = format!("ev{n}");
        let item = asked(&mut core.lock().unwrap(), &id, &event, PUBLISH);
        let start = std::sync::Barrier::new(2);
        let allowed = std::thread::scope(|s| {
            let press = s.spawn(|| {
                start.wait();
                let mut core = core.lock().unwrap();
                core.answer(&item.id, queue::Answer::AllowOnce, true)
                    .is_ok()
            });
            start.wait();
            core.lock()
                .unwrap()
                .unattended_denies(item.observed_at + 10 * MIN);
            press.join().unwrap()
        });
        let answer = core.lock().unwrap().queue.hook_response(&event).unwrap();
        let behavior = &answer["hookSpecificOutput"]["decision"]["behavior"];
        assert_eq!(behavior, if allowed { "allow" } else { "deny" });
        refused += usize::from(!allowed);
        assert_eq!(room(&home).len(), refused, "a line for each refusal only");
    }
    // Both orders, whatever the threads did.
    let mut core = core.into_inner().unwrap();
    let item = asked(&mut core, &id, "first", PUBLISH);
    core.unattended_denies(item.observed_at + 10 * MIN);
    assert!(
        core.answer(&item.id, queue::Answer::AllowOnce, true)
            .is_err()
    );
    let item = asked(&mut core, &id, "last", PUBLISH);
    core.answer(&item.id, queue::Answer::AllowOnce, true)
        .unwrap();
    core.unattended_denies(item.observed_at + 10 * MIN);
    assert_eq!(room(&home).len(), refused + 1);
    done(core, home);
}

#[test]
fn without_a_window_the_claude_hold_stays_for_a_covered_request_only() {
    let cases = [
        ("unattended", AgentKind::Claude, PUBLISH, true),
        ("unattended", AgentKind::Claude, "rm -r build", false),
        ("unattended", AgentKind::Codex, PUBLISH, false),
        ("interactive", AgentKind::Claude, PUBLISH, false),
        ("classic", AgentKind::Claude, PUBLISH, false),
    ];
    for (profile, kind, command, stays) in cases {
        let what = format!("{profile} {kind:?} {command}");
        let (home, mut core, id) = lead(profile);
        core.entries.get_mut(&id).unwrap().meta.kind = kind;
        // The window goes while the hook waits.
        core.queue.connect(queue::now_ms());
        assert!(ask(&mut core, &id, "with", bash(command)), "{what}");
        core.queue.client_until = 0;
        let now = queue::now_ms();
        assert_eq!(core.queue.hook_waits("with", now), stays, "{what}");
        core.unattended_denies(now + 9 * MIN);
        let later = now + 9 * MIN;
        assert_eq!(core.queue.hook_waits("with", later), stays, "{what}");
        core.queue.end_hook("with");
        // No window at all.
        assert_eq!(ask(&mut core, &id, "none", bash(command)), stays, "{what}");
        if stays {
            core.unattended_denies(now + 11 * MIN);
            assert!(core.queue.hook_response("none").is_some(), "{what}");
        }
        done(core, home);
    }
}

#[test]
fn a_task_that_the_owner_took_is_left_alone() {
    let (home, mut core, id, task) = seated("unattended");
    let item = asked(&mut core, &id, "ev", PUBLISH);
    core.queue.client_until = 0;
    assert!(core.queue.hook_waits("ev", queue::now_ms()));
    custody(&home, &task, CustodyHolder::Owner);
    core.unattended_denies(item.observed_at + 11 * MIN);
    assert!(core.queue.hook_response("ev").is_none());
    assert!(room(&home).is_empty());
    assert!(!core.queue.hook_waits("ev", queue::now_ms()), "as today");
    custody(&home, &task, CustodyHolder::default());
    core.unattended_denies(item.observed_at + 12 * MIN);
    assert!(core.queue.hook_response("ev").is_some());
    let tasks = crate::ledger::Ledger::open(&home).list().unwrap();
    assert!(tasks.iter().all(|t| t.ask.is_none()), "no needs_you");
    done(core, home);
}

#[test]
fn the_same_request_again_starts_its_own_wait() {
    let (home, mut core, id) = lead("unattended");
    let first = asked(&mut core, &id, "one", PUBLISH);
    let at = first.observed_at + 10 * MIN;
    core.unattended_denies(at);
    assert!(core.queue.hook_response("one").is_some());
    let again = asked(&mut core, &id, "two", PUBLISH);
    assert_ne!(first.id, again.id);
    core.unattended_denies(again.observed_at + 10 * MIN - 1);
    assert!(core.queue.hook_response("two").is_none());
    core.unattended_denies(again.observed_at + 10 * MIN);
    assert!(core.queue.hook_response("two").is_some());
    assert_eq!(room(&home).len(), 2, "a line for each refusal");
    done(core, home);
}

#[test]
fn other_profiles_unchanged() {
    for profile in ["interactive", "classic"] {
        let (home, mut core, id) = lead(profile);
        let item = asked(&mut core, &id, "ev", PUBLISH);
        core.unattended_denies(item.observed_at + 600 * MIN);
        assert_eq!(core.queue.items_of(&id).len(), 1, "{profile}");
        assert!(room(&home).is_empty());
        done(core, home);
    }
    // In the unattended profile an ordinary tool prompt keeps its own text and raises its item.
    let (home, mut core, id) = lead("unattended");
    let item = asked(&mut core, &id, "ev", "rm -r build");
    let raised = core.unattended_denies(item.observed_at + 10 * MIN);
    assert_eq!(raised, [(id, DENIED)]);
    let answer = core.queue.hook_response("ev").unwrap();
    assert_eq!(
        answer["hookSpecificOutput"]["decision"]["message"],
        crate::policy::gate::DENY_TEXT
    );
    assert!(room(&home).is_empty());
    done(core, home);
}

/// Eight unattended sessions, their requests held without a window as far as the core holds them, and the count held.
fn crowd() -> (PathBuf, Sessions, Vec<String>, usize) {
    let (home, mut core, id) = lead("unattended");
    let mut ids = vec![id];
    ids.extend((1..8).map(|_| seat(&mut core, &home, "unattended")));
    let held = ids
        .iter()
        .filter(|id| ask(&mut core, id, &format!("none-{id}"), bash(PUBLISH)))
        .count();
    (home, core, ids, held)
}
fn waiting(core: &Sessions, ids: &[String], event: &str) -> usize {
    let now = queue::now_ms();
    ids.iter()
        .filter(|id| core.queue.hook_waits(&format!("{event}-{id}"), now))
        .count()
}

#[test]
fn windowless_holds_leave_places_for_others() {
    let (home, mut core, ids, held) = crowd();
    // Another profile, with its window open.
    let place = home.join("other");
    std::fs::create_dir_all(&place).unwrap();
    let other = seat(&mut core, &place, "interactive");
    core.entries.get_mut(&other).unwrap().meta.kind = AgentKind::Codex;
    core.queue.connect(queue::now_ms());
    let got = ask(&mut core, &other, "other", bash(PUBLISH));
    assert_eq!(
        (held, got),
        (4, true),
        "held without a window, and the other"
    );
    core.queue.end_hook("other");
    for id in &ids {
        core.queue.end_hook(&format!("none-{id}"));
    }
    // With a window all places are open to them; when it goes, only the part for windowless holds stays.
    for id in &ids {
        asked(&mut core, id, &format!("with-{id}"), PUBLISH);
    }
    core.unattended_denies(queue::now_ms());
    core.queue.connect(queue::now_ms());
    assert_eq!(waiting(&core, &ids, "with"), 8);
    core.queue.client_until = 0;
    assert_eq!(waiting(&core, &ids, "with"), 4);
    // A refused request gives its place back at once.
    core.unattended_denies(queue::now_ms() + 11 * MIN);
    assert!(ask(&mut core, &ids[0], "next", bash(PUBLISH)));
    done(core, home);
}

/// `lead`, in a place whose `deny_after_min` is 15.
fn timed(profile: &str, auto: bool) -> (PathBuf, Sessions, String) {
    let made = lead(profile);
    crate::ledger::Ledger::open(&made.0)
        .set_rule(&made.0, |p| {
            (p.deny_after_min, p.auto) = (Some(15), auto);
            Ok(())
        })
        .unwrap();
    made
}

#[test]
fn a_value_refuses_in_an_interactive_place() {
    for profile in ["interactive", "classic"] {
        let (home, mut core, id) = timed(profile, true);
        let item = asked(&mut core, &id, "ev", "rm -r build");
        core.unattended_denies(item.observed_at + 15 * MIN - 1);
        assert!(core.queue.hook_response("ev").is_none(), "{profile}");
        let raised = core.unattended_denies(item.observed_at + 15 * MIN);
        assert_eq!(raised, [(id, DENIED)], "{profile}");
        let answer = core.queue.hook_response("ev").expect("refused");
        let decision = &answer["hookSpecificOutput"]["decision"];
        assert_eq!(decision["behavior"], "deny", "{profile}");
        assert_eq!(decision["message"], crate::policy::gate::DENY_TEXT);
        done(core, home);
    }
}

#[test]
fn a_value_refuses_an_outward_request_in_an_interactive_place() {
    let (home, mut core, id) = timed("interactive", true);
    // No window is open: the hook waits on, as in an unattended place.
    assert!(ask(&mut core, &id, "ev", bash(PUBLISH)), "held");
    let asked_at = core.queue.items_of(&id).remove(0).observed_at;
    core.unattended_denies(asked_at + 15 * MIN - 1);
    assert!(core.queue.hook_response("ev").is_none(), "before the wait");
    core.unattended_denies(asked_at + 15 * MIN);
    let answer = core.queue.hook_response("ev").expect("refused");
    let decision = &answer["hookSpecificOutput"]["decision"];
    assert_eq!(decision["behavior"], "deny");
    let text = decision["message"].to_string();
    assert!(text.contains("within 15 minutes"), "{text}");
    assert_eq!(room(&home), ["Timed out without approval: Publish, npm."]);
    done(core, home);
}

#[test]
fn without_a_value_an_interactive_place_never_refuses() {
    for command in ["rm -r build", PUBLISH] {
        let (home, mut core, id) = lead("interactive");
        let item = asked(&mut core, &id, "ev", command);
        let raised = core.unattended_denies(item.observed_at + 600 * MIN);
        assert!(raised.is_empty(), "{command}");
        assert_eq!(core.queue.items_of(&id).len(), 1, "{command}");
        done(core, home);
    }
}

#[test]
fn with_auto_advance_off_a_value_refuses_nothing() {
    for profile in ["interactive", "unattended"] {
        for command in ["rm -r build", PUBLISH] {
            let (home, mut core, id) = timed(profile, false);
            let item = asked(&mut core, &id, "ev", command);
            let raised = core.unattended_denies(item.observed_at + 600 * MIN);
            assert!(raised.is_empty(), "{profile} {command}");
            assert_eq!(core.queue.items_of(&id).len(), 1, "{profile} {command}");
            done(core, home);
        }
    }
}

#[test]
fn the_card_says_what_the_yes_does() {
    let (home, mut core, _) = lead("interactive");
    let ledger = crate::ledger::Ledger::open(&home);
    let file = crate::playbook::path(&home);
    let says = |mins: u32| {
        format!(
            "after {mins} min without an answer, a waiting permission or outward request of any session in this \
             project is refused, also in a session that you work in by hand; it is never allowed; this needs \
             auto_advance = true"
        )
    };
    // The longest value too: nothing of the sentence is cut from the card's line.
    for mins in [15, 1440] {
        crate::playbook::written(&home, &ledger.place(&home));
        let text = std::fs::read_to_string(&file).unwrap();
        let edit = format!("{text}\n[unattended]\ndeny_after_min = {mins}\n");
        std::fs::write(&file, edit).unwrap();
        core.playbook_check(&home).unwrap();
        let card = core.queue.owner_items().remove(0);
        assert!(card.text.contains(&says(mins)), "{}", card.text);
        let Some(queue::OwnerAsk::Playbook { cut, .. }) = card.owner else {
            panic!("the playbook card");
        };
        assert!(!cut, "{mins}");
    }
    let id = core.queue.owner_items().remove(0).id;
    core.answer(&id, queue::Answer::AllowOnce, true).unwrap();
    let now = ledger.place(&home);
    assert_eq!(crate::policy::deny_after_ms(&now), Some(1440 * MIN));
    // A yes that only turns auto-advance on starts the stored value: that card says it too. Another change does not.
    let off = crate::ledger::Place {
        auto: false,
        ..now.clone()
    };
    let other = crate::ledger::Place {
        small_fixes: !now.small_fixes,
        ..now.clone()
    };
    assert!(crate::playbook::changes(&off, &now).0.contains(&says(1440)));
    assert_eq!(crate::playbook::change_list(&now, &other).len(), 1);
    done(core, home);
}

#[test]
fn a_task_taken_while_its_prompt_falls_due_is_left_alone() {
    let (home, mut core, id, task) = seated("unattended");
    let item = asked(&mut core, &id, "ev", "rm -r build");
    let ledger = crate::ledger::Ledger::open(&home);
    let (taking, taken) = std::sync::mpsc::channel();
    let (passed, pass) = std::sync::mpsc::channel();
    let seen = &mut core;
    std::thread::scope(|s| {
        s.spawn(move || {
            taken.recv().unwrap();
            seen.unattended_denies(item.observed_at + 10 * MIN);
            let _ = passed.send(());
        });
        // The take holds the ledger's lock while the pass reads the old holder and comes to its refusal.
        ledger
            .change_task_with_wakes(&task, |t, _| {
                taking.send(()).unwrap();
                let _ = pass.recv_timeout(std::time::Duration::from_secs(1));
                t.custody.holder = CustodyHolder::Owner;
                Ok(true)
            })
            .unwrap();
    });
    assert!(core.queue.hook_response("ev").is_none(), "refused");
    assert_eq!(core.queue.items_of(&id).len(), 1);
    done(core, home);
}

#[test]
fn a_card_from_before_a_change_of_the_rules_applies_nothing() {
    type Change = fn(&mut crate::ledger::Place);
    let changes: [(Change, &str); 2] = [
        (|p| p.auto = false, "auto_advance: false → true"),
        (|p| p.ask_merge = true, "task_work_ask: true → false"),
    ];
    for (change, shows) in changes {
        let (home, mut core, _) = timed("interactive", true);
        let ledger = crate::ledger::Ledger::open(&home);
        crate::playbook::written(&home, &ledger.place(&home));
        let file = crate::playbook::path(&home);
        let text = std::fs::read_to_string(&file).unwrap();
        let edit = text.replace("small_fixes = true", "small_fixes = false");
        assert_ne!(text, edit);
        std::fs::write(&file, edit).unwrap();
        core.playbook_check(&home).unwrap();
        let old = core.queue.owner_items().remove(0);
        assert!(!old.text.contains(shows), "{}", old.text);
        // The user changes a rule, and the file holds the card's bytes again.
        let rules = ledger
            .set_rule(&home, |p| {
                change(p);
                Ok(())
            })
            .unwrap();
        let refused = core
            .answer(&old.id, queue::Answer::AllowOnce, true)
            .unwrap_err();
        assert!(refused.contains("changed after this card"), "{refused}");
        assert_eq!(ledger.place(&home), rules, "nothing applied");
        let cards = core.queue.owner_items();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].text.contains(shows), "{}", cards[0].text);
        core.answer(&cards[0].id, queue::Answer::AllowOnce, true)
            .unwrap();
        assert!(!ledger.place(&home).small_fixes, "the new card applies");
        done(core, home);
    }
}

/// A ledger that does not read for a moment leaves neither an old rule nor the defaults in the playbook file: the next
/// list would offer them on a card.
#[test]
fn the_playbook_file_never_goes_back_when_the_ledger_does_not_read() {
    let (home, mut core, _) = timed("interactive", true);
    let ledger = crate::ledger::Ledger::open(&home);
    let file = crate::playbook::path(&home);
    crate::playbook::written(&home, &ledger.place(&home));
    let stored = ledger
        .set_rule(&home, |p| {
            p.ask_merge = true;
            Ok(())
        })
        .unwrap();
    let json = home.join("ledger.json");
    let good = std::fs::read(&json).unwrap();
    // The read after the rule was stored fails.
    std::fs::write(&json, "{").unwrap();
    crate::playbook::write_in_force(&home, &ledger, &stored);
    std::fs::write(&json, &good).unwrap();
    core.playbook_check(&home).unwrap();
    let cards = core.queue.owner_items();
    assert!(cards.is_empty(), "{:?}", cards[0].text);
    // A no to an edit: the card stays until the rules read again, and then the file is written back from them.
    let text = std::fs::read_to_string(&file).unwrap();
    let edit = text.replace("small_fixes = true", "small_fixes = false");
    assert_ne!(text, edit);
    std::fs::write(&file, &edit).unwrap();
    core.playbook_check(&home).unwrap();
    let card = core.queue.owner_items().remove(0).id;
    std::fs::write(&json, "{").unwrap();
    let no = core.answer(&card, queue::Answer::Deny, true);
    std::fs::write(&json, &good).unwrap();
    assert!(no.is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edit);
    core.answer(&card, queue::Answer::Deny, true).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    done(core, home);
}

/// The user's own judge may hold a character that no card may bring in: once it is not in force, the old card's text
/// fails that check, and the card must still end.
#[test]
fn an_old_card_whose_text_is_refused_now_can_still_be_answered() {
    let (home, mut core, _) = timed("interactive", true);
    let ledger = crate::ledger::Ledger::open(&home);
    let judge = |text: &str| {
        ledger
            .set_rule(&home, |p| {
                p.judge = Some(text.into());
                Ok(())
            })
            .unwrap()
    };
    crate::playbook::written(&home, &judge("make\u{200B} check"));
    let file = crate::playbook::path(&home);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("small_fixes = true", "small_fixes = false"),
    )
    .unwrap();
    core.playbook_check(&home).unwrap();
    let old = core.queue.owner_items().remove(0);
    let rules = judge("make test");
    let refused = core
        .answer(&old.id, queue::Answer::AllowOnce, true)
        .unwrap_err();
    assert!(refused.contains("changed after this card"), "{refused}");
    assert_eq!(ledger.place(&home), rules, "nothing applied");
    let cards = core.queue.owner_items();
    assert_eq!(cards.len(), 1);
    assert_ne!(cards[0].id, old.id, "the old card went");
    // The new one shows a file that cannot be used: its answer writes the file back from the rules in force.
    core.answer(&cards[0].id, queue::Answer::AllowOnce, true)
        .unwrap();
    assert!(core.queue.owner_items().is_empty());
    assert_eq!(ledger.place(&home), rules);
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("make test")
    );
    done(core, home);
}

const KERNEL: &str = crate::liveness::shadow::FEATURE;

#[test]
fn a_kernel_that_is_switched_off_ends_the_windowless_holds() {
    let (home, mut core, ids, _) = crowd();
    assert!(waiting(&core, &ids, "none") > 0);
    core.settings
        .features
        .insert(KERNEL.into(), serde_json::json!("off"));
    let registry = Mutex::new(core);
    crate::policy::refuse_due(&registry, &home, queue::now_ms());
    let core = registry.into_inner().unwrap();
    assert_eq!(waiting(&core, &ids, "none"), 0);
    assert!(room(&home).is_empty(), "nothing was refused");
    done(core, home);
}

/// Plans, questions, sign-ins, owner cards and the work of an owner who took the task stay, however long they wait.
#[test]
fn the_timer_leaves_what_is_the_owners() {
    for mode in ["live", "shadow"] {
        let (home, mut core, id, task) = seated("unattended");
        let kernel = serde_json::json!(mode);
        core.settings.features.insert(KERNEL.into(), kernel);
        let place = crate::ledger::Ledger::open(&home).place(&home);
        crate::playbook::written(&home, &place);
        let file = crate::playbook::path(&home);
        let text = std::fs::read_to_string(&file).unwrap();
        let edit = text.replace("small_fixes = true", "small_fixes = false");
        assert_ne!(text, edit);
        std::fs::write(&file, edit).unwrap();
        core.playbook_check(&home).unwrap();
        let plan = serde_json::json!({ "plan": "Delete the old parser" });
        let question = serde_json::json!({ "questions": [{ "question": "Which port?" }] });
        for (event, call) in [
            ("plan", ("ExitPlanMode", plan)),
            ("question", ("AskUserQuestion", question)),
        ] {
            let other = seat(&mut core, &home, "unattended");
            core.queue.connect(queue::now_ms());
            ask(&mut core, &other, event, call);
            assert_eq!(core.queue.items_of(&other).len(), 1, "{event}");
        }
        let other = seat(&mut core, &home, "unattended");
        let sign_in = "Sign in to continue".into();
        core.queue
            .acp_ask(&other, queue::Kind::Permission, sign_in)
            .unwrap();
        // The last one is a request that the rule does refuse, but the owner took its task.
        asked(&mut core, &id, "taken", "rm -r build");
        custody(&home, &task, CustodyHolder::Owner);
        let before = core.queue.items().len();
        assert_eq!(core.queue.owner_items().len(), 1);
        let registry = Mutex::new(core);
        let late = queue::now_ms() + 600 * MIN;
        crate::policy::refuse_due(&registry, &home, late);
        let core = registry.into_inner().unwrap();
        assert_eq!(core.queue.items().len(), before, "{mode}");
        assert_eq!(core.queue.owner_items().len(), 1, "{mode}");
        done(core, home);
    }
}

#[test]
fn two_passes_at_once_refuse_a_card_once() {
    let (home, mut core, id) = lead("unattended");
    let due = asked(&mut core, &id, "ev", PUBLISH).observed_at + 10 * MIN;
    let registry = Mutex::new(core);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| crate::policy::refuse_due(&registry, &home, due));
        }
    });
    assert_eq!(room(&home), ["Timed out without approval: Publish, npm."]);
    done(registry.into_inner().unwrap(), home);
}

#[test]
fn a_stop_of_the_core_ends_its_watch_threads() {
    let (home, core, _) = lead("unattended");
    let registry = std::sync::Arc::new(Mutex::new(core));
    let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    crate::liveness::live::spawn(registry.clone(), home.clone(), stopping.clone()).unwrap();
    assert!(std::sync::Arc::strong_count(&registry) > 2);
    stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    crate::sessions::tests::wait_for("every thread let the registry go", &mut || {
        std::sync::Arc::strong_count(&registry) == 1
    });
    let core = std::sync::Arc::into_inner(registry).unwrap();
    done(core.into_inner().unwrap(), home);
}

const GIT_LOG: &str = "NUNCHIRO_TEST_GIT_LOG";
/// Runs the test `child` of this file with a `git` first in PATH that notes each start and does `then`.
/// PATH is the whole process's, so the child is a run of this test binary of its own.
fn with_git(child: &str, then: &str) {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ns-git-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    let git = dir.join("git");
    let script = format!("#!/bin/sh\necho >>\"${GIT_LOG}\"\n{then}\n");
    std::fs::write(&git, script).unwrap();
    std::fs::set_permissions(&git, PermissionsExt::from_mode(0o755)).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("sessions::unattended::tests::{child}")])
        .args(["--nocapture", "--test-threads=1"])
        .env(GIT_LOG, dir.join("log"))
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("NUNCHIRO_ADVANCE_EVERY_MS", "500")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
    let text = String::from_utf8_lossy(&out.stdout);
    let ran = out.status.success() && text.contains("1 passed");
    assert!(ran, "{text}{}", String::from_utf8_lossy(&out.stderr));
}
/// A tool permission request held by its hook, which has waited for 11 minutes.
fn overdue(core: &mut Sessions, id: &str, event: &str) {
    let now = queue::now_ms();
    let payload = serde_json::json!({
        "tool_name": "Bash",
        "tool_input": { "command": "rm -r build" },
        "nunchiro_event_id": event,
    });
    core.queue
        .observe(id, "PermissionRequest", &payload, "hook", now - 11 * MIN)
        .unwrap();
    core.queue.connect(now);
    assert!(core.queue.begin_hook(event, now) && core.queue.hold_hook_for(Some(id), event, now));
}

#[test]
fn a_card_is_refused_in_time_while_git_is_slow() {
    with_git("slow_git_child", "/bin/sleep 2; exit 1");
}
/// One read of each of the 20 items takes 40 s: a refusal behind them misses the 10 s of `wait_for`. Each item has a
/// folder of its own, so a pass that reads the same folder once saves nothing here.
#[test]
fn slow_git_child() {
    if std::env::var_os(GIT_LOG).is_none() {
        return;
    }
    let (home, mut core, id, _) = seated("unattended");
    let ledger = crate::ledger::Ledger::open(&home);
    for n in 0..20 {
        let (title, tree) = (format!("open {n}"), home.join(format!("tree-{n}")));
        std::fs::create_dir(&tree).unwrap();
        let (task, _) = ledger.make(&home, None, &title, &[], false, 1).unwrap();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.worktrees = vec![tree.clone()];
                Ok(true)
            })
            .unwrap();
    }
    overdue(&mut core, &id, "ev");
    let registry = std::sync::Arc::new(Mutex::new(core));
    let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _watch =
        crate::liveness::live::spawn(registry.clone(), home.clone(), stopping.clone()).unwrap();
    let mut answer = None;
    crate::sessions::tests::wait_for("the card is refused", &mut || {
        answer = registry.lock().unwrap().queue.hook_response("ev");
        answer.is_some()
    });
    let decision = &answer.unwrap()["hookSpecificOutput"]["decision"];
    assert_eq!(decision["message"], crate::policy::gate::DENY_TEXT);
    stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = registry.lock().unwrap().handle(crate::api::Request::Stop);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn the_git_starts_of_a_pass_grow_with_the_items() {
    with_git("git_starts_child", "exec /usr/bin/git \"$@\"");
}
#[test]
fn git_starts_child() {
    let Some(log) = std::env::var_os(GIT_LOG) else {
        return;
    };
    let starts = || std::fs::read_to_string(&log).map_or(0, |l| l.lines().count());
    // One watch pass and one policy pass over `items` open items, each with a worktree that is one commit ahead.
    let pass = |items: u32| {
        let (home, core, _) = lead("unattended");
        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("/usr/bin/git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
        };
        git(&home, &["init", "-q"]);
        git(&home, &["commit", "--allow-empty", "-qm", "base"]);
        let ledger = crate::ledger::Ledger::open(&home);
        ledger
            .set_rule(&home, |p| {
                (p.way, p.judge) = ("auto".into(), Some("true".into()));
                Ok(())
            })
            .unwrap();
        for n in 0..items {
            let (title, tree) = (format!("open {n}"), home.join(format!("tree-{n}")));
            git(
                &home,
                &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()],
            );
            std::fs::write(tree.join("code"), "one\n").unwrap();
            git(&tree, &["add", "code"]);
            git(&tree, &["commit", "-qm", "change"]);
            let (task, _) = ledger.make(&home, None, &title, &[], false, 1).unwrap();
            let seat: crate::ledger::Seat = serde_json::from_value(serde_json::json!({
                "session": format!("gone-{n}"), "name": "Builder", "role": "builder", "writes": true, "at": 1
            }))
            .unwrap();
            ledger
                .change_task_with_wakes(&task.id, |t, _| {
                    (t.worktrees, t.seats) = (vec![tree.clone()], vec![seat.clone()]);
                    Ok(true)
                })
                .unwrap();
        }
        let registry = Mutex::new(core);
        let (before, now) = (starts(), queue::now_ms());
        let live = crate::liveness::shadow::Mode::Live;
        crate::liveness::live::pass_in_mode(&registry, &home, live, now);
        crate::policy::run::pass_in_mode(&registry, &home, live, now);
        let started = starts() - before;
        done(registry.into_inner().unwrap(), home);
        started
    };
    let (four, eight) = (pass(4), pass(8));
    assert!(four > 0 && eight <= 2 * four, "{four}, then {eight}");
}

#[test]
fn a_refusal_starts_no_git() {
    with_git("refusal_without_git_child", "exit 1");
}
#[test]
fn refusal_without_git_child() {
    let Some(log) = std::env::var_os(GIT_LOG) else {
        return;
    };
    let starts = || std::fs::read_to_string(&log).map_or(0, |l| l.lines().count());
    let (home, mut core, id, task) = seated("unattended");
    // A task with a review: a reply about it would read the revision of its files.
    let ledger = crate::ledger::Ledger::open(&home);
    let review: crate::ledger::Review = serde_json::from_value(serde_json::json!({
        "revision": "r1", "pass": false, "by": "r", "name": "Reviewer", "at": 3
    }))
    .unwrap();
    let reviewed = ledger
        .change_task_with_wakes(&task, |t, _| {
            (t.worktrees, t.review) = (vec![home.clone()], Some(review.clone()));
            Ok(true)
        })
        .unwrap();
    overdue(&mut core, &id, "ev");
    let registry = Mutex::new(core);
    let before = starts();
    crate::policy::refuse_due(&registry, &home, queue::now_ms());
    assert_eq!(starts(), before, "the refusal started git");
    assert!(ledger.of_seat(&id).unwrap().ask.is_some(), "needs_you");
    crate::ledger::revision_of(&reviewed);
    assert!(starts() > before, "the log sees a start");
    let mut core = registry.into_inner().unwrap();
    assert!(core.queue.hook_response("ev").is_some(), "refused");
    done(core, home);
}

#[test]
fn the_shadow_kernel_refuses_too() {
    let (home, mut core, id) = lead("unattended");
    let shadow = serde_json::json!("shadow");
    core.settings.features.insert(KERNEL.into(), shadow);
    assert!(ask(&mut core, &id, "ev", bash(PUBLISH)), "held");
    let registry = Mutex::new(core);
    let late = queue::now_ms() + 11 * MIN;
    crate::policy::refuse_due(&registry, &home, late);
    let mut core = registry.into_inner().unwrap();
    assert!(core.queue.hook_response("ev").is_some(), "refused");
    assert_eq!(room(&home).len(), 1);
    done(core, home);
}

#[test]
fn no_name_of_a_session_is_in_the_room_line() {
    let (home, mut core, id, task) = seated("unattended");
    let other = seat(&mut core, &home, "unattended");
    let made = &mut core.entries.get_mut(&id).unwrap().meta;
    (made.label, made.auto_label) = ("hunter2".into(), true);
    for (n, id) in [&id, &other].into_iter().enumerate() {
        let item = asked(&mut core, id, &format!("ev{n}"), PUBLISH);
        core.unattended_denies(item.observed_at + 10 * MIN);
    }
    let line = "Timed out without approval: Publish, npm.";
    assert_eq!(room(&home), [format!("{line} Task {task}."), line.into()]);
    let log = crate::room::Log::open(&home, &home).dir().join("log.jsonl");
    let stored = std::fs::read_to_string(log).unwrap();
    assert!(!stored.contains("hunter2") && !stored.contains("Lead"));
    done(core, home);
}

#[test]
fn eight_requests_with_a_window_fit_beside_four_without() {
    let (home, mut core, ids, held) = crowd();
    assert_eq!(held, 4);
    let (first, late): (Vec<String>, Vec<String>) = ids.into_iter().partition(|id| {
        core.queue
            .hook_waits(&format!("none-{id}"), queue::now_ms())
    });
    let place = home.join("other");
    std::fs::create_dir_all(&place).unwrap();
    let mut others = late.clone();
    others.extend((0..5).map(|_| seat(&mut core, &place, "interactive")));
    // The window comes back: four of the same profile, then four of another one, and one too many.
    let got: Vec<bool> = others
        .iter()
        .map(|id| {
            core.queue.connect(queue::now_ms());
            ask(&mut core, id, &format!("with-{id}"), bash(PUBLISH))
        })
        .collect();
    assert_eq!(got, [true, true, true, true, true, true, true, true, false]);
    // A pass changes no hold's count: when the window goes again, the first four are the ones that stay.
    core.unattended_denies(queue::now_ms());
    core.queue.client_until = 0;
    assert_eq!(waiting(&core, &first, "none"), 4);
    assert_eq!(waiting(&core, &others, "with"), 0);
    done(core, home);
}

#[test]
fn holds_that_lost_their_mark_make_no_place_for_a_thirteenth() {
    let (home, mut core, ids, held) = crowd();
    assert_eq!(held, 4);
    let place = |name: &str| {
        let place = home.join(name);
        std::fs::create_dir_all(&place).unwrap();
        place
    };
    let other = place("other");
    let others: Vec<String> = (0..8)
        .map(|_| seat(&mut core, &other, "interactive"))
        .collect();
    for id in &others {
        asked(&mut core, id, &format!("with-{id}"), PUBLISH);
    }
    let twelve = |core: &mut Sessions| {
        core.queue.connect(queue::now_ms());
        (waiting(core, &ids, "none"), waiting(core, &others, "with"))
    };
    assert_eq!(twelve(&mut core), (4, 8));
    // The owner changes the first project's profile, so a pass takes the mark from its four holds.
    crate::ledger::Ledger::open(&home)
        .set_rule(&home, |p| {
            p.profile = Some("interactive".into());
            Ok(())
        })
        .unwrap();
    core.unattended_denies(queue::now_ms());
    let new = seat(&mut core, &place("new"), "unattended");
    core.queue.connect(queue::now_ms());
    assert!(!ask(&mut core, &new, "new", bash(PUBLISH)), "a 13th hold");
    assert_eq!(twelve(&mut core), (4, 8), "the others stay");
    done(core, home);
}
