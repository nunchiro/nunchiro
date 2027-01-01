use super::run::{listing, observed_end};
use super::*;
use crate::queue::{Decision, Kind, OwnerAsk};
use std::path::{Path, PathBuf};

fn place(profile: Option<&str>) -> Place {
    Place {
        profile: profile.map(String::from),
        ..Place::default()
    }
}

#[test]
fn policy_unattended_defaults_deny_after_ten_minutes_and_core_proof() {
    assert_eq!(deny_after_ms(&place(Some("unattended"))), Some(600_000));
    assert_eq!(deny_after_ms(&place(Some("classic"))), None);
    assert_eq!(deny_after_ms(&place(None)), None);
    let off = Place {
        auto: false,
        ..place(Some("unattended"))
    };
    assert_eq!(deny_after_ms(&off), None, "auto-advance is off");
    // A word this build does not know holds nothing.
    assert_eq!(deny_after_ms(&place(Some("aggressive"))), None);
    assert!(!core_proof(&place(Some("aggressive"))));
    assert!(core_proof(&place(Some("unattended"))));
    assert!(!core_proof(&place(Some("classic"))));
    assert!(core_proof(&Place {
        proof: "core".into(),
        ..place(None)
    }));
}

/// A tool permission prompt as the window's annotated copy has it, observed at `at`.
fn prompt(at: u64) -> Decision {
    Decision {
        id: "p1".into(),
        session_id: "w1".into(),
        scope: String::new(),
        kind: Kind::Permission,
        text: "{\"command\":\"cargo test\"}".into(),
        choices: vec![],
        sources: Default::default(),
        observed_at: at,
        actionable: true,
        reconciled: false,
        hook_event_id: Some("ev".into()),
        screen_text: None,
        owner: None,
        risky: true,
        deny_note: false,
        allow_always: None,
        allow_scope: None,
        tool: None,
        outward: None,
        after_reading: None,
        terminal_only: false,
    }
}

#[test]
fn a_value_starts_no_core_proof() {
    for profile in [None, Some("interactive"), Some("classic")] {
        let plain = place(profile);
        let valued = Place {
            deny_after_min: Some(15),
            ..plain.clone()
        };
        assert_eq!(deny_after_ms(&plain), None, "{profile:?}");
        assert_eq!(deny_after_ms(&valued), Some(15 * 60_000), "{profile:?}");
        assert!(!core_proof(&valued), "{profile:?}");
    }
}

#[test]
fn policy_u3_denies_only_a_tool_permission_prompt_after_its_wait() {
    let after = deny_after_ms(&place(Some("unattended")));
    let ten = 600_000;
    assert!(gate::u3_denies(&prompt(1_000), after, 1_000 + ten));
    assert!(
        !gate::u3_denies(&prompt(1_000), after, 1_000 + ten - 1),
        "before the wait"
    );
    // Without a value only an unattended place denies at all.
    for profile in [None, Some("classic")] {
        let after = deny_after_ms(&place(profile));
        assert!(!gate::u3_denies(&prompt(0), after, u64::MAX / 2));
    }
    assert_eq!(
        gate::DENY_TEXT,
        "No one is here to approve this. Use another way, or settle as blocked."
    );
}

/// The refusal of an outward request leaves out what U3 leaves out, also when the item reads as outward.
#[test]
fn other_human_gates_unchanged() {
    let outward = Decision {
        outward: Some("publish".into()),
        text: "{\"command\":\"npm publish\"}".into(),
        ..prompt(0)
    };
    assert!(gate::outward_permission(&outward));
    assert!(!gate::outward_permission(&prompt(0)), "an ordinary prompt");
    let owner = OwnerAsk::Merge {
        task: "t1".into(),
        title: "x".into(),
        place: PathBuf::from("/p"),
        revision: "abc".into(),
        learned: vec![],
        reason: None,
    };
    let like = || outward.clone();
    for (what, item) in [
        (
            "owner card",
            Decision {
                owner: Some(owner),
                ..like()
            },
        ),
        (
            "question",
            Decision {
                kind: Kind::Question,
                ..like()
            },
        ),
        (
            "plan",
            Decision {
                kind: Kind::Question,
                text: "{\"plan\":\"npm publish\"}".into(),
                ..like()
            },
        ),
        (
            "dialog",
            Decision {
                kind: Kind::Dialog,
                ..like()
            },
        ),
        (
            "folder trust",
            Decision {
                text: "Do you trust the files in this folder?".into(),
                ..like()
            },
        ),
        (
            "sign-in",
            Decision {
                text: "Sign in to publish".into(),
                ..like()
            },
        ),
        (
            "elicitation",
            Decision {
                tool: Some(crate::queue::ELICITATION.into()),
                ..like()
            },
        ),
        (
            "not actionable",
            Decision {
                actionable: false,
                ..like()
            },
        ),
        (
            "after a restart",
            Decision {
                reconciled: true,
                ..like()
            },
        ),
    ] {
        assert!(!gate::outward_permission(&item), "refused: {what}");
    }
}

#[test]
fn policy_u3_never_denies_outbox_outward_plans_questions_dialogs_trust_sign_in_or_merge() {
    let after = deny_after_ms(&place(Some("unattended")));
    let late = u64::MAX / 2;
    let outbox = OwnerAsk::Outward {
        tool: "mcp__gmail__send_message".into(),
        args: serde_json::json!({"to": "a@b.co"}),
        source: None,
        new_domains: vec![],
        from: "Chief".into(),
        hash: "h".into(),
        yes_at: None,
        lines: vec![],
        effect: None,
        effect_id: None,
    };
    let merge = OwnerAsk::Merge {
        task: "t1".into(),
        title: "x".into(),
        place: PathBuf::from("/p"),
        revision: "abc".into(),
        learned: vec![],
        reason: None,
    };
    let mut cases: Vec<(&str, Decision)> = vec![];
    for (what, owner) in [("outbox card", outbox), ("merge card", merge)] {
        cases.push((
            what,
            Decision {
                kind: Kind::Owner,
                owner: Some(owner.clone()),
                ..prompt(0)
            },
        ));
        // Even one wrongly kept as a permission kind.
        cases.push((
            what,
            Decision {
                owner: Some(owner),
                ..prompt(0)
            },
        ));
    }
    cases.push((
        "outward request",
        Decision {
            outward: Some("mail".into()),
            ..prompt(0)
        },
    ));
    cases.push((
        "question",
        Decision {
            kind: Kind::Question,
            text: "Which file?".into(),
            ..prompt(0)
        },
    ));
    cases.push((
        "plan",
        Decision {
            kind: Kind::Question,
            text: "{\"plan\":\"step 1\"}".into(),
            ..prompt(0)
        },
    ));
    cases.push((
        "folder trust dialog",
        Decision {
            kind: Kind::Dialog,
            text: "Do you trust the files in this folder?".into(),
            ..prompt(0)
        },
    ));
    cases.push((
        "sign-in dialog",
        Decision {
            kind: Kind::Dialog,
            text: "Select login method".into(),
            ..prompt(0)
        },
    ));
    cases.push((
        "background",
        Decision {
            kind: Kind::Background,
            ..prompt(0)
        },
    ));
    for (what, item) in cases {
        assert!(!gate::u3_denies(&item, after, late), "U3 denied a {what}");
        assert!(
            !gate::tool_permission(&item),
            "{what} read as a tool prompt"
        );
    }
}

#[test]
fn policy_u4_only_an_observed_end_is_a_verified_receipt() {
    assert!(observed_end(Some("working"), "exited"));
    assert!(observed_end(Some("working"), "failed"));
    assert!(
        observed_end(Some("working"), "waiting"),
        "a recorded turn end"
    );
    assert!(
        !observed_end(None, "waiting"),
        "a new session's first state"
    );
    assert!(!observed_end(Some("working"), "lost"), "gone, no exit seen");
    // MF-3: a row read at start reads `exited` when its process could not be found: no exit was seen.
    assert!(!observed_end(None, "exited"), "a first state is no receipt");
    assert!(!observed_end(None, "failed"), "a first state is no receipt");
    assert!(!observed_end(Some("waiting"), "working"));
}

#[test]
fn policy_identity_and_who_carry_the_coordinator_authority_and_no_owner_rights() {
    let p = PathBuf::from("/Users/x/proj");
    assert_eq!(identity(&p), "policy:/Users/x/proj");
    let who = run::who(&p, Some("lead-1".into()));
    assert!(who.decides, "the coordinator's authority");
    assert_eq!(who.session.as_deref(), Some("policy:/Users/x/proj"));
    assert_eq!(who.name, "policy:/Users/x/proj");
    assert_eq!(who.place.as_deref(), Some(p.as_path()));
}

#[test]
fn policy_list_has_one_entry_for_each_place() {
    let own = Place {
        deny_after_min: Some(15),
        proof: "core".into(),
        ..place(None)
    };
    let text = listing(
        &[
            (PathBuf::from("/a"), own),
            (PathBuf::from("/b"), place(None)),
        ],
        true,
    );
    assert_eq!(
        text,
        "/a: a waiting permission or outward request is refused after 15 min, never allowed\n  \
         an agent's close needs the core's receipt (proof core)\n\
         /b: nothing is refused by time\n  \
         the project asks for no core receipt at each close; a single change can still need one"
    );
    assert!(listing(&[], true).starts_with("No project has stored rules"));
}

/// With the watch off nothing was refused, so the clear does not say that this ends.
#[test]
fn the_clear_with_the_watch_off_names_no_refusal_time() {
    let old = place(Some("unattended"));
    let time = "wait without a time limit";
    assert!(run::cleared(&old, true).contains(time));
    let off = run::cleared(&old, false);
    assert!(!off.contains(time) && off.contains("core's proof"), "{off}");
}

#[test]
fn the_card_says_what_counts_when_the_time_goes_away() {
    let of = |profile, deny_after_min, auto| Place {
        deny_after_min,
        auto,
        ..place(profile)
    };
    let unattended = Some("unattended");
    let waits = Some("requests that nobody answers wait for you again");
    let ten = Some("requests that nobody answers are refused after 10 minutes");
    let cases = [
        (of(None, Some(15), true), of(None, None, true), waits),
        (
            of(Some("classic"), Some(15), true),
            of(Some("classic"), None, true),
            waits,
        ),
        (
            of(unattended, Some(15), true),
            of(unattended, None, true),
            ten,
        ),
        // The time in force changes with the profile or with auto-advance too.
        (of(unattended, None, true), of(None, None, true), waits),
        (of(None, None, true), of(unattended, None, true), ten),
        (of(None, Some(15), true), of(None, Some(15), false), waits),
        // The same time in force, before and after: nothing to say.
        (
            of(unattended, Some(10), true),
            of(unattended, None, true),
            None,
        ),
        (of(None, Some(15), false), of(None, None, false), None),
    ];
    for (current, next, says) in cases {
        let all = crate::playbook::change_list(&current, &next);
        let said = all.iter().find(|c| c.starts_with("requests that"));
        assert_eq!(said.map(String::as_str), says, "{all:?}");
    }
}

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-policy-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_old_ledger_is_read_without_a_new_mode_and_without_a_write() {
    let h = home("migrate");
    let ledger = crate::ledger::Ledger::open(&h);
    let set = |p: &str, f: &dyn Fn(&mut Place)| {
        ledger
            .set_rule(&PathBuf::from(p), |place| {
                f(place);
                Ok(())
            })
            .unwrap();
    };
    set("/team", &|p| p.way = "team".into());
    set("/auto", &|_| {});
    set("/strict", &|p| p.way = "strict".into());
    set("/solo", &|p| p.way = "solo".into());
    set("/off", &|p| p.auto = false);
    set("/chosen", &|p| p.profile = Some("unattended".into()));
    let profile = |p: &str| ledger.place(&PathBuf::from(p)).profile;
    // A ledger file from before profiles (no marker): read with no write of its own.
    let file = h.join("ledger.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["classic_migrated"], true);
    assert_eq!(raw["defaults_v3_migrated"], true);
    raw.as_object_mut().unwrap().remove("classic_migrated");
    raw.as_object_mut().unwrap().remove("defaults_v3_migrated");
    let old = serde_json::to_vec_pretty(&raw).unwrap();
    std::fs::write(&file, &old).unwrap();
    for place in ["/team", "/strict", "/solo", "/auto", "/off"] {
        assert_eq!(profile(place), None, "{place}");
    }
    assert_eq!(profile("/chosen").as_deref(), Some("unattended"));
    assert_eq!(std::fs::read(&file).unwrap(), old, "a read writes nothing");
    // The next write stores both markers, so an older version marks no place either.
    set("/team", &|p| p.profile = None);
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["classic_migrated"], true);
    assert_eq!(raw["defaults_v3_migrated"], true);
    // No project file is written: the places here are not even folders.
    assert!(!PathBuf::from("/team/.nunchiro/playbook.toml").exists());
    let _ = std::fs::remove_dir_all(h);
}

#[test]
fn policy_moa_graft_unattended_table_rejects_depth_and_honors_deny_after_min() {
    let project = home("unattended-table");
    let rules_now = place(Some("unattended"));
    crate::playbook::written(&project, &project, &rules_now);
    let file = crate::playbook::path(&project);
    let text = std::fs::read_to_string(&file).unwrap();
    let edit = format!(
        "{text}\n[unattended]\ndeny_after_min = 15\nfailover = [\"official\", \"second\"]\nproof = \"core\"\n"
    );
    std::fs::write(&file, &edit).unwrap();
    let next = crate::playbook::edited(&project, &rules_now)
        .unwrap()
        .next
        .unwrap();
    assert_eq!(next.deny_after_min, Some(15));
    assert_eq!(next.failover, vec!["official", "second"]);
    assert_eq!(next.proof, "core");
    assert_eq!(deny_after_ms(&next), Some(15 * 60_000));
    crate::playbook::written(&project, &project, &next);
    assert!(crate::playbook::edited(&project, &next).is_none());

    // Separate unattended depth override is rejected (LOCKED Owner Decision 3: global orch.depth only).
    let bad_depth = format!("{text}\n[unattended]\ndepth = 2\n");
    std::fs::write(&file, &bad_depth).unwrap();
    assert!(
        crate::playbook::edited(&project, &rules_now)
            .unwrap()
            .next
            .is_err(),
        "[unattended] must reject separate depth"
    );
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn policy_moa_graft_u3_defense_in_depth_never_denies_trust_signin_or_raw_outward() {
    let make = |text: &str| Decision {
        text: text.into(),
        ..prompt(0)
    };
    assert!(gate::tool_permission(&make("Run cargo test")));
    for protected in [
        "Do you trust the files in this folder?",
        "Accessing workspace: /tmp/demo",
        "Sign in to continue (OAuth device code)",
        "cargo publish --allow-dirty",
        "npm publish",
    ] {
        assert!(
            !gate::tool_permission(&make(protected)),
            "U3 defense-in-depth must never deny: {protected}"
        );
    }
    let mcp_outward = Decision {
        tool: Some("mcp__gmail__send_message".into()),
        text: r#"{"to":"a@b.com"}"#.into(),
        ..prompt(0)
    };
    assert!(!gate::tool_permission(&mcp_outward));
    let mut inactive = make("Run cargo test");
    inactive.actionable = false;
    assert!(!gate::tool_permission(&inactive));
    let mut reconciled = make("Run cargo test");
    reconciled.reconciled = true;
    assert!(!gate::tool_permission(&reconciled));
}

#[test]
fn policy_mf1_u3_never_denies_an_elicitation_or_an_outward_mcp_named_only_in_text() {
    let make = |text: &str, screen: Option<&str>| Decision {
        text: text.into(),
        screen_text: screen.map(Into::into),
        ..prompt(0)
    };
    // An ACP elicitation (a question, a sign-in URL) keeps its mark: never a tool permission.
    let elicitation = Decision {
        tool: Some(crate::queue::ELICITATION.into()),
        text: "Authorize Linear workspace (https://linear.app/authorize)".into(),
        ..prompt(0)
    };
    assert!(!gate::tool_permission(&elicitation));
    // No hook tool (a screen prompt, or one after a restart): the text and the screen still name the call.
    for (text, screen) in [
        ("Allow: mcp__claude_ai_Gmail__send_message", None),
        ("Allow: mcp__slack__chat_postMessage", None),
        (
            "Do you want to proceed?",
            Some("claude_ai_Gmail - send_message (MCP)"),
        ),
        (
            "Do you want to proceed?",
            Some("claude_ai_Google_Calendar - create_event (MCP)"),
        ),
        (
            "linear - reply_to_issue (MCP)\nDo you want to proceed?",
            None,
        ),
        (
            "Do you want to proceed?",
            Some("● claude_ai_Google_Calendar - create_event\n  (MCP)"),
        ),
        (
            "Do you want to proceed?",
            Some("│ ● claude_ai_Gmail - send_message │\n│   (MCP) │"),
        ),
        (
            "Send mail: Nunchiro asks before every outward\naction, in every session",
            None,
        ),
        (
            "│ Send mail: Nunchiro asks before every outward │\n│ action, in every session │",
            None,
        ),
        (
            "Do you want to proceed?",
            Some(
                "Tool use\n  claude_ai_Gmail - send_message(to: [\"a@example.org\"],\n  body: \"hello\") (MCP)\nDo you want to proceed?",
            ),
        ),
        (
            "Do you want to proceed?",
            Some("Tool use\n  claude_ai_Google_Calendar - create_\n  event (MCP)"),
        ),
        (
            "Do you want to proceed?",
            Some("Tool use\n  slack - chat_postMessage(channel: \"#ops\",\n  text: \"hi\") (MCP)"),
        ),
    ] {
        assert!(
            !gate::tool_permission(&make(text, screen)),
            "U3 would deny an outward call: {text} / {screen:?}"
        );
    }
    // A read-only MCP call or a plain command stays a prompt U3 may deny.
    for (text, screen) in [
        ("Allow: mcp__claude_ai_Gmail__search_threads", None),
        (
            "Do you want to proceed?",
            Some("filesystem - read_file (MCP)"),
        ),
        (
            "Do you want to proceed?",
            Some(
                "Tool use\n  fs - write_file(file_path: \"/p/a.txt\",\n  content: \"hi\") (MCP)\nDo you want to proceed?",
            ),
        ),
        ("Run cargo test", None),
    ] {
        assert!(
            gate::tool_permission(&make(text, screen)),
            "{text} / {screen:?}"
        );
    }
}

#[test]
fn a_place_known_only_by_its_task_is_seeded_without_a_mode() {
    let h = home("migrate-tasks");
    let ledger = crate::ledger::Ledger::open(&h);
    ledger
        .make(&PathBuf::from("/plain"), None, "x", &[], true, 1)
        .unwrap();
    // A ledger file from before profiles: a task at a place with default rules, no stored place, no marker.
    let file = h.join("ledger.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let raw = raw.as_object_mut().unwrap();
    raw.remove("classic_migrated");
    raw.remove("defaults_v3_migrated");
    raw.remove("places");
    std::fs::write(&file, serde_json::to_vec_pretty(raw).unwrap()).unwrap();
    let seeded = ledger.place(Path::new("/plain"));
    assert_eq!(
        (seeded.way.as_str(), seeded.seats.as_str()),
        ("team", "ask")
    );
    assert_eq!(seeded.profile, None);
    let _ = std::fs::remove_dir_all(h);
}

/// O2-11 (Phase 3 default flip): an existing pre-M2 `ledger.json` place with `"seats": "ask"` and `"way": "team"`
/// (and no `classic_migrated`) keeps `seats == "ask"`, and an unstored task-only place gets it, while a brand-new
/// place defaults to `seats == "auto"`. None of them gets a mode.
#[test]
fn o2_11_pre_m2_place_keeps_ask_while_new_place_defaults_to_auto() {
    let h = home("o2-11-compat");
    let pre_m2 = r#"{
  "version": 1,
  "next": 2,
  "tasks": [
    {"id": "t1", "place": "/legacy-implicit", "title": "Legacy task", "created": 1, "updated": 1}
  ],
  "places": {
    "/legacy-explicit": {"way": "team", "seats": "ask"}
  }
}"#;
    std::fs::write(h.join("ledger.json"), pre_m2).unwrap();
    let ledger = crate::ledger::Ledger::open(&h);

    let explicit = ledger.place(Path::new("/legacy-explicit"));
    assert_eq!(explicit.seats, "ask");
    assert_eq!(explicit.profile, None);

    let implicit = ledger.place(Path::new("/legacy-implicit"));
    assert_eq!(implicit.seats, "ask");
    assert_eq!(implicit.profile, None);

    let brand_new = ledger.place(Path::new("/brand-new"));
    assert_eq!(brand_new.seats, "auto");
    assert_eq!(brand_new.profile, None);

    let _ = std::fs::remove_dir_all(h);
}

/// MUST-FIX 1 Case (a): a Phase 2 ledger (`classic_migrated: true`, no `defaults_v3_migrated`) with
/// task-only (`/p`) and hosted-only (`/h`) places absent from `places` must preserve `seats == "ask"`,
/// while a brand-new place still defaults to `seats == "auto"`.
#[test]
fn o2_11_phase2_ledger_task_and_hosted_only_places_keep_ask() {
    let h = home("o2-11-phase2-case-a");
    let phase2 = r#"{
  "version": 1,
  "next": 2,
  "tasks": [
    {"id": "t1", "place": "/p", "title": "Phase 2 task", "created": 1, "updated": 1}
  ],
  "hosted": ["/h"],
  "classic_migrated": true
}"#;
    std::fs::write(h.join("ledger.json"), phase2).unwrap();
    let ledger = crate::ledger::Ledger::open(&h);

    for existing in ["/p", "/h"] {
        let p = ledger.place(Path::new(existing));
        assert_eq!(p.seats, "ask", "{existing} must keep ask");
        assert_eq!(p.profile, None, "{existing} gets no mode");
    }

    let fresh = ledger.place(Path::new("/brand-new"));
    assert_eq!(fresh.seats, "auto");
    assert_eq!(fresh.profile, None);

    let _ = std::fs::remove_dir_all(h);
}

/// MUST-FIX 1 Case (b): stored places of a Phase 2 ledger keep their values and get no mode; the next write stores
/// both markers.
#[test]
fn o2_11_phase2_ledger_stored_places_keep_their_values() {
    let h = home("o2-11-phase2-case-b");
    let phase2 = r#"{
  "version": 1,
  "next": 1,
  "tasks": [],
  "places": {
    "/q": {"way": "team", "seats": "ask"},
    "/r": {"way": "solo", "seats": "ask", "review_paths": ["src/"]},
    "/solo": {"way": "solo", "seats": "ask"},
    "/off": {"way": "team", "seats": "ask", "auto": false}
  },
  "classic_migrated": true
}"#;
    let file = h.join("ledger.json");
    std::fs::write(&file, phase2).unwrap();
    let ledger = crate::ledger::Ledger::open(&h);

    let q = ledger.place(Path::new("/q"));
    assert_eq!(q.seats, "ask");
    assert_eq!(q.profile, None);

    let r = ledger.place(Path::new("/r"));
    assert_eq!(r.seats, "ask");
    assert_eq!(r.profile, None);

    let solo = ledger.place(Path::new("/solo"));
    assert_eq!(solo.seats, "ask");
    assert_eq!(solo.profile, None);

    let off = ledger.place(Path::new("/off"));
    assert_eq!(off.seats, "ask");
    assert_eq!(off.profile, None);

    ledger
        .set_rule(Path::new("/q"), |p| {
            p.deny_after_min = Some(15);
            Ok(())
        })
        .unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["classic_migrated"], true);
    assert_eq!(raw["defaults_v3_migrated"], true);

    let q_after = ledger.place(Path::new("/q"));
    assert_eq!(q_after.seats, "ask");
    assert_eq!(q_after.profile, None);

    let r_after = ledger.place(Path::new("/r"));
    assert_eq!(r_after.profile, None);

    let fresh = ledger.place(Path::new("/fresh"));
    assert_eq!(fresh.seats, "auto");
    assert_eq!(fresh.profile, None);

    let _ = std::fs::remove_dir_all(h);
}
