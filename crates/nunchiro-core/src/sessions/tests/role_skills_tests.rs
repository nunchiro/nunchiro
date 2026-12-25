//! The skills a role carries: chosen in the window, put once before the first message of each of its seats.
use super::*;
use crate::library::role_skills::{RolePin, RoleSkillRow, RoleSkills};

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
    match crate::ledger::dispatch(
        core,
        None,
        Request::RoleSkills {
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
    assert!(ask(&core, "other", "builder", None, none).is_err());
    end_handoff(core, home);
}

#[test]
fn only_the_window_sets_role_skills() {
    use nunchiro_vocab::{AgentAccess, BrowserAccess, HomeLockedAccess, OwnerAccess, TokenAccess};
    for operation in ["preview", "set"] {
        let row = crate::access::access_row(&Request::RoleSkills {
            operation: operation.into(),
            role: "builder".into(),
            skills: None,
            seen: RoleSkills::default(),
        });
        assert_eq!(row.owner, OwnerAccess::WindowOnly);
        assert_eq!(row.agent_session, AgentAccess::Deny);
        assert_eq!(row.token_session, TokenAccess::Never);
        assert_eq!(row.home_locked, HomeLockedAccess::Deny);
        assert_eq!(row.paired_browser, BrowserAccess::Deny);
    }
}
