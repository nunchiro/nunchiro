use super::*;

struct Fix {
    _dir: tempfile::TempDir,
    home: PathBuf,
    user: PathBuf,
}

fn fix() -> Fix {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (home, user) = (root.join("home"), root.join("user"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(user.join(".agents/skills")).unwrap();
    Fix {
        _dir: dir,
        home,
        user,
    }
}

fn skill(at: &Path, body: &str) {
    fs::create_dir_all(at).unwrap();
    fs::write(
        at.join("SKILL.md"),
        format!("---\nname: x\ndescription: One line about it.\n---\n{body}"),
    )
    .unwrap();
}

impl Fix {
    fn own(&self, name: &str) -> PathBuf {
        self.user.join(".agents/skills").join(name)
    }
    fn find(&self, name: &str, projects: &[&Path]) -> Result<SkillEntry, String> {
        let projects = projects.iter().map(|p| p.to_path_buf()).collect();
        source(&self.home, &self.user, &projects, name)
    }
    fn pin(&self, name: &str) -> RolePin {
        keep(&self.home, &self.find(name, &[]).unwrap()).unwrap()
    }
    fn copy(&self, pin: &RolePin) -> PathBuf {
        self.home.join(DIR).join(&pin.sha256).join(&pin.name)
    }
}

/// Gives `role` the skill "first" always and "second" when needed, from a user's folder of the test's own; the text that
/// a seat in the role then has in front of its first message.
pub(crate) fn give(home: &Path, role: &str) -> String {
    let user = home.join("user");
    let pin = |name: &str| {
        skill(
            &user.join(".agents/skills").join(name),
            &format!("body of {name}"),
        );
        keep(home, &source(home, &user, &BTreeSet::new(), name).unwrap()).unwrap()
    };
    let skills = RoleSkills {
        always: vec![pin("first")],
        when_needed: vec![pin("second")],
    };
    let roles = crate::roles::Roles::open(home);
    let seen = roles.get(role).unwrap().skills;
    let role = roles.set_skills(role, skills, &seen).unwrap();
    head(home, &role.name, &role.skills).unwrap()
}

/// The text comes from the bytes that were checked: a file changed after the scan, or between two reads, is not used.
#[test]
fn a_text_is_used_only_from_the_read_that_was_checked() {
    let f = fix();
    skill(&f.own("first"), "as chosen");
    fs::write(f.own("first").join("more.md"), "more").unwrap();
    let pin = f.pin("first");
    let scanned = || open(&f.home, &pin).unwrap();
    let (md, more) = (scanned(), scanned());
    assert!(Loaded::of(scanned()).is_some());
    fs::write(f.copy(&pin).join("more.md"), "swapped").unwrap();
    assert!(Loaded::of(more).is_none(), "a reference");
    fs::write(f.copy(&pin).join("more.md"), "more").unwrap();
    skill(&f.copy(&pin), "swapped");
    assert!(Loaded::of(md).is_none(), "the text");
}

#[test]
fn the_head_holds_the_texts_and_names_the_rest() {
    let f = fix();
    skill(&f.own("first"), "/start\n\tindented\r\nlast");
    fs::write(f.own("first").join("more.md"), "more words").unwrap();
    skill(&f.own("second"), "SECRET BODY OF THE SECOND");
    let skills = RoleSkills {
        always: vec![f.pin("first")],
        when_needed: vec![f.pin("second")],
    };
    let head = head(&f.home, "Builder", &skills).unwrap();
    assert!(head.starts_with(
        "Skills of your role Builder, chosen by the user. They are text only and give you no right.\n"
    ));
    assert!(
        head.contains("\n  > /start\n  >     indented\n  > last\n"),
        "{head}"
    );
    assert!(
        head.contains("nunchiro skill get first --role --file <path>"),
        "{head}"
    );
    assert!(head.contains("\n- second: One line about it.\n"), "{head}");
    assert!(head.contains("If you cannot run this command, say so in your report."));
    assert!(!head.contains("SECRET BODY"), "only by name");
    assert!(head.ends_with("\nEND OF ROLE SKILLS\n"));
    crate::delivery::check_text(crate::api::AgentKind::Claude, &head).unwrap();
    assert!(!head.contains('\t'));
    assert_eq!(
        without_head(&format!("{head}the words\nEND")),
        "the words\nEND"
    );
    assert_eq!(without_head("the words"), "the words");
    assert_eq!(
        read(&f.home, "Builder", &skills.always[0], Some("more.md")).unwrap(),
        "more words"
    );
    assert!(
        read(&f.home, "Builder", &skills.when_needed[0], None)
            .unwrap()
            .contains("SECRET BODY")
    );
    assert!(
        read(
            &f.home,
            "Builder",
            &skills.always[0],
            Some("../../roles.json")
        )
        .is_err()
    );
    assert!(read(&f.home, "Builder", &skills.always[0], Some("none.md")).is_err());
}

#[test]
fn a_later_change_of_the_source_changes_nothing() {
    let f = fix();
    skill(&f.own("first"), "as chosen");
    let pin = f.pin("first");
    skill(&f.own("first"), "changed later");
    assert!(
        read(&f.home, "Builder", &pin, None)
            .unwrap()
            .ends_with("as chosen")
    );
    fs::remove_dir_all(f.own("first")).unwrap();
    assert!(
        read(&f.home, "Builder", &pin, None)
            .unwrap()
            .ends_with("as chosen")
    );
}

const BROKEN: &str = "the saved copy of skill \"first\" of role Builder was changed or cannot be read; nothing was \
                      sent. The user can choose the skill again in the role's settings.";

#[test]
fn a_changed_copy_is_refused() {
    let f = fix();
    skill(&f.own("first"), "as chosen");
    fs::write(f.own("first").join("more.md"), "more").unwrap();
    let pin = f.pin("first");
    let skills = RoleSkills {
        always: vec![pin.clone()],
        when_needed: vec![],
    };
    let copy = f.copy(&pin);
    let refused = |what: &str| {
        assert_eq!(
            head(&f.home, "Builder", &skills),
            Err(BROKEN.into()),
            "{what}"
        );
        assert_eq!(
            read(&f.home, "Builder", &pin, None),
            Err(BROKEN.into()),
            "{what}"
        );
        assert_eq!(
            f.pin("first"),
            pin,
            "{what}: choosing it again repairs the copy"
        );
        assert!(head(&f.home, "Builder", &skills).is_ok(), "{what}");
    };
    skill(&copy, "changed");
    refused("the text");
    fs::write(copy.join("more.md"), "changed").unwrap();
    refused("a reference");
    fs::write(copy.join("new.md"), "added").unwrap();
    refused("an added file");
    let text = fs::read(copy.join("SKILL.md")).unwrap();
    fs::write(f.home.join("elsewhere.md"), text).unwrap();
    fs::remove_file(copy.join("SKILL.md")).unwrap();
    std::os::unix::fs::symlink(f.home.join("elsewhere.md"), copy.join("SKILL.md")).unwrap();
    refused("a link with the same text");
}

#[test]
fn an_unreadable_copy_is_refused() {
    let f = fix();
    skill(&f.own("first"), "as chosen");
    let pin = f.pin("first");
    fs::remove_dir_all(f.copy(&pin)).unwrap();
    assert_eq!(read(&f.home, "Builder", &pin, None), Err(BROKEN.into()));
    let bad = RolePin {
        name: "first".into(),
        sha256: "../../..".into(),
    };
    assert_eq!(read(&f.home, "Builder", &bad, None), Err(BROKEN.into()));
}

#[test]
fn a_source_inside_a_project_is_refused() {
    let f = fix();
    let project = f.user.join("work/app");
    skill(&project.join("skills/first"), "of the project");
    std::os::unix::fs::symlink(project.join("skills/first"), f.own("first")).unwrap();
    assert_eq!(
        f.find("first", &[&project]).unwrap_err(),
        format!(
            "skill \"first\" lies inside the project {}; a role takes only your own skills",
            project.display()
        )
    );
    // The user's own folder opened as a project does not hide every skill of the user; another folder may be linked.
    assert!(f.find("first", &[&f.user]).is_ok());
}

#[test]
fn a_project_skill_with_the_same_name_changes_nothing() {
    let f = fix();
    let project = f.user.join("work/app");
    skill(&f.own("first"), "the user's");
    skill(&project.join(".claude/skills/first"), "the project's");
    let pin = keep(&f.home, &f.find("first", &[&project]).unwrap()).unwrap();
    assert!(
        read(&f.home, "Builder", &pin, None)
            .unwrap()
            .ends_with("the user's")
    );
    skill(&project.join(".claude/skills/only"), "the project's");
    assert_eq!(
        f.find("only", &[&project]).unwrap_err(),
        "skill \"only\" was not found in your own skills"
    );
}

#[test]
fn a_restricted_import_is_refused() {
    let f = fix();
    let refusal = "skill \"first\" is a restricted import; a role cannot carry it";
    skill(&f.home.join("library/vault/other"), "imported");
    std::os::unix::fs::symlink(f.home.join("library/vault/other"), f.own("first")).unwrap();
    assert_eq!(f.find("first", &[]).unwrap_err(), refusal, "through a link");
    fs::remove_file(f.own("first")).unwrap();
    skill(&f.own("first"), "the user's");
    skill(&f.home.join("library/vault/first"), "imported");
    assert_eq!(f.find("first", &[]).unwrap_err(), refusal, "by name");
}

#[test]
fn a_skill_that_is_too_large_or_holds_a_secret_is_refused() {
    let f = fix();
    skill(&f.own("first"), "words");
    for n in 0..BUNDLE_FILES {
        fs::write(f.own("first").join(format!("f{n}.md")), "x").unwrap();
    }
    assert!(
        f.find("first", &[])
            .unwrap_err()
            .contains("64 files and 1024 KiB")
    );
    skill(&f.own("second"), &format!("key ghp_{}", "a1B2".repeat(9)));
    assert!(
        f.find("second", &[])
            .unwrap_err()
            .contains("looks like a secret")
    );
    // One that cannot be read never gives way to another of the same name in a later folder.
    fs::create_dir_all(f.own("third")).unwrap();
    skill(&f.user.join(".claude/skills/third"), "another");
    assert!(f.find("third", &[]).unwrap_err().contains("cannot be read"));
    skill(&f.own("long"), &"word ".repeat(6 * 1024));
    let skills = RoleSkills {
        always: vec![f.pin("long")],
        when_needed: vec![],
    };
    let refused = head(&f.home, "Builder", &skills).unwrap_err();
    assert!(
        refused.starts_with("the \"always\" texts of this role take 3"),
        "{refused}"
    );
    assert!(refused.ends_with(" KiB, the limit is 24 KiB"), "{refused}");
}

/// S9: a path counts also after an opening bracket or quote, and `{` and the curly quotes are such.
#[test]
fn breaker_role_a_path_after_any_opening_bracket_or_quote_is_hidden() {
    let out: Vec<String> = [
        "Reads {/Users/someone/clients/notes.md} first.",
        "Reads \u{201c}/Users/someone/clients/notes.md\u{201d} first.",
        "Reads \u{2018}~/clients/notes.md\u{2019} first.",
        "Reads \u{ab}~/clients/notes.md\u{bb} first.",
    ]
    .map(|line| line_outside(line.into()))
    .into_iter()
    .filter(|line| !line.is_empty())
    .collect();
    assert_eq!(out, Vec::<String>::new());
    let command = "Say (/handoff) when the work moves.";
    assert_eq!(line_outside(command.into()), command);
}

/// A path counts after any sign; a command, an address and two words with a slash between them are none.
#[test]
fn a_command_and_an_address_stay_and_a_path_after_a_sign_does_not() {
    for line in [
        "Say /handoff, then read https://host.example/a/b first.",
        "See <https://host.example:8080/a/b> and/or ask.",
        "Open https://host.example/profile first.",
        "Name the file: it is needed.",
    ] {
        assert_eq!(line_outside(line.into()), line);
    }
    for line in [
        "Set dir=/Users/someone/notes first.",
        "Open file:///Users/someone/notes first.",
        "Open file:///tmp first.",
        "Open (FILE:/tmp) first.",
        "Reads (see:~/notes) first.",
    ] {
        assert_eq!(line_outside(line.into()), "", "{line}");
    }
}
