//! The skills of a role on the whole way of a seat: each test looks at what the agent received.
use super::*;

/// Runs `act` with the core behind its lock, as the window's and the ledger's requests have it.
fn locked<T>(f: &mut Flood, act: impl FnOnce(&std::sync::Mutex<Sessions>) -> T) -> T {
    let elsewhere = scratch("rb-elsewhere");
    let core = std::mem::replace(&mut f.core, Sessions::open(&elsewhere).unwrap());
    let core = std::sync::Mutex::new(core);
    let out = act(&core);
    f.core = core.into_inner().unwrap();
    let _ = fs::remove_dir_all(&*elsewhere);
    out
}
fn received(f: &Flood) -> String {
    String::from_utf8(got(f)).unwrap()
}
fn role_like_builder(home: &Path, name: &str) -> crate::roles::Role {
    crate::roles::Role {
        id: None,
        name: name.into(),
        skills: RoleSkills::default(),
        ..crate::roles::Roles::open(home).get("builder").unwrap()
    }
}

/// A first message that opens with a Markdown heading, a `&` or a path is a message, not a command.
#[test]
fn a_first_message_with_a_heading_or_a_path_has_the_text() {
    for (n, words) in [
        "# Fix the parser\n\nIt drops the last line.",
        "& the last line too",
        "/tmp/out.log shows the fault",
    ]
    .into_iter()
    .enumerate()
    {
        for kind in [AgentKind::Codex, AgentKind::Claude] {
            let (mut f, text) = worker(&format!("rb-first-{n}-{kind:?}"), kind, true);
            owner_words(&mut f, words);
            goes(&mut f);
            let all = sent(&[&format!("{text}{words}")]);
            assert_eq!(received(&f).into_bytes(), all, "{kind:?} {words}");
        }
    }
}

#[test]
fn only_a_command_leaves_the_text_due() {
    let (f, _) = worker("rb-commands", AgentKind::Claude, true);
    let due = |words: &str| role_skills::due(&f.core, &f.id, true, words);
    for command in ["/status", "/compact keep the plan", " /clear", "!ls /tmp"] {
        assert!(!due(command), "{command}");
    }
    for words in [
        "![plan](plan.png) is wrong",
        "#1 is open",
        "& more",
        "/tmp/a.log",
        "//",
        "go on",
    ] {
        assert!(due(words), "{words}");
    }
}

/// The agent tells its conversation, as its hook does at a start, `/clear` and `/compact`.
fn conversation(f: &mut Flood, source: &str, conversation: &str) {
    let id = f.id.clone();
    let payload = serde_json::json!({"source": source, "session_id": conversation,
        "cwd": f.core.entries[&id].meta.cwd.display().to_string()});
    f.core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: id.clone(),
            event: "SessionStart".into(),
            payload,
        }))
        .unwrap();
    let now = f.core.entries[&id].meta.agent_session_id.as_deref();
    assert_eq!(now, Some(conversation), "the conversation is known");
}

/// `/clear` starts a new and empty conversation of the same seat; `/compact` goes on with the old one.
#[test]
fn a_cleared_conversation_gets_the_text_again_and_a_compacted_one_does_not() {
    let user = scratch("rb-clear-user");
    let _own = perm_canon_r2_tests::IsolatedHome::new(&user);
    let (mut f, text) = worker("rb-clear", AgentKind::Claude, true);
    let id = f.id.clone();
    f.core.entries.get_mut(&id).unwrap().meta.agent_session_id =
        Some("11111111-2222-4333-8444-000000000001".into());
    line(&mut f, "do the work");
    goes(&mut f);
    turn_over(&mut f);
    conversation(&mut f, "clear", "11111111-2222-4333-8444-000000000002");
    line(&mut f, "the next job");
    goes(&mut f);
    turn_over(&mut f);
    // The same hook once more, then a compaction with an id of its own.
    conversation(&mut f, "clear", "11111111-2222-4333-8444-000000000002");
    assert_eq!(f.core.due_text(&id), None);
    conversation(&mut f, "compact", "11111111-2222-4333-8444-000000000003");
    assert_eq!(f.core.due_text(&id), None);
    assert_eq!(
        received(&f).into_bytes(),
        sent(&[
            &format!("{text}do the work"),
            &format!("{text}the next job")
        ])
    );
}

/// Codex tells its first id only after the start: that is no new conversation. A later one is.
#[test]
fn a_new_codex_conversation_gets_the_text_again() {
    let (mut f, text) = worker("rb-codex-new", AgentKind::Codex, true);
    let id = f.id.clone();
    line(&mut f, "do the work");
    goes(&mut f);
    assert_eq!(f.core.due_text(&id), None);
    f.core.entries.get_mut(&id).unwrap().meta.agent_session_id = None;
    conversation(&mut f, "startup", "11111111-2222-4333-8444-000000000011");
    assert_eq!(f.core.due_text(&id), None, "the first id");
    conversation(&mut f, "resume", "11111111-2222-4333-8444-000000000012");
    assert_eq!(f.core.due_text(&id), None, "a resumed one");
    conversation(&mut f, "clear", "11111111-2222-4333-8444-000000000013");
    assert_eq!(f.core.due_text(&id), Some(text));
}

/// The copy is broken, and the role got another name (Settings: a new role, the old one removed).
#[test]
fn a_held_row_goes_after_a_repair_under_the_roles_new_name() {
    let (mut f, _) = worker("rb-renamed", AgentKind::Claude, true);
    let skills = lists(&f.home, "builder");
    let copy = f.home.join("role-skills").join(&skills.always[0].sha256);
    fs::write(copy.join("first/SKILL.md"), "tampered").unwrap();
    let held = line(&mut f, "words of the lead");
    f.core.flush_delivery().unwrap();
    assert!(
        wait_of(&mut f, &held)
            .unwrap()
            .contains("choose the skill again")
    );

    let roles = crate::roles::Roles::open(&f.home);
    roles.save(role_like_builder(&f.home, "Maker")).unwrap();
    roles.remove("builder").unwrap();
    f.core.settings.user_home = f.home.join("user");
    locked(&mut f, |core| {
        ask(core, "set", "maker", Some(skills), RoleSkills::default()).unwrap()
    });
    let repaired = fs::read_to_string(copy.join("first/SKILL.md")).unwrap();
    assert!(
        repaired.contains("body of first"),
        "the copy is whole again"
    );
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    let why = wait_of(&mut f, &held);
    assert_ne!(
        send_row(&f, &held).status,
        "queued",
        "it still waits: {why:?}"
    );
}

/// A brief that fits together with the text loses nothing.
#[test]
fn a_skill_changes_nothing_in_the_reviewers_brief() {
    let home = scratch("rb-brief");
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&home, None, "Card", &[], false, 1).unwrap();
    let rules = format!("{}LAST RULE", "Check one more thing.\n".repeat(2100)); // 45 KiB
    fs::create_dir_all(home.join("skills/orchestration")).unwrap();
    fs::write(home.join("skills/orchestration/review.md"), &rules).unwrap();
    let brief = || crate::ledger::compose_review_brief(&home, &task, None, "main", None, None);
    let before = brief();
    let text = crate::library::role_skills::tests::give(&home, "Reviewer");
    let after = brief();
    let _ = fs::remove_dir_all(&*home);
    assert!(before.contains("LAST RULE"));
    assert!(before.len() + text.len() + 16 < crate::delivery::SEND_LIMIT);
    assert_eq!(
        (after.len(), after.contains("LAST RULE")),
        (before.len(), true),
        "the skills are only {} bytes",
        text.len()
    );
}

/// What `agent start header-work --preset Designer --item <id>` asks of the core: a start with the label "header-work",
/// then `assign` with the name of the role. An `assign` with no name after it changes nothing.
#[test]
fn a_preset_worker_gets_no_text_of_another_role() {
    let (mut f, _) = worker("rb-preset", AgentKind::Claude, false);
    let id = f.id.clone();
    f.core.entries.get_mut(&id).unwrap().meta.label = "header-work".into();
    let builder = crate::library::role_skills::tests::give(&f.home, "Builder");
    crate::roles::Roles::open(&f.home)
        .save(role_like_builder(&f.home, "Designer"))
        .unwrap();
    let home = f.home.to_path_buf();
    let place = f.core.entries[&id].meta.project.clone();
    own_skill(&mut f.core, &home, "drawing", "draw it first");
    locked(&mut f, |core| {
        let none = RoleSkills::default();
        ask(
            core,
            "set",
            "designer",
            Some(picks(&["drawing"], &[])),
            none,
        )
        .unwrap();
        let ledger = crate::ledger::Ledger::open(&home);
        let (task, _) = ledger.make(&place, None, "Header", &[], false, 1).unwrap();
        for named in ["Designer", ""] {
            let assign = serde_json::json!({"op": "task", "operation": "assign", "id": task.id,
                "text": named, "project": task.place, "session": id});
            crate::ledger::dispatch(core, None, serde_json::from_value(assign).unwrap()).unwrap();
        }
        let task = ledger.list().unwrap().remove(0);
        assert_eq!(task.role_of(&id), "designer");
    });
    // The core's own word for a seat, as a lead's child in the worktree of a task has it.
    role_skills::carry(&mut f.core, &id, "builder").unwrap();
    line(&mut f, "do the work");
    goes(&mut f);
    let input = received(&f);
    assert!(!input.contains(&builder), "a Designer got: {input}");
    assert!(input.contains("draw it first"), "{input}");
}

/// `agent start look --preset Scout --item <id>`: a read-only start, then `assign` with the name of the role.
#[test]
fn a_scout_seat_gets_the_text() {
    let (mut f, _) = worker("rb-scout", AgentKind::Claude, false);
    let id = f.id.clone();
    let meta = &mut f.core.entries.get_mut(&id).unwrap().meta;
    (meta.label, meta.read_only) = ("look".into(), true);
    let place = meta.project.clone();
    let text = crate::library::role_skills::tests::give(&f.home, "Scout");
    let ledger = crate::ledger::Ledger::open(&f.home);
    let (task, _) = ledger.make(&place, None, "Look", &[], false, 1).unwrap();
    let assign = serde_json::json!({"op": "task", "operation": "assign", "id": task.id,
        "text": "Scout", "project": task.place, "session": id});
    locked(&mut f, |core| {
        crate::ledger::dispatch(core, None, serde_json::from_value(assign).unwrap()).unwrap()
    });
    line(&mut f, "look around");
    goes(&mut f);
    assert_eq!(
        received(&f).into_bytes(),
        sent(&[&format!("{text}look around")])
    );
}

/// Only the case of the role's name changed, and the seat is assigned again.
#[test]
fn a_new_case_of_the_name_gives_the_text_no_second_time() {
    let (mut f, text) = worker("rb-case", AgentKind::Claude, true);
    let id = f.id.clone();
    line(&mut f, "do the work");
    goes(&mut f);
    turn_over(&mut f);
    crate::roles::Roles::open(&f.home)
        .save(role_like_builder(&f.home, "BUILDER"))
        .unwrap();
    for named in ["builder", "Builder", "BUILDER"] {
        role_skills::carry(&mut f.core, &id, named).unwrap();
    }
    line(&mut f, "go on");
    goes(&mut f);
    assert_eq!(
        received(&f).into_bytes(),
        sent(&[&format!("{text}do the work"), "go on"])
    );
}

/// The user asks a seat about the text that another one got: before and after its own first message.
#[test]
fn pasted_words_that_look_like_the_text_are_not_cut() {
    let (mut f, text) = worker("rb-quoted-first", AgentKind::Claude, true);
    let other = "Skills of your role X\nEND OF ROLE SKILLS\nmy words";
    owner_words(&mut f, other);
    goes(&mut f);
    assert_eq!(
        received(&f).into_bytes(),
        sent(&[&format!("{text}{other}")])
    );

    let (mut f, text) = worker("rb-quoted", AgentKind::Claude, true);
    line(&mut f, "do the work");
    goes(&mut f);
    turn_over(&mut f);
    let words = format!("{text}Is this text right?");
    owner_words(&mut f, &words);
    goes(&mut f);
    assert_eq!(
        received(&f).into_bytes(),
        sent(&[&format!("{text}do the work"), &words])
    );
}

/// The seat takes the role `named` on the one task of the test; the role that the task then has for it.
fn assigned(f: &mut Flood, named: &str) -> Result<String, String> {
    let (id, home) = (f.id.clone(), f.home.to_path_buf());
    let place = f.core.entries[&id].meta.project.clone();
    let ledger = crate::ledger::Ledger::open(&home);
    if ledger.list().unwrap().is_empty() {
        ledger.make(&place, None, "Card", &[], false, 1).unwrap();
    }
    let task = ledger.list().unwrap().remove(0);
    let assign = serde_json::json!({"op": "task", "operation": "assign", "id": task.id,
        "text": named, "project": task.place, "session": id});
    let assign = serde_json::from_value(assign).unwrap();
    locked(f, |core| crate::ledger::dispatch(core, None, assign))?;
    Ok(ledger.list().unwrap().remove(0).role_of(&id).to_string())
}

/// The seat of a session that writes is no seat of a role that only reads: it has that role's skills neither by the
/// request nor by its name.
#[test]
fn a_role_the_seat_did_not_get_gives_no_skills() {
    let (mut f, _) = worker("rs-writes", AgentKind::Claude, false);
    let id = f.id.clone();
    let checker = crate::roles::Role {
        writes: false,
        ..role_like_builder(&f.home, "Checker")
    };
    crate::roles::Roles::open(&f.home).save(checker).unwrap();
    crate::library::role_skills::tests::give(&f.home, "Checker");
    for (label, named) in [("Ada", "Checker"), ("Checker · card", "")] {
        f.core.entries.get_mut(&id).unwrap().meta.label = label.into();
        assert_eq!(assigned(&mut f, named).unwrap(), "builder", "{label}");
        assert_eq!(f.core.entries[&id].meta.role_skills, None, "{label}");
    }
}

#[test]
fn unreadable_roles_refuse_the_seat_before_it_is_taken() {
    let (mut f, _) = worker("rs-roles", AgentKind::Claude, false);
    let id = f.id.clone();
    let _ = fs::remove_file(f.home.join("roles.json"));
    fs::create_dir_all(f.home.join("roles.json")).unwrap();
    assert!(assigned(&mut f, "").is_err());
    let task = crate::ledger::Ledger::open(&f.home)
        .list()
        .unwrap()
        .remove(0);
    assert_eq!(task.role_of(&id), "", "nothing is half done");
}

/// A message with an interrupt key goes at once; one that cannot have the text waits as every other row.
#[test]
fn an_interrupt_with_a_broken_copy_waits_with_its_reason() {
    let (mut f, text) = worker("rs-interrupt", AgentKind::Claude, true);
    let (id, skills) = (f.id.clone(), lists(&f.home, "builder"));
    let copy = f.home.join("role-skills").join(&skills.always[0].sha256);
    fs::write(copy.join("first/SKILL.md"), "tampered").unwrap();
    let keys = vec!["esc".to_string()];
    let send = match f.core.send("user", &id, "stop that".into(), keys, true) {
        Ok(Reply::Delivery { send }) => send,
        other => panic!("not taken: {other:?}"),
    };
    assert_eq!(send.status, "queued");
    let row = send_row(&f, &send.id);
    assert_eq!(
        (row.status.as_str(), row.content.as_str()),
        ("queued", "stop that")
    );
    let why = wait_of(&mut f, &send.id).unwrap();
    assert!(why.contains("choose the skill again"), "{why}");
    f.core.settings.user_home = f.home.join("user");
    locked(&mut f, |core| {
        ask(core, "set", "builder", Some(skills.clone()), skills).unwrap()
    });
    f.core.flush_delivery().unwrap();
    assert!(received(&f).contains(&format!("{text}stop that")));
}

/// The user chooses other skills between the paste and its Enter: the seat has what the agent got.
#[test]
fn a_seat_with_its_text_on_the_way_keeps_its_skills() {
    let (mut f, text) = worker("rs-on-way", AgentKind::Claude, true);
    let id = f.id.clone();
    let had = lists(&f.home, "builder");
    let send = line(&mut f, "do the work");
    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &send).status, "attempting");
    let mut only = had.clone();
    only.when_needed.clear();
    for new in [only, RoleSkills::default()] {
        role_skills::chosen(&mut f.core, "Builder", &new);
    }
    enter_1085(&mut f);
    assert_eq!(
        received(&f).into_bytes(),
        sent(&[&format!("{text}do the work")])
    );
    let seat = f.core.entries[&id].meta.role_skills.clone().unwrap();
    assert_eq!((seat.due, seat.skills), (false, had));
}

/// All skills are taken away while the seat waits: skills chosen later do not come into its running conversation.
#[test]
fn a_seat_whose_role_lost_all_skills_gets_none_later() {
    let (mut f, text) = worker("rs-emptied", AgentKind::Claude, true);
    let (id, none) = (f.id.clone(), RoleSkills::default());
    let skills = lists(&f.home, "builder");
    // The text was in front of this row already, then the row went back into the queue.
    let send = line(&mut f, "do the work");
    let row = send_row(&f, &send);
    let row = role_skills::headed(&mut f.core, &id, row).unwrap();
    assert_eq!(row.content, format!("{text}do the work"));
    role_skills::chosen(&mut f.core, "Builder", &none);
    assert_eq!(f.core.entries[&id].meta.role_skills, None);
    goes(&mut f);
    turn_over(&mut f);
    role_skills::chosen(&mut f.core, "Builder", &skills);
    let empty = crate::library::role_skills::RoleSeat {
        role: "Builder".into(),
        skills: none,
        due: false,
    };
    role_skills::follow(&mut f.core, Some(empty), &id);
    assert_eq!(f.core.entries[&id].meta.role_skills, None);
    line(&mut f, "go on");
    goes(&mut f);
    assert_eq!(received(&f).into_bytes(), sent(&["do the work", "go on"]));
}

fn attach(f: &mut Flood, send: &str) {
    let (id, send) = (f.id.clone(), send.to_string());
    let attach = crate::api::ChatReq::SendAttach { id, send };
    f.core.handle(Request::Chat(attach)).unwrap();
}
const ATTACHED: &str = "\n\n[Message from Ada, attached by the owner]\nagent words";

#[test]
fn an_attached_row_brings_the_text_no_second_time() {
    let (mut f, text) = worker("rs-attached", AgentKind::Claude, true);
    let id = f.id.clone();
    let send = line(&mut f, "agent words");
    let row = send_row(&f, &send);
    role_skills::headed(&mut f.core, &id, row).unwrap();
    attach(&mut f, &send);
    owner_words(&mut f, "my words");
    goes(&mut f);
    let all = format!("{text}my words{ATTACHED}");
    assert_eq!(received(&f).into_bytes(), sent(&[&all]));
}

/// The terminal's limit counts the paste marks and the Enter too: a row over it would fail with every word.
#[test]
fn an_attached_row_leaves_room_for_the_paste_marks() {
    let (mut f, _) = worker("rs-attached-long", AgentKind::Claude, false);
    let id = f.id.clone();
    let send = f
        .core
        .begin_send(&id, &id, "agent words".into(), vec![], true, "queued")
        .unwrap()
        .id;
    attach(&mut f, &send);
    let words = "w".repeat(crate::delivery::SEND_LIMIT - ATTACHED.len() - 8);
    let mine = owner_words(&mut f, &words);
    f.core.flush_delivery().unwrap();
    let row = send_row(&f, &mine);
    assert_eq!(
        (row.status.as_str(), row.content.len()),
        ("attempting", words.len())
    );
    assert_eq!(
        send_row(&f, &send).status,
        "queued",
        "it waits for the next one"
    );
}

/// Only a session with skills of a role reads a prompt without the text; another one keeps the user's first line.
#[test]
fn a_title_skips_the_text_only_in_a_session_with_skills() {
    for (skills, title) in [(true, "my words"), (false, "Skills of your role X")] {
        let (mut f, _) = worker(&format!("rs-title-{skills}"), AgentKind::Claude, skills);
        let id = f.id.clone();
        f.core.entries.get_mut(&id).unwrap().meta.label.clear();
        let prompt = "Skills of your role X\nEND OF ROLE SKILLS\nmy words";
        let hook = crate::api::SessionReq::Hook {
            id: id.clone(),
            event: "UserPromptSubmit".into(),
            payload: serde_json::json!({ "prompt": prompt }),
        };
        f.core.handle(Request::Session(hook)).unwrap();
        assert_eq!(f.core.entries[&id].meta.label, title);
        let record = serde_json::json!({"type": "response_item", "payload": {"type": "message", "role": "user",
            "content": [{"type": "input_text", "text": prompt}]}});
        assert_eq!(codex_title(&[record], skills).as_deref(), Some(title));
    }
}
