//! The skills a role carries: chosen in the window, put once before the first message of each of its seats.
use super::*;
use crate::library::role_skills::{RolePin, RoleSkillReq, RoleSkillRow, RoleSkills};
#[path = "role_skills_seat_tests.rs"]
mod role_skills_seat_tests; // the whole way of a seat, on this file's helpers

/// A user's own skill folder in the test's home; nothing of this Mac's user is read.
fn own_skill(core: &mut Sessions, home: &Path, name: &str, body: &str) -> PathBuf {
    core.settings.user_home = home.join("user");
    let at = home.join("user/.agents/skills").join(name);
    fs::create_dir_all(&at).unwrap();
    fs::write(
        at.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: About {name}.\n---\n{body}\n"),
    )
    .unwrap();
    at
}
fn picks(always: &[&str], when_needed: &[&str]) -> RoleSkills {
    let list = |names: &[&str]| {
        names
            .iter()
            .map(|n| RolePin {
                name: n.to_string(),
                sha256: String::new(),
            })
            .collect()
    };
    RoleSkills {
        always: list(always),
        when_needed: list(when_needed),
    }
}
type Shown = (Vec<RoleSkillRow>, usize);
fn ask(
    core: &std::sync::Mutex<Sessions>,
    operation: &str,
    role: &str,
    skills: Option<RoleSkills>,
    seen: RoleSkills,
) -> Result<Shown, String> {
    match role_skills::dispatch(
        core,
        None,
        RoleSkillReq::RoleSkills {
            operation: operation.into(),
            role: role.into(),
            skills,
            seen,
        },
    )? {
        Reply::RoleSkills {
            skills,
            head_bytes,
            head_limit,
            ..
        } => {
            assert_eq!(head_limit, 24 * 1024);
            Ok((skills, head_bytes))
        }
        other => panic!("{other:?}"),
    }
}
fn lists(home: &Path, role: &str) -> RoleSkills {
    crate::roles::Roles::open(home).get(role).unwrap().skills
}

#[test]
fn the_window_previews_and_sets_the_skills_of_a_role() {
    let (core, home, _id) = handoff_core("roleskills-set");
    let source = own_skill(&mut core.lock().unwrap(), &home, "first", "first body");
    own_skill(&mut core.lock().unwrap(), &home, "second", "second body");
    let none = RoleSkills::default();
    let (rows, bytes) = ask(&core, "preview", "builder", None, none.clone()).unwrap();
    assert_eq!((rows.len(), bytes), (0, 0), "empty by default");

    let draft = picks(&["first"], &["second"]);
    let (rows, bytes) = ask(
        &core,
        "preview",
        "builder",
        Some(draft.clone()),
        none.clone(),
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].always && !rows[1].always);
    assert_eq!(
        (rows[0].state.as_str(), rows[0].line.as_str()),
        ("ok", "About first.")
    );
    assert!(rows[0].bytes > 10 && rows[0].tokens > 2 && bytes > rows[0].bytes);
    assert!(
        lists(&home, "builder").is_empty(),
        "a preview saves nothing"
    );
    assert!(!home.join("role-skills").exists());

    ask(&core, "set", "builder", Some(draft), none.clone()).unwrap();
    let chosen = lists(&home, "builder");
    assert_eq!(chosen.always[0].sha256, rows[0].sha256);
    let head = crate::library::role_skills::head(&home, "Builder", &chosen).unwrap();
    assert_eq!(head.len(), bytes, "the size shown is the size sent");

    // The source changes: the kept text stays, and the window can say so.
    fs::write(source.join("SKILL.md"), "changed later").unwrap();
    let (now, _) = ask(&core, "preview", "builder", None, none.clone()).unwrap();
    assert_eq!(
        (now[0].state.as_str(), &now[0].sha256),
        ("source_changed", &rows[0].sha256)
    );
    ask(
        &core,
        "set",
        "builder",
        Some(chosen.clone()),
        chosen.clone(),
    )
    .unwrap();
    assert_eq!(lists(&home, "builder"), chosen, "saved again as it was");
    // A pick the user saw with another text is refused; so is a list changed by another window.
    let stale = RoleSkills {
        always: vec![],
        when_needed: vec![RolePin {
            name: "first".into(),
            sha256: "0".repeat(64),
        }],
    };
    assert_eq!(
        ask(&core, "set", "builder", Some(stale), chosen.clone()).unwrap_err(),
        "skill \"first\" changed while you chose it; look at it again"
    );
    assert!(ask(&core, "set", "builder", Some(picks(&[], &[])), none.clone()).is_err());
    assert_eq!(lists(&home, "builder"), chosen);

    // The kept copy is changed: the window shows it as broken, and a new pick repairs it.
    let copy = home.join("role-skills").join(&chosen.when_needed[0].sha256);
    fs::write(copy.join("second/SKILL.md"), "tampered").unwrap();
    let (now, _) = ask(&core, "preview", "builder", None, none.clone()).unwrap();
    assert_eq!(now[1].state, "broken");
    assert!(now[1].line.contains("was changed or cannot be read"));
    ask(
        &core,
        "set",
        "builder",
        Some(picks(&["first"], &["second"])),
        chosen,
    )
    .unwrap();
    let (now, _) = ask(&core, "preview", "builder", None, none).unwrap();
    assert_eq!((now[0].state.as_str(), now[1].state.as_str()), ("ok", "ok"));
    end_handoff(core, home);
}

#[test]
fn what_a_role_may_not_carry_is_refused_and_saves_nothing() {
    let (core, home, _id) = handoff_core("roleskills-refused");
    let none = RoleSkills::default();
    let long = "word ".repeat(6 * 1024);
    own_skill(&mut core.lock().unwrap(), &home, "long", &long);
    let refused = |skills: RoleSkills| {
        let e = ask(&core, "set", "builder", Some(skills), RoleSkills::default()).unwrap_err();
        assert!(lists(&home, "builder").is_empty(), "{e}");
        e
    };
    assert!(refused(picks(&["long"], &[])).ends_with("the limit is 24 KiB"));
    assert!(refused(picks(&["long"], &["long"])).contains("is chosen twice"));
    assert!(refused(picks(&["a", "b", "c", "d"], &[])).contains("3 skills \"always\""));
    assert!(refused(picks(&["nothing"], &[])).contains("was not found"));
    // A session's own folder counts as a project: a skill that lies there is the project's.
    let inside = home.join("work/skills/theirs");
    fs::create_dir_all(&inside).unwrap();
    fs::write(inside.join("SKILL.md"), "of the project").unwrap();
    std::os::unix::fs::symlink(&inside, home.join("user/.agents/skills/theirs")).unwrap();
    {
        let mut core = core.lock().unwrap();
        let id = core.entries.keys().next().unwrap().clone();
        core.entries.get_mut(&id).unwrap().meta.cwd = home.join("work");
        core.entries.get_mut(&id).unwrap().meta.project = home.join("work");
    }
    assert!(refused(picks(&["theirs"], &[])).contains("lies inside the project"));
    assert!(ask(&core, "set", "nobody", Some(none.clone()), none.clone()).is_err());
    // A Lead has no seat in a role, so its lists would be left out without a word.
    let lead =
        (crate::roles::Roles::open(&home).list().unwrap().into_iter()).find(|r| r.coordinates);
    let e = ask(
        &core,
        "set",
        &lead.unwrap().name,
        Some(none.clone()),
        none.clone(),
    )
    .unwrap_err();
    assert!(
        e.contains("only a worker or a reviewer carries skills"),
        "{e}"
    );
    assert!(ask(&core, "other", "builder", None, none).is_err());
    end_handoff(core, home);
}

/// The picker's list: every skill of the user's own folders once, what a role cannot take with its reason.
#[test]
fn choices_lists_own_skills_with_size_and_reason() {
    let (core, home, _id) = handoff_core("roleskills-choices");
    let source = {
        let mut core = core.lock().unwrap();
        own_skill(&mut core, &home, "second", "second body");
        own_skill(&mut core, &home, "outside", "from outside");
        // Nunchiro's own skills reach a worker another way, so the list leaves out their names.
        for name in ["nunchiro", "artifacts", "orchestration"] {
            own_skill(&mut core, &home, name, "a copy");
        }
        own_skill(&mut core, &home, "first", "first body")
    };
    fs::create_dir_all(home.join("user/.agents/skills/no-skill")).unwrap();
    fs::create_dir_all(home.join("library/vault/outside")).unwrap();
    fs::write(source.join("more.md"), "more").unwrap();
    let none = RoleSkills::default();
    let (rows, _) = ask(&core, "choices", "builder", None, none.clone()).unwrap();
    let shown: Vec<_> = (rows.iter())
        .map(|r| (r.name.as_str(), r.state.as_str(), r.line.as_str()))
        .collect();
    let why = "skill \"outside\" is a restricted import; a role cannot carry it";
    assert_eq!(
        shown,
        [
            ("first", "ok", "About first."),
            ("outside", "refused", why),
            ("second", "ok", "About second."),
        ]
    );
    let text = fs::read_to_string(source.join("SKILL.md")).unwrap();
    assert_eq!((rows[0].bytes, rows[0].files), (text.len(), 2));
    assert!(lists(&home, "builder").is_empty() && !home.join("role-skills").exists());

    // The hash of the row is the pick: the same text is taken, another one is not.
    let pick = RoleSkills {
        always: vec![],
        when_needed: vec![RolePin {
            name: "first".into(),
            sha256: rows[0].sha256.clone(),
        }],
    };
    fs::write(source.join("SKILL.md"), "changed since the list").unwrap();
    let late = ask(&core, "set", "builder", Some(pick.clone()), none.clone()).unwrap_err();
    assert!(late.contains("changed while you chose it"), "{late}");
    fs::write(source.join("SKILL.md"), text).unwrap();
    ask(&core, "set", "builder", Some(pick.clone()), none).unwrap();
    assert_eq!(lists(&home, "builder"), pick);
    end_handoff(core, home);
}

/// What the window of the user's other Mac gets: names, lines, sizes and states. No hash, path, text or secret.
#[test]
fn another_mac_sees_names_lines_sizes_and_states_only() {
    let (core, home, _id) = handoff_core("roleskills-seen");
    let command = "Say /handoff when the work moves.";
    let write = |name: &str, line: &str| {
        let at = own_skill(&mut core.lock().unwrap(), &home, name, "");
        let text = format!("---\nname: {name}\ndescription: {line}\n---\nthe full text\n");
        fs::write(at.join("SKILL.md"), &text).unwrap();
        text.len()
    };
    let bytes = [
        write("first", command),
        write("second", "Reads ~/notes first."),
        write("third", "Look in (/private/notes) first."),
    ];
    let set = picks(&["first"], &["second", "third"]);
    let (_, head) = ask(&core, "set", "builder", Some(set), RoleSkills::default()).unwrap();
    let seen = || serde_json::to_value(role_skills::seen(&core).unwrap()).unwrap();
    let row = |name: &str, state: &str, line: &str, bytes: usize| {
        serde_json::json!({
            "name": name, "always": name == "first", "state": state, "line": line, "bytes": bytes,
        })
    };
    let none = |role: &str| serde_json::json!({ "role": role, "head_bytes": 0, "skills": [] });
    let builder = serde_json::json!({ "role": "Builder", "head_bytes": head, "skills": [
        row("first", "ok", command, bytes[0]),
        row("second", "ok", "", bytes[1]),
        row("third", "ok", "", bytes[2]),
    ]});
    let all = serde_json::json!([builder, none("Reviewer"), none("Scout")]);
    assert_eq!(
        (&seen()["type"], &seen()["roles"]),
        (&"role_skills_seen".into(), &all)
    );

    let secret = format!("Send ghp_{}.", "a1".repeat(18));
    assert_eq!(crate::library::role_skills::line_outside(secret), "");

    // A broken copy: no reason and no size, only the line of its original.
    let pin = lists(&home, "builder").always.remove(0).sha256;
    let kept = home.join("role-skills").join(pin).join("first/SKILL.md");
    fs::write(kept, "tampered").unwrap();
    fs::remove_dir_all(home.join("user/.agents/skills/second")).unwrap();
    write("third", "Another line.");
    let now = seen()["roles"][0]["skills"].clone();
    assert_eq!(now[0], row("first", "broken", command, 0));
    assert_eq!(now[1], row("second", "gone", "", bytes[1]));
    assert_eq!(now[2], row("third", "source_changed", "", bytes[2]));

    // A file that cannot be read is an error without its text, never a role without skills.
    fs::write(home.join("roles.json"), "{").unwrap();
    let why = role_skills::seen(&core).unwrap_err();
    assert_eq!(why, "the roles of that Mac cannot be read");
    end_handoff(core, home);
}

/// The kept text stays in use when the original is gone, and the window can tell that from a change.
#[test]
fn a_deleted_original_is_gone_not_changed() {
    let (core, home, _id) = handoff_core("roleskills-gone");
    let source = own_skill(&mut core.lock().unwrap(), &home, "first", "first body");
    let none = RoleSkills::default();
    let first = picks(&["first"], &[]);
    ask(&core, "set", "builder", Some(first), none.clone()).unwrap();
    let chosen = lists(&home, "builder");
    let state = || {
        let (rows, _) = ask(&core, "preview", "builder", None, none.clone()).unwrap();
        (rows[0].state.clone(), rows[0].line.clone())
    };
    let about = "About first.".to_string();
    // A source that is there and cannot be taken is no missing one.
    fs::write(source.join("SKILL.md"), [0xff, 0xfe]).unwrap();
    assert_eq!(state(), ("source_changed".into(), about.clone()));
    fs::remove_dir_all(&source).unwrap();
    assert_eq!(state(), ("gone".into(), about.clone()));
    // A link to a folder that was moved away.
    std::os::unix::fs::symlink(home.join("moved"), &source).unwrap();
    assert_eq!(state(), ("gone".into(), about));

    // It can still move to the other list; after its removal it cannot be chosen again.
    let moved = RoleSkills {
        always: vec![],
        when_needed: chosen.always.clone(),
    };
    ask(&core, "set", "builder", Some(moved.clone()), chosen).unwrap();
    ask(&core, "set", "builder", Some(none.clone()), moved).unwrap();
    let again = ask(&core, "set", "builder", Some(picks(&[], &["first"])), none);
    assert!(again.is_err());
    end_handoff(core, home);
}

/// Writes `pins` as Builder's "always" list straight into the role file, as a damaged or hand-edited file has them.
fn pins_in_the_file(home: &Path, pins: Vec<serde_json::Value>) {
    assert!(lists(home, "builder").is_empty());
    let file = home.join("roles.json");
    let mut all: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let rows = all["roles"].as_array_mut().unwrap();
    let builder = rows.iter_mut().find(|r| r["name"] == "Builder").unwrap();
    builder["skills_always"] = pins.into();
    fs::write(&file, serde_json::to_vec(&all).unwrap()).unwrap();
}

/// S10: the names in the role file are not checked when it is read, and another Mac gets them as they are.
#[test]
fn breaker_role_a_path_as_a_name_does_not_leave_this_mac() {
    let (core, home, _id) = handoff_core("breaker-role-name");
    core.lock().unwrap().settings.user_home = home.join("user");
    let pin =
        serde_json::json!({ "name": "/Users/someone/clients/acme", "sha256": "0".repeat(64) });
    pins_in_the_file(&home, vec![pin]);
    // An error is a good answer too.
    let answer = role_skills::seen(&core).map(|r| serde_json::to_string(&r).unwrap());
    end_handoff(core, home);
    let answer = answer.unwrap_or_default();
    assert!(!answer.contains("/Users/"), "{answer}");
}

/// S9: `set` takes a skill whose one line has an address with a password, and the line goes to the other Mac.
#[test]
fn breaker_role_an_address_with_a_password_does_not_leave_this_mac() {
    let (core, home, _id) = handoff_core("breaker-role-address");
    let source = own_skill(&mut core.lock().unwrap(), &home, "first", "");
    let line = format!(
        "Clone https://deploy:{}@git.example.com/x first.",
        "hunter2"
    );
    assert!(crate::start_secrets::has_url_password(&line));
    let text = format!("---\nname: first\ndescription: {line}\n---\nbody\n");
    fs::write(source.join("SKILL.md"), text).unwrap();
    let first = picks(&["first"], &[]);
    ask(&core, "set", "builder", Some(first), RoleSkills::default()).unwrap();
    let answer = serde_json::to_string(&role_skills::seen(&core).unwrap()).unwrap();
    end_handoff(core, home);
    assert!(!answer.contains("hunter2"), "{answer}");
}

/// S10: `preview` refuses a list over the limit before it reads a file; the read of another Mac must do so too.
#[test]
fn breaker_role_a_list_over_the_limit_is_an_error() {
    let (core, home, _id) = handoff_core("breaker-role-many");
    core.lock().unwrap().settings.user_home = home.join("user");
    let pin = |n: usize| serde_json::json!({ "name": format!("skill-{n}"), "sha256": "" });
    pins_in_the_file(&home, (0..500).map(pin).collect());
    let here = ask(&core, "preview", "builder", None, RoleSkills::default());
    let there = role_skills::seen(&core);
    end_handoff(core, home);
    assert!(here.is_err(), "the window of this Mac");
    assert!(there.is_err(), "the window of the other Mac");
}

/// S15 (b), (d): `gone` says that the folder of the original does not exist. Here it does, or nobody can know.
#[test]
fn breaker_role_an_original_that_cannot_be_read_is_not_gone() {
    use std::os::unix::fs::PermissionsExt;
    let (core, home, _id) = handoff_core("breaker-role-gone");
    let source = own_skill(&mut core.lock().unwrap(), &home, "first", "first body");
    let none = RoleSkills::default();
    ask(
        &core,
        "set",
        "builder",
        Some(picks(&["first"], &[])),
        none.clone(),
    )
    .unwrap();
    let state = || {
        let (rows, _) = ask(&core, "preview", "builder", None, none.clone()).unwrap();
        rows[0].state.clone()
    };
    let root = source.parent().unwrap();
    let mode = |bits| fs::set_permissions(root, fs::Permissions::from_mode(bits)).unwrap();
    mode(0o000);
    let closed = state();
    mode(0o700);
    assert_eq!(state(), "ok");
    fs::remove_file(source.join("SKILL.md")).unwrap();
    let no_text = state();
    assert!(source.is_dir());
    end_handoff(core, home);
    let changed = "source_changed".to_string();
    assert_eq!((closed, no_text), (changed.clone(), changed));
}

/// The picker says that a folder cannot be read; an empty list would say that the user has no skills.
#[test]
fn choices_of_a_folder_that_cannot_be_read_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let (core, home, _id) = handoff_core("roleskills-closed");
    let source = own_skill(&mut core.lock().unwrap(), &home, "first", "first body");
    let root = source.parent().unwrap();
    let mode = |bits| fs::set_permissions(root, fs::Permissions::from_mode(bits)).unwrap();
    mode(0o000);
    let answer = ask(&core, "choices", "builder", None, RoleSkills::default());
    mode(0o700);
    end_handoff(core, home);
    let why = answer.unwrap_err();
    assert_eq!(why, "a folder of your own skills cannot be read");
}

/// One closed skill folder is a row with its reason; the others stay, and a plain file is no skill.
#[test]
fn choices_shows_a_skill_folder_that_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let (core, home, _id) = handoff_core("roleskills-one-closed");
    own_skill(&mut core.lock().unwrap(), &home, "first", "first body");
    let closed = own_skill(&mut core.lock().unwrap(), &home, "second", "second body");
    fs::write(closed.with_file_name("notes.md"), "no skill").unwrap();
    let mode = |bits| fs::set_permissions(&closed, fs::Permissions::from_mode(bits)).unwrap();
    mode(0o000);
    let answer = ask(&core, "choices", "builder", None, RoleSkills::default());
    mode(0o700);
    end_handoff(core, home);
    let rows = answer.unwrap().0;
    let shown: Vec<_> = (rows.iter())
        .map(|r| (r.name.as_str(), r.state.as_str(), r.line.as_str()))
        .collect();
    let why = "skill \"second\" cannot be read as a skill";
    assert_eq!(
        shown,
        [("first", "ok", "About first."), ("second", "refused", why)]
    );
}

/// S5: the read has no field, so a request that has one is no request for it.
#[test]
fn breaker_role_the_read_of_another_mac_takes_no_field() {
    let parse = |text: &str| serde_json::from_str::<crate::api::Request>(text);
    assert!(parse(r#"{"op":"role_skills_seen"}"#).is_ok());
    assert!(parse(r#"{"op":"role_skills_seen","operation":"set","role":"lead"}"#).is_err());
}

/// An idle seat of `kind` in the role Builder; input lands in `got`. With `skills`: the text its first message gets.
fn worker(name: &str, kind: AgentKind, skills: bool) -> (Flood, String) {
    let screen = match kind {
        AgentKind::Codex => {
            "\x1b[?2004h\x1b[2J\x1b[H\u{203a} \r\n\r\n  gpt-5 high \u{b7} ~/p\r\n".to_string()
        }
        _ => format!(
            "\x1b[?2004h\x1b[2J\x1b[H{RULE}{RULE}{RULE}\r\n\u{276f} \r\n{RULE}{RULE}{RULE}\r\n  footer\r\n"
        ),
    };
    let mut f = unobserved(name, screen.as_bytes());
    let id = f.id.clone();
    let meta = &mut f.core.entries.get_mut(&id).unwrap().meta;
    meta.kind = kind;
    meta.label = "Ada".into();
    f.core.tick().unwrap();
    let text = if skills {
        crate::library::role_skills::tests::give(&f.home, "Builder")
    } else {
        String::new()
    };
    role_skills::carry(&mut f.core, &id, "builder").unwrap();
    (f, text)
}
/// A line of another sender: the seat's own, as the room's notice is.
fn line(f: &mut Flood, words: &str) -> String {
    let id = f.id.clone();
    match f.core.send(&id, &id, words.into(), vec![], true) {
        Ok(Reply::Delivery { send }) => send.id,
        other => panic!("not taken: {other:?}"),
    }
}
fn owner_words(f: &mut Flood, words: &str) -> String {
    let id = f.id.clone();
    let prompt = crate::api::SessionReq::AgentPrompt {
        id,
        text: words.into(),
    };
    match f.core.handle(Request::Session(prompt)) {
        Ok(Reply::Delivery { send }) => send.id,
        other => panic!("not taken: {other:?}"),
    }
}
/// The delivery's next pass writes one waiting row; its Enter goes as at its deadline.
fn goes(f: &mut Flood) {
    f.core.flush_delivery().unwrap();
    enter_1085(f);
}
fn turn_over(f: &mut Flood) {
    let id = f.id.clone();
    f.core.queue.acp_turn(&id, true).unwrap();
    f.core.queue.acp_turn(&id, false).unwrap();
}
fn wait_of(f: &mut Flood, send: &str) -> Option<String> {
    let meta = f.core.entries[&f.id].meta.clone();
    f.core.snapshot_session(&meta).send_waits.get(send).cloned()
}
fn sent(parts: &[&str]) -> Vec<u8> {
    let one = |p: &&str| [paste_1085(p), b"\r".to_vec()].concat();
    parts.iter().flat_map(one).collect()
}

#[test]
fn a_seats_first_message_has_the_text_once_in_front() {
    for kind in [AgentKind::Claude, AgentKind::Codex] {
        for (owner, name) in [(false, "line"), (true, "owner")] {
            let (mut f, text) = worker(&format!("rs-first-{kind:?}-{name}"), kind, true);
            assert!(text.contains("  > body of first\n") && text.contains("- second: "));
            let say = if owner { owner_words } else { line };
            let first = say(&mut f, "do the work");
            goes(&mut f);
            let row = send_row(&f, &first);
            assert_eq!(row.status, "delivered", "{kind:?} {name}");
            assert_eq!(row.content, format!("{text}do the work"));
            turn_over(&mut f);
            let next = say(&mut f, "go on");
            if send_row(&f, &next).status == "queued" {
                f.core.flush_delivery().unwrap();
            }
            enter_1085(&mut f);
            assert_eq!(
                got(&f),
                sent(&[&format!("{text}do the work"), "go on"]),
                "{kind:?} {name}"
            );
        }
    }
}

#[test]
fn an_acp_agent_gets_the_text_in_its_first_prompt() {
    use acp_perm_mode_tests::{acp_home, approve_fake_acp, logged_methods, start_acp, wait_step};
    let (home, project) = acp_home("role-skills");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "fake", &log, &[]);
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "fake");
    let text = crate::library::role_skills::tests::give(&home, "Builder");
    role_skills::carry(&mut core, &id, "builder").unwrap();
    core.send("user", &id, "do the work".into(), vec![], true)
        .unwrap();
    let prompted = |c: &mut Sessions| {
        c.flush_delivery().unwrap();
        !logged_methods(&log, "session/prompt").is_empty()
    };
    wait_step(&mut core, prompted, "the first prompt");
    let first = logged_methods(&log, "session/prompt")[0]["params"]["prompt"].to_string();
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(home.parent().unwrap());
    let whole = serde_json::to_string(&format!("{text}do the work")).unwrap();
    assert!(first.contains(&whole), "{first}");
}

/// The composer's words are typed without a row today; with the text due they become one.
#[test]
fn composer_words_wait_for_the_role_text() {
    let (mut f, text) = worker("rs-composer", AgentKind::Claude, true);
    let typed = text_request(&f, "my own words", true, &[]);
    f.core.handle(typed).unwrap();
    composer_keys(&mut f, &["enter"], &[]).unwrap();
    assert_eq!(got(&f), b"", "nothing goes in without the text");
    goes(&mut f);
    assert_eq!(got(&f), sent(&[&format!("{text}my own words")]));
}

#[test]
fn a_cancelled_or_failed_first_row_keeps_the_text_due() {
    let (mut f, text) = worker("rs-failed", AgentKind::Claude, true);
    let id = f.id.clone();
    let canceled = line(&mut f, "never mind");
    f.core.finish_send(&id, &canceled, "canceled").unwrap();
    assert_eq!(f.core.due_text(&id).as_ref(), Some(&text));
    // Part of the message reached the agent, then the write broke off.
    let broken = line(&mut f, "first try");
    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &broken).status, "attempting");
    f.core.entries.get_mut(&id).unwrap().delivery = Default::default(); // the box is empty again
    f.core.finish_send(&id, &broken, "failed").unwrap();
    assert_eq!(
        f.core.due_text(&id).as_ref(),
        Some(&text),
        "it goes again, whole"
    );
    let words = send_row(&f, &broken).content;
    assert_eq!(words, "first try", "the log keeps the sender's own words");
    let again = line(&mut f, "second try");
    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &again).content, format!("{text}second try"));
    enter_1085(&mut f);
    assert_eq!(f.core.due_text(&id), None);
}

#[test]
fn a_retried_row_has_the_text_once() {
    let (mut f, text) = worker("rs-retried", AgentKind::Claude, true);
    let id = f.id.clone();
    let send = line(&mut f, "do the work");
    for _ in 0..2 {
        let row = send_row(&f, &send);
        let row = role_skills::headed(&mut f.core, &id, row).unwrap();
        assert_eq!(row.content, format!("{text}do the work"));
        assert_eq!(
            send_row(&f, &send).content,
            row.content,
            "the paste check reads it"
        );
    }
    // Another message took the text in meanwhile: this one goes with its own words only.
    let other = line(&mut f, "another");
    let row = send_row(&f, &other);
    role_skills::headed(&mut f.core, &id, row).unwrap();
    f.core.finish_send(&id, &other, "delivered").unwrap();
    let row = send_row(&f, &send);
    assert_eq!(
        role_skills::headed(&mut f.core, &id, row).unwrap().content,
        "do the work"
    );
}

/// GO: no word gets lost by a skill. The rows stay with the reason, and go once after the user chose again.
#[test]
fn a_broken_copy_holds_every_word_until_the_user_chose_again() {
    let (mut f, text) = worker("rs-broken", AgentKind::Claude, true);
    let skills = lists(&f.home, "builder");
    let copy = f.home.join("role-skills").join(&skills.always[0].sha256);
    fs::write(copy.join("first/SKILL.md"), "tampered").unwrap();
    let from_lead = line(&mut f, "words of the lead");
    let typed = text_request(&f, "words of the user", true, &[]);
    f.core.handle(typed).unwrap();
    composer_keys(&mut f, &["enter"], &[]).unwrap();
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    let all = rows(&f);
    assert_eq!(all.len(), 2);
    let why = "the saved copy of skill \"first\" of role Builder was changed or cannot be read; nothing was sent. The \
               user can choose the skill again in the role's settings.";
    for row in &all {
        assert_eq!(row.status, "queued", "{}", row.content);
        assert_eq!(wait_of(&mut f, &row.id).as_deref(), Some(why));
    }
    assert_eq!(send_row(&f, &from_lead).content, "words of the lead");
    assert_eq!(got(&f), b"");

    let user = f.home.join("user");
    let elsewhere = scratch("rs-broken-2");
    f.core.settings.user_home = user;
    let core = std::mem::replace(&mut f.core, Sessions::open(&elsewhere).unwrap());
    let core = std::sync::Mutex::new(core);
    ask(&core, "set", "builder", Some(skills.clone()), skills).unwrap();
    f.core = core.into_inner().unwrap();
    goes(&mut f);
    turn_over(&mut f);
    goes(&mut f);
    let input = String::from_utf8(got(&f)).unwrap();
    assert_eq!(input.matches(&text).count(), 1);
    assert!(
        input.starts_with(&format!("\x1b[200~{text}words of the ")),
        "{input}"
    );
    assert_eq!(input.matches("words of the lead").count(), 1);
    assert_eq!(input.matches("words of the user").count(), 1);
}

#[test]
fn a_message_too_long_with_the_text_waits_and_goes_after_a_shorter_one() {
    let (mut f, text) = worker("rs-long", AgentKind::Claude, true);
    let words = "w".repeat(crate::delivery::SEND_LIMIT - 20);
    let long = line(&mut f, &words);
    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &long).content, words);
    assert_eq!(
        wait_of(&mut f, &long).as_deref(),
        Some(
            "this message is too long together with the skills of role Builder: 65 KiB, the limit is 64 KiB. Shorten \
             the message."
        )
    );
    let short = line(&mut f, "short");
    goes(&mut f);
    assert_eq!(send_row(&f, &short).content, format!("{text}short"));
    turn_over(&mut f);
    f.core.flush_delivery().unwrap();
    let row = send_row(&f, &long);
    assert_eq!((row.status.as_str(), &row.content), ("attempting", &words));
}

/// GO: today's path, byte for byte. A folder where a file belongs makes any read of the roles or the texts fail.
#[test]
fn a_session_without_role_skills_reads_nothing_and_changes_nothing() {
    let (mut f, _) = worker("rs-none", AgentKind::Claude, false);
    let id = f.id.clone();
    assert_eq!(f.core.entries[&id].meta.role_skills, None);
    let _ = fs::remove_file(f.home.join("roles.json"));
    fs::create_dir_all(f.home.join("roles.json")).unwrap();
    fs::write(f.home.join("role-skills"), "").unwrap();
    // Also words that look like the text of a role.
    let words = "Skills of your role X\nEND OF ROLE SKILLS\nmy words";
    let send = line(&mut f, words);
    let row = send_row(&f, &send);
    assert_eq!(
        (row.status.as_str(), row.content.as_str()),
        ("attempting", words)
    );
    enter_1085(&mut f);
    turn_over(&mut f);
    let typed = text_request(&f, "typed", true, &[]);
    f.core.handle(typed).unwrap();
    composer_keys(&mut f, &["enter"], &[]).unwrap();
    assert_eq!(rows(&f).len(), 1, "the composer types without a row");
    assert!(
        String::from_utf8(got(&f))
            .unwrap()
            .starts_with(&String::from_utf8(sent(&[words])).unwrap())
    );
    f.core.save().unwrap();
    assert!(
        !fs::read_to_string(f.home.join("sessions.json"))
            .unwrap()
            .contains("role_skills")
    );
}

/// The text goes in as words of a message: nothing of the start or the session's record of its rights knows it.
#[test]
fn a_command_goes_as_it_is_and_the_window_sees_no_pins() {
    let (mut f, text) = worker("rs-command", AgentKind::Codex, true);
    let id = f.id.clone();
    let command = owner_words(&mut f, "/status");
    assert_eq!(send_row(&f, &command).content, "/status");
    assert_eq!(f.core.due_text(&id), Some(text));
    let meta = f.core.entries[&id].meta.clone();
    assert_eq!(f.core.snapshot_session(&meta).role_skills, None);
}

/// Between "due" and "delivered" the core restarts: the row is cancelled as today, and the text goes with the next one.
#[test]
fn a_restart_and_a_resume_keep_the_pinned_text() {
    let (core, home, id) = handoff_core("roleskills-restart");
    let text = crate::library::role_skills::tests::give(&home, "Builder");
    let conversation = "0a1b2c3d-0000-4000-8000-00000000abcd";
    {
        let mut core = core.lock().unwrap();
        role_skills::carry(&mut core, &id, "builder").unwrap();
        core.entries.get_mut(&id).unwrap().meta.agent_session_id = Some(conversation.into());
        core.begin_send("user", &id, "do the work".into(), vec![], true, "queued")
            .unwrap();
        let _ = core.handle(Request::Stop);
    }
    drop(core);
    // The user chose other skills since: this seat keeps what it was given.
    let roles = crate::roles::Roles::open(&home);
    let seen = roles.get("builder").unwrap().skills;
    roles
        .set_skills("builder", RoleSkills::default(), &seen)
        .unwrap();
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(
        core.due_text(&id).as_ref(),
        Some(&text),
        "still due after the restart"
    );
    for sent in [false, true] {
        let old = core.entries.keys().next().unwrap().clone();
        core.entries
            .get_mut(&old)
            .unwrap()
            .meta
            .role_skills
            .as_mut()
            .unwrap()
            .due = !sent;
        let mut start = StartSession::empty(AgentKind::Claude, home.to_path_buf());
        start.resume = Some(conversation.into());
        let mut launch = core.launch(start).prepare().unwrap();
        let next = core.start(&launch).unwrap().id;
        launch.committed = true;
        let seat = core.entries[&next].meta.role_skills.clone().unwrap();
        assert_eq!(
            (seat.due, seat.skills),
            (!sent, seen.clone()),
            "the resumed conversation"
        );
        core.close(&next, false, false).unwrap();
    }
    let _ = core.handle(Request::Stop);
}

/// Another kind of agent starts a new conversation: it gets the same text again, also when the first agent had it.
#[test]
fn a_hand_off_to_another_agent_gives_it_the_same_text() {
    let (core, home, from) = handoff_core("roleskills-handoff");
    let text = crate::library::role_skills::tests::give(&home, "Builder");
    {
        let mut core = core.lock().unwrap();
        role_skills::carry(&mut core, &from, "builder").unwrap();
        let meta = &mut core.entries.get_mut(&from).unwrap().meta;
        meta.role_skills.as_mut().unwrap().due = false;
    }
    let reply = handoff_send(
        &core,
        None,
        &from,
        AgentKind::Codex,
        None,
        "over to you",
        (None, None),
    );
    let target = match reply {
        Ok(Reply::Switched { session, .. }) => session.id,
        other => panic!("{other:?}"),
    };
    let due = core.lock().unwrap().due_text(&target);
    assert_eq!(due, Some(text));
    end_handoff(core, home);
}

#[test]
fn a_new_choice_reaches_a_seat_that_waits_and_not_one_that_has_the_text() {
    let (mut f, text) = worker("rs-new-choice", AgentKind::Claude, true);
    let id = f.id.clone();
    let mut only = lists(&f.home, "builder");
    only.when_needed.clear();
    role_skills::chosen(&mut f.core, "Builder", &only);
    let now = f.core.due_text(&id).unwrap();
    assert!(now.contains("body of first") && now != text);
    role_skills::chosen(&mut f.core, "Reviewer", &RoleSkills::default());
    assert_eq!(f.core.due_text(&id), Some(now));
    line(&mut f, "do the work");
    goes(&mut f);
    role_skills::chosen(&mut f.core, "Builder", &RoleSkills::default());
    let seat = f.core.entries[&id].meta.role_skills.clone().unwrap();
    assert_eq!((seat.due, seat.skills), (false, only));
}

/// The skills are words of a message: the session's folder, mode, reach and every other part of its record stay.
#[test]
fn rights_are_equal_with_and_without_skills() {
    let (mut f, _) = worker("rs-rights", AgentKind::Claude, false);
    let id = f.id.clone();
    let record = |f: &Flood| {
        let mut meta = serde_json::to_value(&f.core.entries[&id].meta).unwrap();
        let had = meta
            .as_object_mut()
            .unwrap()
            .remove("role_skills")
            .is_some();
        (had, meta, f.core.entries[&id].args.clone())
    };
    let (none, before, args) = record(&f);
    crate::library::role_skills::tests::give(&f.home, "Builder");
    role_skills::carry(&mut f.core, &id, "builder").unwrap();
    let (had, after, same) = record(&f);
    assert!(!none && had);
    assert_eq!((before, args), (after, same));
}

/// A session reads what its own seat was given, also after the user chose other skills, and nothing else.
#[test]
fn a_seat_reads_its_own_skills_and_no_other() {
    let (core, home, id) = handoff_core("roleskills-read");
    let read = |id: Option<&str>, name: &str, file: Option<&str>| -> Result<String, String> {
        let caller = id.map(|id| crate::grants::Caller {
            id: id.into(),
            project: home.to_path_buf(),
        });
        let request = RoleSkillReq::RoleSkillRead {
            name: name.into(),
            file: file.map(Into::into),
        };
        match role_skills::dispatch(&core, caller.as_ref(), request)? {
            Reply::Text { text } => Ok(text),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        read(Some(&id), "second", None).unwrap_err(),
        "this session has no skills of a role"
    );
    crate::library::role_skills::tests::give(&home, "Builder");
    role_skills::carry(&mut core.lock().unwrap(), &id, "builder").unwrap();
    let roles = crate::roles::Roles::open(&home);
    let seen = roles.get("builder").unwrap().skills;
    roles
        .set_skills("builder", RoleSkills::default(), &seen)
        .unwrap();
    assert!(
        read(Some(&id), "second", None)
            .unwrap()
            .ends_with("body of second")
    );
    assert!(
        read(Some(&id), "first", Some("SKILL.md"))
            .unwrap()
            .ends_with("body of first")
    );
    assert_eq!(
        read(Some(&id), "third", None).unwrap_err(),
        "role Builder has no skill \"third\"; it has: first, second"
    );
    assert!(read(Some(&id), "first", Some("../../../roles.json")).is_err());
    assert!(read(None, "first", None).is_err(), "the owner has no seat");
    let copy = home.join("role-skills").join(&seen.when_needed[0].sha256);
    fs::write(copy.join("second/SKILL.md"), "tampered").unwrap();
    assert!(
        read(Some(&id), "second", None)
            .unwrap_err()
            .contains("was changed or cannot be read")
    );
    end_handoff(core, home);
}

/// A worker with a bot's hat has the skills of that bot only: no text of the role, also after a restart or when it goes on
/// with the work of a worker that had the text. Without a hat, the same task and role give the text.
#[test]
fn a_worker_with_a_hat_gets_only_the_skills_of_its_bot() {
    for hat in [None, Some("editor")] {
        let (core, home, id) = handoff_core(&format!("roleskills-hat-{}", hat.is_some()));
        let text = crate::library::role_skills::tests::give(&home, "Builder");
        let ledger = crate::ledger::Ledger::open(&home);
        let (task, _) = ledger
            .make(&home, None, "Implement", &[], false, 1)
            .unwrap();
        core.lock()
            .unwrap()
            .entries
            .get_mut(&id)
            .unwrap()
            .meta
            .skill_seat = Some(crate::api::SkillSeat {
            key: id.clone(),
            hat: hat.map(Into::into),
            ..Default::default()
        });
        let assign = serde_json::json!({"op": "task", "operation": "assign", "id": task.id, "text": "",
            "project": task.place, "session": id});
        let assign = serde_json::from_value(assign).unwrap();
        crate::ledger::dispatch(&core, None, assign).unwrap();
        let _ = core.lock().unwrap().handle(Request::Stop);
        drop(core);

        let mut core = Sessions::open(&home).unwrap();
        let had = core.entries[&id].meta.role_skills.clone();
        let first = core.begin_send("user", &id, "do the work".into(), vec![], true, "queued");
        let first = role_skills::headed(&mut core, &id, first.unwrap()).unwrap();
        let role = if hat.is_some() { "" } else { &text };
        assert_eq!(first.content, format!("{role}do the work"), "{hat:?}");
        role_skills::carry(&mut core, &id, "reviewer").unwrap();
        let given = crate::roles::Roles::open(&home).get("builder").unwrap();
        let other = crate::library::role_skills::RoleSeat {
            role: "Reviewer".into(),
            skills: given.skills,
            due: false,
        };
        role_skills::follow(&mut core, Some(other), &id);
        let now = core.entries[&id].meta.role_skills.is_some();
        assert_eq!((had.is_some(), now), (hat.is_none(), hat.is_none()));
        let _ = core.handle(Request::Stop);
        let _ = fs::remove_dir_all(&*home);
    }
}
