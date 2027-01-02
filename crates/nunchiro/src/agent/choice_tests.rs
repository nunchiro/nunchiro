use super::*;

/// What is typed reaches the core, and a default of the role does not count as typed.
#[test]
fn the_core_gets_what_was_typed() {
    let codex = nunchiro_core::agent_models::fallback().remove(0).value;
    let builder = serde_json::json!({
        "id": "builder", "name": "Builder", "job": "Build", "kind": "claude", "effort": "low", "writes": true
    });
    let scout = serde_json::json!({
        "id": "scout", "name": "Scout", "job": "Read", "kind": "claude", "writes": false
    });
    fn item<'a>(words: &[&'a str]) -> Vec<&'a str> {
        [&["--item", "t1"][..], words].concat()
    }
    for (role, words, typed) in [
        (&builder, &[] as &[&str], (None, None, false)),
        (&builder, &["--effort", "high"], (Some("high"), None, false)),
        (
            &builder,
            &["--account", "Work"],
            (None, Some("Work"), false),
        ),
        (&scout, &["--read-only"], (None, None, true)),
        (&scout, &[], (None, None, true)),
    ] {
        let mut m2 = parse_start_m2(&item(words)).unwrap();
        assert_eq!(core_chooses(true, &m2, None), Ok(true), "{words:?}");
        let mut args: Vec<String> = ["session", "start", "--label", "w"].map(Into::into).into();
        args.extend(m2.tail.iter().cloned());
        let role = serde_json::from_value(role.clone()).unwrap();
        add_role(role, &mut m2, &mut args, true).unwrap();
        let (own, _) = start_of(crate::parse(&args).unwrap()).unwrap();
        let Request::Task {
            effort,
            account,
            item: Some(asked),
            ..
        } = seat_request("t1", &m2, &own, "r")
        else {
            panic!("no staffing")
        };
        let seat = asked.seat.unwrap();
        assert_eq!(
            (effort.as_deref(), account.as_deref(), seat.read_only),
            typed,
            "{words:?}"
        );
        assert_eq!(seat.project, Some(own.project));
    }
    let agent = |on, words: &[&str]| {
        let found = named_agent(on, &parse_start_m2(&item(words)).unwrap());
        found.map(|[_, agent]| agent)
    };
    for (words, found) in [
        (&["--model", "opus"][..], Some("claude")),
        (&["--model", &codex], Some("codex")),
        (&["--model", "no-such-model"], None),
        (&["--model", "opus", "--kind", "claude"], None),
        (&["--model", "opus", "--preset", "Builder"], None),
    ] {
        assert_eq!(agent(true, words).as_deref(), found, "{words:?}");
        assert_eq!(agent(false, words), None, "off: {words:?}");
    }
}

#[test]
fn the_core_chooses_only_for_an_item_without_a_named_agent() {
    let asked =
        |on, words: &[&str], machine| core_chooses(on, &parse_start_m2(words).unwrap(), machine);
    for (words, chooses) in [
        (&["--item", "t1"][..], true),
        (&["--item", "t1", "--worktree", "--effort", "high"], true),
        (
            &["--parent", "t1", "--read-only", "--preset", "Scout"],
            true,
        ),
        (&["--after", "t1", "--keep-open", "--anyway"], true),
        (&["--worktree"], false),
        (&["--item", "t1", "--kind", "shell"], false),
        (&["--item", "t1", "--kind", "claude", "--env", "A=1"], false),
        (&["--item", "t1", "--agent", "acp:x"], false),
        (&["--item", "t1", "--model", "opus"], false),
    ] {
        assert_eq!(asked(true, words, None), Ok(chooses), "{words:?}");
        assert_eq!(asked(false, words, None), Ok(false), "off: {words:?}");
    }
    for (option, value) in [
        ("--env", "A=1"),
        ("--skill", "docs"),
        ("--skills", "docs"),
        ("--mcp", "x"),
        ("--hat", "b"),
        ("--needs", "os:macos"),
        ("--", "x"),
    ] {
        let words = ["--item", "t1", option, value];
        let why = asked(true, &words, None).unwrap_err();
        assert!(why.contains(option) && why.contains("--kind"), "{why}");
        assert_eq!(asked(false, &words, None), Ok(false), "off: {option}");
    }
    let item = ["--item", "t1"];
    assert_eq!(asked(true, &item, Some("local")), Ok(true));
    assert!(asked(true, &item, Some("studio")).is_err());
    assert!(asked(true, &item, Some("auto")).is_err());
    assert_eq!(asked(false, &item, Some("studio")), Ok(false));
}
