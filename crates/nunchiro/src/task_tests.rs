use super::{FleetSummary, format_tasks_reply};

#[test]
fn road_cli_lead_summary() {
    let view = serde_json::json!({"stages":[{"name":"Preview","cards":[
        {"id":"t1@7","by":null},{"id":"i2","by":"lead"},{"id":"i1","by":"user"}
    ]}]});
    assert_eq!(
        super::road::render(&view),
        "Preview\n  t1@7  unplaced\n  i2  lead\n  i1  user\n"
    );
}

#[test]
fn road_cli_quoted_names_and_placement() {
    let args = [
        "move",
        "t1@7",
        "First stage",
        "--before",
        "i1",
        "--json",
        "--project",
        ".",
    ]
    .map(String::from);
    let (request, json) = super::road::parse(&args).unwrap();
    let nunchiro_core::api::Request::Task {
        operation,
        accept,
        project,
        ..
    } = request
    else {
        panic!("expected a task request")
    };
    assert_eq!(operation, "road");
    assert_eq!(accept, &args[..5]);
    assert!(project.unwrap().is_absolute());
    assert!(json);
    assert!(super::road::parse(&args[..5]).is_err());
    assert!(super::USAGE.contains("close the task by hand"));
    assert!(!super::USAGE.contains("  recover ("));
    assert!(super::USAGE.contains("previous copy"));
    assert!(super::USAGE.contains("task-archive.jsonl"));
    assert!(super::USAGE.contains("not known"));
    assert!(super::road::parse(&["--project", ".", "recover"].map(String::from)).is_err());
}

#[test]
fn road_cli_real_wait_wins_and_unknown_stays_visible() {
    let view = serde_json::json!({
        "counts":{"unknown":1}, "stage":"First stage", "state":"unknown",
        "card":{"title":"Build","id":"t1@7","not_now":"Friday"},
        "edges":{"t3@9":{"needs":true,"after":true},"t4":{"missing":true,"after":true}},
        "detail":"live task details unavailable"
    });
    let text = super::road::render(&view);
    for word in [
        "First stage",
        "not known",
        "Friday",
        "waits for",
        "missing",
        "live task details unavailable",
    ] {
        assert!(text.contains(word), "{text}");
    }
    assert_eq!(text.matches("t3@9").count(), 1);
    assert!(text.contains("waits for (also advised) t3@9"));
}

#[test]
fn road_cli_literal_options_and_invalid_flags() {
    let args = ["--project", ".", "--", "idea", "add", "--json"].map(String::from);
    let (request, json) = super::road::parse(&args).unwrap();
    let nunchiro_core::api::Request::Task { accept, .. } = request else {
        panic!("expected a task request")
    };
    assert!(!json);
    assert_eq!(accept, &args[3..]);
    for bad in [
        &["show", "--project"][..],
        &["--project", "--json", "show"],
        &["--project", ".", "--project", ".", "show"],
        &["--project", ".", "--json", "--json", "show"],
        &["--project", "."],
    ] {
        let args = bad.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(super::road::parse(&args).is_err(), "{args:?}");
    }
}

#[test]
fn road_cli_dated_answers_are_distinct_from_notes_and_closure() {
    let view = serde_json::json!({
        "stage":"First", "state":"done",
        "card":{"title":"Build","id":"t1@7","ended_at":864000000},
        "detail":{"notes":[
            {"by":"user","name":"user","role":"answer","text":"Which? Blue","at":123456789,"outside":"web"},
            {"by":"user","name":"user","role":"user","text":"Check again","at":2},
            {"by":"agent","name":"Lee","role":"answer","text":"Seen","at":3}
        ]}
    });
    let text = super::road::render(&view);
    let date = nunchiro_core::loops::today;
    assert!(
        text.contains(&format!("closed {}", date(864000000))),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "answer by user ({}) (outside source) — Which? Blue",
            date(123456789)
        )),
        "{text}"
    );
    assert!(text.contains("note by user — Check again"));
    assert!(text.contains("note by Lee — Seen"));
}

#[test]
fn road_cli_stage_summary_and_advice() {
    let view = serde_json::json!({
        "conflict":"cycle", "repair_error":"read only", "counts":{"idea":1,"merged":1},
        "stages":[{"name":"Checks","kind":"safety","goal":"Verify","cards":[
            {"card":{"id":"i1","title":"Try","note":"Label\nA sentence"},"state":"idea"},
            {"card":{"id":"t1@7","title":"Build"},"state":"merged",
             "edges":{"t2@5":{"needs":true}}}
        ]}]
    });
    let text = super::road::render(&view);
    for word in [
        "cycle",
        "read only",
        "1 idea",
        "Checks [safety]",
        "Verify",
        "Label",
        "A sentence",
        "advised after t2@5",
    ] {
        assert!(text.contains(word), "{text}");
    }
    assert_eq!(text.matches("t2@5").count(), 1);
}

#[test]
fn place_rule_reply_does_not_claim_no_open_task() {
    let place = nunchiro_core::ledger::Place::default();
    let out = format_tasks_reply(&[], Some(&place), None, false, false, false);
    assert!(
        out.starts_with("Merge gate here: "),
        "expected place summary line, got: {out:?}"
    );
    assert!(
        !out.contains("No open task."),
        "place-rule reply must not falsely print 'No open task.': {out:?}"
    );
}

#[test]
fn list_reply_still_prints_no_open_task_when_empty() {
    let place = nunchiro_core::ledger::Place::default();
    let out = format_tasks_reply(&[], Some(&place), None, true, false, false);
    assert!(out.starts_with("Merge gate here: "), "{out:?}");
    assert!(out.ends_with("No open task.\n"), "{out:?}");

    let all_places = format_tasks_reply(&[], None, None, true, true, false);
    assert_eq!(all_places, "No open task.\n");
}

#[test]
fn fleet_summary_prints_at_most_two_lines_only_when_linked_machines_exist() {
    let mut place = nunchiro_core::ledger::Place::default();
    let empty_fleet = FleetSummary {
        machines: vec![],
        local: Some(nunchiro_core::machines::meta::LocalMachine {
            label: "This Mac".into(),
            display_name: None,
            local_name: None,
            role_note: None,
            max_workers: None,
            active_workers: 0,
        }),
        health: None,
    };
    let single_mac = format_tasks_reply(&[], Some(&place), Some(&empty_fleet), false, false, false);
    assert!(!single_mac.contains("Default machine:"), "{single_mac:?}");
    assert!(!single_mac.contains("Machines ("), "{single_mac:?}");

    place.default_machine = Some("mbp".into());
    let linked_fleet = FleetSummary {
        machines: vec![nunchiro_core::machines::Status {
            machine: "mbp".into(),
            display_name: None,
            status: "reachable".into(),
            error: None,
            channel: None,
            access: nunchiro_core::machines::LinkAccess::Manual,
            projects: Default::default(),
            tree: None,
            roads: None,
            role_note: None,
            max_workers: Some(2),
            active_workers: Some(1),
            health: None,
            policy: None,
            folders: Default::default(),
            updating_access: false,
        }],
        local: Some(nunchiro_core::machines::meta::LocalMachine {
            label: "This Mac".into(),
            display_name: None,
            local_name: None,
            role_note: None,
            max_workers: Some(4),
            active_workers: 0,
        }),
        health: None,
    };
    let with_link = format_tasks_reply(&[], Some(&place), Some(&linked_fleet), false, false, false);
    let fleet_lines: Vec<&str> = with_link.lines().skip(1).collect();
    assert_eq!(
        fleet_lines.len(),
        2,
        "expected 2 fleet lines: {with_link:?}"
    );
    assert!(
        fleet_lines[0].starts_with("Machines (new workers: mbp): "),
        "{fleet_lines:?}"
    );
    assert!(fleet_lines[0].contains("mbp 1/2 ready"), "{fleet_lines:?}");
    assert!(
        fleet_lines[1].contains("nunchiro machine list"),
        "{fleet_lines:?}"
    );
}

#[test]
fn profile_without_a_word_names_only_interactive() {
    let args = ["profile", "--project", "/p"].map(String::from);
    let why = crate::task_m2::parse_m2_task(&args).unwrap_err();
    assert!(why.contains("interactive"), "{why}");
    for text in [why.as_str(), super::USAGE] {
        for old in ["interactive|", "unattended, or classic"] {
            assert!(!text.contains(old), "{text}");
        }
    }
}

#[test]
fn task_release_and_unrelease_cli_parse_and_help() {
    let args = |s: &[&str]| s.iter().map(|w| (*w).to_string()).collect::<Vec<_>>();
    assert!(crate::task_m2::is_m2_op("release"));
    assert!(crate::task_m2::is_m2_op("unrelease"));
    let (req, json) = crate::task_m2::parse_m2_task(&args(&[
        "release",
        "t4",
        "--role",
        "builder",
        "--path",
        ".",
        "--project",
        ".",
        "--json",
    ]))
    .unwrap();
    assert!(json);
    let nunchiro_core::api::Request::Task {
        operation,
        id,
        text,
        path,
        project,
        ..
    } = req
    else {
        panic!("expected task request");
    };
    assert_eq!(
        (operation.as_str(), id.as_deref(), text.as_str()),
        ("release", Some("t4"), "builder")
    );
    assert!(path.unwrap().is_absolute());
    assert!(project.is_some());

    let (req, json) =
        crate::task_m2::parse_m2_task(&args(&["unrelease", "t4", "--project", "."])).unwrap();
    assert!(!json);
    let nunchiro_core::api::Request::Task { operation, id, .. } = req else {
        panic!("expected task request");
    };
    assert_eq!(
        (operation.as_str(), id.as_deref()),
        ("unrelease", Some("t4"))
    );

    assert!(crate::task_m2::parse_m2_task(&args(&["release"])).is_err());
    assert!(crate::task_m2::parse_m2_task(&args(&["unrelease"])).is_err());
    assert!(
        crate::task_m2::parse_m2_task(&args(&["unrelease", "t4", "--role", "builder"])).is_err()
    );
    assert!(crate::task_m2::parse_m2_task(&args(&["release", "t4", "--request", "r1"])).is_err());
    assert!(super::USAGE.contains("nunchiro task release <id>"));
    assert!(super::USAGE.contains("nunchiro task unrelease <id>"));
}
