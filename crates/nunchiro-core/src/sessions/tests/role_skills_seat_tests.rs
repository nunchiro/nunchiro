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
    for words in ["#1 is open", "& more", "/tmp/a.log", "//", "go on"] {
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
