use super::run::{WriterView, item_facts, listing, observed_end};
use super::*;
use crate::queue::{Decision, Kind, OwnerAsk};
use std::path::{Path, PathBuf};

/// The frozen vocabulary rule: a seventh trigger or action needs an explicit owner decision recorded in
/// `decisions.toml` (ORCH-2 §7 decision 6). Change these counts only together with that record.
const FROZEN_RULE: &str = "the policy vocabulary is frozen at 6 triggers x 6 actions (owner decision 6); a seventh \
                           needs an explicit owner decision recorded in decisions.toml first";

/// Exhaustive on purpose (no `_` arm): a new variant does not compile until it is counted here.
fn trigger_index(t: Trigger) -> usize {
    match t {
        Trigger::TurnEndClean => 0,
        Trigger::Settled => 1,
        Trigger::VerdictChanges => 2,
        Trigger::VerdictPass => 3,
        Trigger::Stalled => 4,
        Trigger::Quota => 5,
    }
}
fn action_index(a: Action) -> usize {
    match a {
        Action::Review => 0,
        Action::Forward => 1,
        Action::CloseSeat => 2,
        Action::Replace => 3,
        Action::Failover => 4,
        Action::Judge => 5,
    }
}

#[test]
fn policy_vocabulary_is_frozen_at_six_triggers_and_six_actions() {
    assert_eq!(Trigger::ALL.len(), 6, "{FROZEN_RULE}");
    assert_eq!(Action::ALL.len(), 6, "{FROZEN_RULE}");
    let mut t: Vec<usize> = Trigger::ALL.iter().map(|t| trigger_index(*t)).collect();
    let mut a: Vec<usize> = Action::ALL.iter().map(|a| action_index(*a)).collect();
    t.dedup();
    a.dedup();
    assert_eq!(t, (0..6).collect::<Vec<_>>(), "{FROZEN_RULE}");
    assert_eq!(a, (0..6).collect::<Vec<_>>(), "{FROZEN_RULE}");
    // The wire words are the spec's, each one distinct, and each reads back.
    let words: Vec<&str> = Trigger::ALL.iter().map(|t| t.word()).collect();
    assert_eq!(
        words,
        [
            "turn_end_clean",
            "settled",
            "verdict_changes",
            "verdict_pass",
            "stalled",
            "quota"
        ]
    );
    let words: Vec<&str> = Action::ALL.iter().map(|a| a.word()).collect();
    assert_eq!(
        words,
        [
            "review",
            "forward",
            "close_seat",
            "replace",
            "failover",
            "judge"
        ]
    );
    for t in Trigger::ALL {
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(json, format!("\"{}\"", t.word()));
        assert_eq!(serde_json::from_str::<Trigger>(&json).unwrap(), t);
    }
    for a in Action::ALL {
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(json, format!("\"{}\"", a.word()));
        assert_eq!(serde_json::from_str::<Action>(&json).unwrap(), a);
    }
}

#[test]
fn policy_rows_take_no_conditions_stages_or_new_words() {
    let row = |text: &str| toml::from_str::<Rule>(text);
    assert_eq!(
        row("on = \"stalled\"\nact = \"replace\"\nmax = 1").unwrap(),
        Rule {
            on: Trigger::Stalled,
            act: Action::Replace,
            max: Some(1)
        }
    );
    for bad in [
        "on = \"stalled\"\nact = \"replace\"\nif = \"night\"",
        "on = \"stalled\"\nact = \"replace\"\nstage = 2",
        "on = \"pr_opened\"\nact = \"review\"",
        "on = \"settled\"\nact = \"merge\"",
        "on = \"settled\"\nact = \"run\"\ncommand = \"rm -rf ~\"",
    ] {
        assert!(row(bad).is_err(), "{bad}");
    }
}

fn rule(on: Trigger, act: Action, max: Option<u8>) -> Rule {
    Rule { on, act, max }
}

#[test]
fn policy_profiles_compile_their_bundles() {
    use Action::*;
    use Trigger::*;
    assert!(bundle(Profile::Interactive).is_empty());
    assert_eq!(
        bundle(Profile::Classic),
        vec![
            rule(TurnEndClean, Review, Some(3)),
            rule(Settled, Review, Some(3)),
            rule(VerdictChanges, Forward, Some(3)),
            rule(Settled, CloseSeat, None),
        ]
    );
    assert_eq!(
        bundle(Profile::Unattended),
        vec![
            rule(TurnEndClean, Review, Some(3)),
            rule(VerdictChanges, Forward, Some(3)),
            rule(Settled, CloseSeat, None),
            rule(Stalled, Replace, Some(1)),
            rule(Quota, Failover, Some(2)),
        ]
    );
    for p in [Profile::Interactive, Profile::Classic, Profile::Unattended] {
        assert_eq!(Profile::parse(p.word()).unwrap(), p);
        check(&bundle(p)).unwrap();
    }
    assert!(Profile::parse("turbo").is_err());
    assert_eq!(Profile::Interactive.stored(), None);
    assert_eq!(Profile::Unattended.stored().as_deref(), Some("unattended"));
}

fn place(profile: Option<&str>) -> Place {
    Place {
        profile: profile.map(String::from),
        ..Place::default()
    }
}

#[test]
fn policy_rules_in_force_follow_profile_rows_and_auto() {
    assert!(rules(&place(None)).is_empty(), "absent is interactive");
    assert_eq!(rules(&place(Some("classic"))), bundle(Profile::Classic));
    assert_eq!(
        rules(&place(Some("unattended"))),
        bundle(Profile::Unattended)
    );
    // A word this build does not know: interactive, no policy (fail closed).
    assert!(rules(&place(Some("aggressive"))).is_empty());
    // auto = false: no policy at all (§5.3).
    let off = Place {
        auto: false,
        ..place(Some("unattended"))
    };
    assert!(rules(&off).is_empty() && !drives(&off) && deny_after_ms(&off).is_none());
    // The owner's rows replace the bundle.
    let own = vec![rule(Trigger::VerdictPass, Action::Judge, None)];
    let rows = Place {
        policy: own.clone(),
        ..place(Some("unattended"))
    };
    assert_eq!(rules(&rows), own);
    // Who acts: in live mode (O2-10 switch) classic is driven by policy too; under shadow rollback classic stays with
    // advance.rs while unattended and the owner's rows are policy's.
    assert!(drives(&place(Some("classic"))));
    assert!(!drives_in_shadow(&place(Some("classic"))));
    assert!(!drives(&place(None)));
    assert!(drives(&place(Some("unattended"))));
    assert!(drives_in_shadow(&place(Some("unattended"))));
    assert!(drives(&Place {
        policy: own.clone(),
        ..place(None)
    }));
    assert!(drives_in_shadow(&Place {
        policy: own,
        ..place(None)
    }));
}

#[test]
fn policy_unattended_defaults_deny_after_ten_minutes_and_core_proof() {
    assert_eq!(deny_after_ms(&place(Some("unattended"))), Some(600_000));
    assert_eq!(deny_after_ms(&place(Some("classic"))), None);
    assert_eq!(deny_after_ms(&place(None)), None);
    assert!(core_proof(&place(Some("unattended"))));
    assert!(!core_proof(&place(Some("classic"))));
    assert!(core_proof(&Place {
        proof: "core".into(),
        ..place(None)
    }));
}

#[test]
fn policy_check_refuses_bad_max_and_twice_the_same_row() {
    let r = |max| rule(Trigger::Settled, Action::Review, max);
    assert!(check(&[r(Some(0))]).is_err());
    assert!(check(&[r(Some(MAX_LIMIT + 1))]).is_err());
    assert!(check(&[r(Some(MAX_LIMIT))]).is_ok());
    assert!(check(&[r(None), r(Some(2))]).is_err());
    let many: Vec<Rule> = (0..=ROWS_MAX)
        .map(|i| rule(Trigger::ALL[i % 6], Action::ALL[(i / 6) % 6], None))
        .collect();
    assert!(check(&many).is_err());
}

#[test]
fn policy_u1_turn_end_clean_needs_all_four_facts() {
    let clean = WriterFacts {
        turn_ended: true,
        dirty: false,
        moved: true,
        verdict_at_head: false,
    };
    assert!(turn_end_clean(&clean));
    for broken in [
        WriterFacts {
            turn_ended: false,
            ..clean.clone()
        },
        WriterFacts {
            dirty: true,
            ..clean.clone()
        },
        WriterFacts {
            moved: false,
            ..clean.clone()
        },
        WriterFacts {
            verdict_at_head: true,
            ..clean.clone()
        },
    ] {
        assert!(!turn_end_clean(&broken), "{broken:?}");
    }
}

#[test]
fn policy_plan_acts_once_per_episode_and_stops_at_max() {
    let review = rule(Trigger::TurnEndClean, Action::Review, Some(3));
    let mut tally = vec![];
    for round in 1..=3u8 {
        let fired = [(Trigger::TurnEndClean, format!("w1@rev{round}"))];
        let steps = plan(&[review], &fired, &tally);
        assert_eq!(steps.len(), 1);
        assert!(matches!(steps[0], Step::Act { .. }));
        record(&mut tally, &steps[0], Done::Acted);
        // The same episode again: nothing.
        assert!(plan(&[review], &fired, &tally).is_empty());
    }
    assert_eq!(tally[0].count, 3);
    // A fourth episode: the limit, with its reason, once.
    let fired = [(Trigger::TurnEndClean, "w1@rev4".to_string())];
    let steps = plan(&[review], &fired, &tally);
    let Step::Limit { reason, .. } = &steps[0] else {
        panic!("{steps:?}");
    };
    assert!(reason.contains("limit of 3"), "{reason}");
    record(&mut tally, &steps[0], Done::Acted);
    assert_eq!(tally[0].count, 3, "a limit is no act");
    let fired = [(Trigger::TurnEndClean, "w1@rev5".to_string())];
    assert!(plan(&[review], &fired, &tally).is_empty(), "reported once");
    // A row with no max acts once per episode, without end; a skipped act spends the episode, not the count.
    let close = rule(Trigger::Settled, Action::CloseSeat, None);
    let mut tally = vec![];
    for n in 0..20 {
        let fired = [(Trigger::Settled, format!("rev{n}"))];
        let steps = plan(&[close], &fired, &tally);
        assert_eq!(steps.len(), 1);
        let done = if n % 2 == 0 {
            Done::Acted
        } else {
            Done::Skipped
        };
        record(&mut tally, &steps[0], done);
    }
    assert_eq!(tally[0].count, 10);
    // A trigger no row names does nothing.
    assert!(plan(&[close], &[(Trigger::Quota, "x".into())], &[]).is_empty());
}

#[test]
fn policy_fired_names_each_trigger_with_its_episode() {
    let f = ItemFacts {
        turn_end_clean: Some("w1@abc".into()),
        settled: Some("abc".into()),
        verdict: Some((42, false)),
        stalled: Some("w1@7".into()),
        quota: Some("w1@99".into()),
    };
    let got: Vec<Trigger> = fired(&f).into_iter().map(|(t, _)| t).collect();
    assert_eq!(
        got,
        [
            Trigger::TurnEndClean,
            Trigger::Settled,
            Trigger::VerdictChanges,
            Trigger::Stalled,
            Trigger::Quota
        ]
    );
    let pass = ItemFacts {
        verdict: Some((43, true)),
        ..ItemFacts::default()
    };
    assert_eq!(fired(&pass), [(Trigger::VerdictPass, "43".to_string())]);
    assert!(fired(&ItemFacts::default()).is_empty());
}

#[test]
fn policy_u6_only_a_proved_exit_starts_a_replacement() {
    assert_eq!(
        after_stop(crate::proc_id::Fate::Destroyed),
        AfterStop::StartFollows
    );
    assert_eq!(
        after_stop(crate::proc_id::Fate::Unknown),
        AfterStop::Escalate
    );
}

#[test]
fn policy_u2_settle_gate_blocks_a_dirty_writer_twice_per_revision() {
    let unattended = bundle(Profile::Unattended);
    assert!(gate::settle_gate(true, &unattended, true, 0));
    assert!(gate::settle_gate(true, &unattended, true, 1));
    assert!(
        !gate::settle_gate(true, &unattended, true, 2),
        "2 per revision"
    );
    assert!(
        !gate::settle_gate(true, &unattended, false, 0),
        "clean tree"
    );
    assert!(!gate::settle_gate(false, &unattended, true, 0), "a reader");
    assert!(!gate::settle_gate(true, &[], true, 0), "no policy");
    let no_turn_end = [rule(Trigger::Settled, Action::CloseSeat, None)];
    assert!(!gate::settle_gate(true, &no_turn_end, true, 0));
    let session = format!("u2-{}", crate::store::new_id().unwrap());
    assert!(gate::take_use(&session, "rev1", gate::SETTLE_PER_REVISION));
    assert!(gate::take_use(&session, "rev1", gate::SETTLE_PER_REVISION));
    assert!(!gate::take_use(&session, "rev1", gate::SETTLE_PER_REVISION));
    assert!(
        gate::take_use(&session, "rev2", gate::SETTLE_PER_REVISION),
        "a new revision"
    );
    assert_eq!(
        gate::SETTLE_LINE,
        "Commit or revert your changes, then end the turn."
    );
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
fn a_value_starts_no_other_row_and_no_core_proof() {
    for profile in [None, Some("interactive"), Some("classic")] {
        let plain = place(profile);
        let valued = Place {
            deny_after_min: Some(15),
            ..plain.clone()
        };
        assert_eq!(deny_after_ms(&plain), None, "{profile:?}");
        assert_eq!(deny_after_ms(&valued), Some(15 * 60_000), "{profile:?}");
        assert_eq!(rules(&valued), rules(&plain), "{profile:?}");
        assert_eq!(drives(&valued), drives(&plain), "{profile:?}");
        assert!(!drives_in_shadow(&valued), "{profile:?}");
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

fn task_at(place: &str) -> crate::ledger::Task {
    let mut task: crate::ledger::Task = serde_json::from_value(serde_json::json!({
        "id": "t1", "place": place, "title": "x", "created": 0, "updated": 0
    }))
    .unwrap();
    task.seats = vec![];
    task
}

fn delivered_reviewer() -> crate::ledger::Seat {
    serde_json::from_value(serde_json::json!({
        "session":"r1","name":"Reviewer","role":"reviewer","writes":false,"verdict":true,
        "at":2,"brief_delivery":{"revision":"abc","acked":true,"send":"brief"}
    }))
    .unwrap()
}

fn writer(now: u64) -> WriterView {
    WriterView {
        session: "w1".into(),
        name: "Builder".into(),
        live: true,
        last: now,
        since: now,
        head: Some("abc".into()),
        moved: true,
        ..WriterView::default()
    }
}

#[test]
fn policy_item_facts_derive_the_triggers_from_what_the_core_saw() {
    let now = 10 * 3_600_000;
    let task = task_at("/p");
    // A clean turn end: the writer rests, nothing changed, HEAD moved, no verdict.
    let f = item_facts(&task, Some(&writer(now)), Some("abc"), now);
    assert_eq!(f.turn_end_clean.as_deref(), Some("w1@abc"));
    assert_eq!(f.stalled, None);
    // A dirty tree is no clean turn end, and the core writes nothing for the model.
    let dirty = WriterView {
        dirty: true,
        ..writer(now)
    };
    assert_eq!(
        item_facts(&task, Some(&dirty), Some("x"), now).turn_end_clean,
        None
    );
    // Resting with no clean turn end, quiet past the stall time: stalled.
    let quiet = WriterView {
        dirty: true,
        last: now - crate::liveness::STALL_MS,
        since: now - crate::liveness::STALL_MS,
        ..writer(now)
    };
    assert!(
        item_facts(&task, Some(&quiet), Some("x"), now)
            .stalled
            .is_some()
    );
    // Marked working with no activity for the quiet time: stalled (liveness not proven).
    let silent = WriterView {
        working: true,
        last: now - crate::liveness::QUIET_MS,
        ..writer(now)
    };
    assert!(
        item_facts(&task, Some(&silent), Some("x"), now)
            .stalled
            .is_some()
    );
    // Waiting for the owner is not stalled, and not a turn end.
    let asking = WriterView {
        waits: true,
        last: 0,
        since: 0,
        ..writer(now)
    };
    let f = item_facts(&task, Some(&asking), Some("abc"), now);
    assert!(f.stalled.is_none() && f.turn_end_clean.is_none());
    // At its usage limit: quota.
    let limited = WriterView {
        quota_until: Some(99),
        ..writer(now)
    };
    assert_eq!(
        item_facts(&task, Some(&limited), Some("abc"), now)
            .quota
            .as_deref(),
        Some("w1@99")
    );
    // A verdict at the revision: no clean turn end; a pass settles.
    let mut reviewed = task.clone();
    reviewed.review = Some(crate::ledger::Review {
        revision: "abc".into(),
        pass: true,
        note: String::new(),
        by: "r1".into(),
        name: "Reviewer".into(),
        at: 5,
        lead: false,
    });
    assert!(
        item_facts(&reviewed, None, Some("abc"), now)
            .verdict
            .is_none()
    );
    reviewed.seats.push(delivered_reviewer());
    let f = item_facts(&reviewed, Some(&writer(now)), Some("abc"), now);
    assert_eq!(f.turn_end_clean, None);
    assert_eq!(f.verdict, Some((5, true)));
    assert_eq!(f.settled.as_deref(), Some("abc"));
    // A verdict at an older revision is no verdict now.
    let f = item_facts(&reviewed, Some(&writer(now)), Some("def"), now);
    assert_eq!(f.verdict, None);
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
fn policy_list_names_profile_rows_and_who_acts() {
    let text = listing(&[
        (PathBuf::from("/a"), place(Some("unattended"))),
        (PathBuf::from("/b"), place(Some("classic"))),
        (
            PathBuf::from("/c"),
            Place {
                auto: false,
                ..place(None)
            },
        ),
    ]);
    assert!(text.contains("/a: profile unattended (bundle)"), "{text}");
    assert!(text.contains("  stalled → replace (max 1)"), "{text}");
    assert!(text.contains("refused after 10 min"), "{text}");
    assert!(
        text.contains("/b: profile classic (bundle)\n  turn_end_clean → review (max 3)"),
        "{text}"
    );
    assert!(
        text.contains("/c: profile interactive (bundle)\n  auto-advance is off"),
        "{text}"
    );
    assert!(listing(&[]).contains("interactive"));
}

#[test]
fn the_list_names_the_refusal_where_a_value_starts_it() {
    let one = |auto| {
        let valued = Place {
            auto,
            deny_after_min: Some(15),
            ..place(None)
        };
        listing(&[(PathBuf::from("/a"), valued)])
    };
    let line = "a waiting permission or outward request is refused after 15 min, never allowed";
    assert!(one(true).contains(line), "{}", one(true));
    assert!(!one(false).contains(line), "{}", one(false));
    assert!(one(false).contains("nothing is refused by time"));
}

#[test]
fn the_list_says_that_no_other_policy_runs_beside_a_refusal() {
    let valued = Place {
        deny_after_min: Some(15),
        ..place(None)
    };
    let text = listing(&[(PathBuf::from("/a"), valued)]);
    assert!(!text.contains("no policy runs"), "{text}");
    assert!(
        text.ends_with("never allowed\n  no other policy runs"),
        "{text}"
    );
    let text = listing(&[(PathBuf::from("/a"), place(None))]);
    assert!(text.ends_with("  no policy runs"), "{text}");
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
fn policy_classic_migration_marks_only_auto_team_or_strict_places_without_a_profile() {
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
    // A ledger this build made is never migrated: a new place has no profile (interactive).
    assert_eq!(profile("/team"), None);
    // A ledger file from before profiles (no marker): read as migrated, with no write of its own.
    let file = h.join("ledger.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["classic_migrated"], true);
    assert_eq!(raw["defaults_v3_migrated"], true);
    raw.as_object_mut().unwrap().remove("classic_migrated");
    raw.as_object_mut().unwrap().remove("defaults_v3_migrated");
    let old = serde_json::to_vec_pretty(&raw).unwrap();
    std::fs::write(&file, &old).unwrap();
    assert_eq!(profile("/team").as_deref(), Some("classic"));
    assert_eq!(profile("/strict").as_deref(), Some("classic"));
    assert_eq!(profile("/solo"), None);
    assert_eq!(profile("/auto"), None);
    assert_eq!(profile("/off"), None, "auto off: no policy");
    assert_eq!(profile("/chosen").as_deref(), Some("unattended"));
    assert_eq!(std::fs::read(&file).unwrap(), old, "a read writes nothing");
    // The next write stores both; the owner's later interactive is never marked again.
    set("/team", &|p| p.profile = None);
    assert_eq!(profile("/team"), None);
    assert_eq!(profile("/strict").as_deref(), Some("classic"));
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["classic_migrated"], true);
    assert_eq!(raw["defaults_v3_migrated"], true);
    // No project file is written: the places here are not even folders.
    assert!(!PathBuf::from("/team/.nunchiro/playbook.toml").exists());
    let _ = std::fs::remove_dir_all(h);
}

#[test]
fn policy_playbook_rows_are_only_a_proposal_until_the_owner_says_yes() {
    let project = home("playbook");
    let rules_now = place(Some("unattended"));
    crate::playbook::written(&project, &rules_now);
    let file = crate::playbook::path(&project);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("[[policy]]"), "no rows: the bundle");
    let edit = format!(
        "{text}\n[[policy]]\non = \"verdict_pass\"\nact = \"judge\"\n\n[[policy]]\non = \"stalled\"\nact = \"replace\"\nmax = 1\n"
    );
    std::fs::write(&file, &edit).unwrap();
    // The edit is a proposal: the rules in force are unchanged until the card's yes applies it.
    let proposed = crate::playbook::edited(&project, &rules_now).unwrap();
    let next = proposed.next.unwrap();
    assert!(rules_now.policy.is_empty());
    assert_eq!(next.policy.len(), 2);
    assert!(
        crate::playbook::change_list(&rules_now, &next)
            .iter()
            .any(|c| c.starts_with("policy")),
        "the card names the rows"
    );
    assert_eq!(crate::playbook::approved(&rules_now, &edit).unwrap(), next);
    // Written back from the rules in force, the rows read again as the same rules.
    crate::playbook::written(&project, &next);
    assert!(crate::playbook::edited(&project, &next).is_none());
    // A row with a condition, a new word, or a row twice does not read: no card can apply it.
    for bad in [
        "[[policy]]\non = \"settled\"\nact = \"review\"\nwhen = \"night\"\n",
        "[[policy]]\non = \"settled\"\nact = \"deploy\"\n",
        "[[policy]]\non = \"settled\"\nact = \"review\"\n[[policy]]\non = \"settled\"\nact = \"review\"\n",
    ] {
        std::fs::write(&file, bad).unwrap();
        assert!(
            crate::playbook::edited(&project, &next)
                .unwrap()
                .next
                .is_err(),
            "{bad}"
        );
    }
    let _ = std::fs::remove_dir_all(project);
}

#[test]
fn policy_moa_graft_unattended_table_rejects_depth_and_honors_deny_after_min() {
    let project = home("unattended-table");
    let rules_now = place(Some("unattended"));
    crate::playbook::written(&project, &rules_now);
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
    crate::playbook::written(&project, &next);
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
fn policy_mf5_an_unread_tree_is_never_a_clean_turn_end_and_never_closes() {
    let now = 10 * 3_600_000;
    let task = task_at("/p");
    // git did not answer: no HEAD read, so no clean turn end even with every other fact clean.
    let unread = WriterView {
        head: None,
        ..writer(now)
    };
    assert_eq!(
        item_facts(&task, Some(&unread), Some("abc"), now).turn_end_clean,
        None
    );
    // A folder git cannot read is dirty; a clean repository is not, until a tracked file changes.
    let dir = home("mf5-tree");
    assert!(act::tree_dirty(&dir), "no repository: fail closed");
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    git(&["init", "-q"]);
    std::fs::write(dir.join("a.txt"), "1").unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-qm", "one"]);
    assert!(!act::tree_dirty(&dir));
    std::fs::write(dir.join("a.txt"), "2").unwrap();
    assert!(act::tree_dirty(&dir));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn policy_sf7_close_seat_keeps_keep_open_coordinator_lead_children_and_dirty_seats() {
    let rests = act::SeatNow {
        resting: true,
        ..act::SeatNow::default()
    };
    assert!(act::closable(&rests));
    for (what, seat) in [
        (
            "working",
            act::SeatNow {
                resting: false,
                ..rests
            },
        ),
        (
            "keep-open",
            act::SeatNow {
                keep_open: true,
                ..rests
            },
        ),
        (
            "dirty tree",
            act::SeatNow {
                dirty: true,
                ..rests
            },
        ),
        (
            "coordinator",
            act::SeatNow {
                coordinator: true,
                ..rests
            },
        ),
        (
            "lead",
            act::SeatNow {
                lead: true,
                ..rests
            },
        ),
        (
            "children run",
            act::SeatNow {
                children: true,
                ..rests
            },
        ),
    ] {
        assert!(!act::closable(&seat), "{what} closed");
    }
}

#[test]
fn policy_mf6_a_failed_action_is_retried_then_stops_and_raises() {
    let review = rule(Trigger::TurnEndClean, Action::Review, Some(3));
    let fired = [(Trigger::TurnEndClean, "w1@rev1".to_string())];
    let mut tally = vec![];
    for n in 1..ERR_TRIES {
        let steps = plan(&[review], &fired, &tally);
        assert_eq!(steps.len(), 1, "try {n}: the same episode is tried again");
        assert!(!record(&mut tally, &steps[0], Done::Failed));
    }
    let steps = plan(&[review], &fired, &tally);
    assert!(
        record(&mut tally, &steps[0], Done::Failed),
        "the last try raises"
    );
    assert_eq!(tally[0].count, 0, "a failure is no act");
    let next = [(Trigger::TurnEndClean, "w1@rev2".to_string())];
    assert!(
        plan(&[review], &next, &tally).is_empty(),
        "stopped: no loop on new episodes"
    );
    // A success clears the failures.
    let mut tally = vec![];
    let steps = plan(&[review], &fired, &tally);
    record(&mut tally, &steps[0], Done::Failed);
    record(&mut tally, &steps[0], Done::Acted);
    assert_eq!((tally[0].errors, tally[0].count), (0, 1));
    // A judge's failure raises at once.
    let judge = rule(Trigger::VerdictPass, Action::Judge, None);
    let fired = [(Trigger::VerdictPass, "5".to_string())];
    let mut tally = vec![];
    let steps = plan(&[judge], &fired, &tally);
    assert!(record(&mut tally, &steps[0], Done::Failed));
}

#[test]
fn policy_mf6_an_unread_revision_never_settles_an_item_with_a_worktree() {
    let mut task = task_at("/p");
    task.signal = Some(crate::ledger::Signal::new(
        "w1",
        crate::ledger::SignalOutcome::Done,
        None,
        "done",
        1,
    ));
    assert_eq!(
        item_facts(&task, None, None, 1).settled.as_deref(),
        Some("none")
    );
    task.worktrees = vec![PathBuf::from("/p/w")];
    assert_eq!(
        item_facts(&task, None, None, 1).settled,
        None,
        "git did not answer"
    );
    assert_eq!(
        item_facts(&task, None, Some("abc"), 1).settled.as_deref(),
        Some("abc")
    );
}

#[test]
fn policy_sf5_classic_migration_covers_places_known_only_by_their_tasks() {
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
    assert_eq!(
        ledger.place(&PathBuf::from("/plain")).profile.as_deref(),
        Some("classic")
    );
    let _ = std::fs::remove_dir_all(h);
}

#[test]
fn policy_sf2_moved_counts_from_the_seat_start_commit() {
    let dir = home("sf2-moved");
    let git = |args: &[&str]| -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&["init", "-q"]);
    std::fs::write(dir.join("a.txt"), "1").unwrap();
    git(&["add", "a.txt"]);
    git(&["commit", "-qm", "one"]);
    let start = git(&["rev-parse", "HEAD"]);
    // A writer working in the place itself: with its start commit the pass can tell.
    assert!(
        !run::moved(&dir, &dir, Some(&start)),
        "no commit since the start"
    );
    std::fs::write(dir.join("a.txt"), "2").unwrap();
    git(&["commit", "-qam", "two"]);
    assert!(run::moved(&dir, &dir, Some(&start)));
    // A worktree that branched ahead of the place's HEAD has not moved until it commits itself.
    let head = git(&["rev-parse", "HEAD"]);
    assert!(!run::moved(&dir, Path::new("/elsewhere"), Some(&head)));
    // No start commit recorded: the place itself never reads moved.
    assert!(!run::moved(&dir, &dir, None));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn policy_mf4_a_replacement_starts_only_on_a_proved_exit_and_never_over_the_owner() {
    use crate::proc_id::Fate;
    use act::FollowUp;
    let p = PendingReplace {
        old: "w1".into(),
        name: "Builder".into(),
        kind: None,
        proc_id: None,
        at: 1_000,
    };
    assert_eq!(
        act::follow_up(&p, Fate::Destroyed, false, 1_000),
        FollowUp::Start
    );
    assert_eq!(
        act::follow_up(&p, Fate::Unknown, false, 1_000),
        FollowUp::Wait
    );
    assert!(matches!(
        act::follow_up(&p, Fate::Unknown, false, 1_000 + act::STOP_PROOF_MS),
        FollowUp::Escalate(_)
    ));
    assert!(matches!(
        act::follow_up(&p, Fate::Destroyed, true, 1_000),
        FollowUp::Drop(_)
    ));
}

/// MF-4: the process group of a stopped agent is read, not assumed: a live member reads live, none reads ended.
#[test]
fn policy_mf4_the_process_group_is_read_not_assumed() {
    use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("30")
        .process_group(0)
        .spawn()
        .unwrap();
    let pgid = child.id() as i32;
    assert_eq!(crate::holder::local::group_live(pgid), Some(true));
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(crate::holder::local::group_live(pgid), Some(false));
}

#[test]
fn policy_r2_mf1_commit_follows_seat_enforces_custody_closed_one_writer_and_seats_cap() {
    let h = home("r2-mf1");
    let ledger = crate::ledger::Ledger::open(&h);
    let place_dir = h.join("proj");
    std::fs::create_dir_all(&place_dir).unwrap();
    let (task, _) = ledger
        .make(&place_dir, None, "Replace safety", &[], false, 1)
        .unwrap();
    let make_seat = |id: &str| crate::ledger::Seat {
        session: id.into(),
        name: id.into(),
        role: "builder".into(),
        writes: true,
        briefed: true,
        worktree: None,
        at: 10,
        bot: None,
        family: None,
        kind: None,
        follows: Some("w0".into()),
        brief_delivery: None,
        briefed_by: Some(crate::ledger::BriefBy::Core),
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    };
    // 1. Live concurrent writer refuses commit via one_writer.
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(make_seat("w-other"));
            Ok(true)
        })
        .unwrap();
    assert!(
        act::commit_follows_seat_with_live(&ledger, &task.id, make_seat("w2"), &|id| {
            id == "w-other"
        })
        .is_err()
    );
    // 2. Owner custody refuses commit.
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.custody.holder = crate::ledger::CustodyHolder::Owner;
            Ok(true)
        })
        .unwrap();
    assert!(
        act::commit_follows_seat_with_live(&ledger, &task.id, make_seat("w2"), &|_| false).is_err()
    );
    // 2b. Closed task refuses commit even when custody is agent.
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.custody.holder = crate::ledger::CustodyHolder::Agent;
            t.closed = Some(crate::ledger::Closed {
                at: 99,
                how: "done".into(),
                open_work: false,
            });
            Ok(true)
        })
        .unwrap();
    assert!(
        act::commit_follows_seat_with_live(&ledger, &task.id, make_seat("w2"), &|_| false).is_err()
    );
    // 3. Reopening and filling SEATS_KEPT with live reader seats refuses without evicting any live seat.
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.closed = None;
            t.seats.clear();
            for i in 0..crate::ledger::SEATS_KEPT {
                let mut reader = make_seat(&format!("old-{i}"));
                reader.writes = false;
                t.seats.push(reader);
            }
            Ok(true)
        })
        .unwrap();
    assert!(
        act::commit_follows_seat_with_live(&ledger, &task.id, make_seat("w2"), &|_| true).is_err()
    );
    // 4. With ended seats at SEATS_KEPT capacity, commit evicts the oldest ended seat cleanly.
    act::commit_follows_seat_with_live(&ledger, &task.id, make_seat("w2"), &|_| false).unwrap();
    let after = ledger.list().unwrap();
    let saved = after.iter().find(|t| t.id == task.id).unwrap();
    assert_eq!(saved.seats.len(), crate::ledger::SEATS_KEPT);
    assert_eq!(saved.seats.last().unwrap().session, "w2");
    assert!(!saved.seats.iter().any(|s| s.session == "old-0"));
    let _ = std::fs::remove_dir_all(h);
}

#[test]
fn policy_verdict_complete_reviewer_does_not_block_next_review_round() {
    let mut task = task_at("/p");
    let reviewer = |id: &str| crate::ledger::Seat {
        session: id.into(),
        name: id.into(),
        role: "reviewer".into(),
        writes: false,
        briefed: true,
        worktree: None,
        at: 10,
        bot: None,
        family: None,
        kind: None,
        follows: None,
        brief_delivery: None,
        briefed_by: Some(crate::ledger::BriefBy::Core),
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    };
    task.seats.push(reviewer("r1"));
    // Un-verdicted live reviewer blocks starting another reviewer.
    assert!(act::reviewer_active(&task, |id| id == "r1"));
    // Once r1 records a changes verdict, resting r1 must not block starting round-2 reviewer r2.
    task.review = Some(crate::ledger::Review {
        revision: "rev1".into(),
        pass: false,
        note: "fix it".into(),
        by: "r1".into(),
        name: "Reviewer".into(),
        at: 20,
        lead: false,
    });
    task.fixers.push("r1".into());
    assert!(!act::reviewer_active(&task, |id| id == "r1"));
    // A newly started round-2 reviewer r2 without a verdict yet DOES block duplicate starts.
    task.seats.push(reviewer("r2"));
    assert!(act::reviewer_active(&task, |id| id == "r1" || id == "r2"));
}

/// O2-11 (Phase 3 default flip): an existing pre-M2 `ledger.json` place with `"seats": "ask"` and `"way": "team"`
/// (and no `classic_migrated`) keeps `seats == "ask"` and migrates to `profile == Some("classic")` with `live_rules`
/// equal to the `classic` bundle (and an unstored task-only pre-M2 place does too), while a brand-new place defaults
/// to `seats == "auto"` and `profile == None` (`live_rules` empty).
#[test]
fn o2_11_pre_m2_place_keeps_ask_and_classic_while_new_place_defaults_to_auto_and_interactive() {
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
    assert_eq!(explicit.profile.as_deref(), Some("classic"));
    assert_eq!(live_rules(&explicit), bundle(Profile::Classic));

    let implicit = ledger.place(Path::new("/legacy-implicit"));
    assert_eq!(implicit.seats, "ask");
    assert_eq!(implicit.profile.as_deref(), Some("classic"));
    assert_eq!(live_rules(&implicit), bundle(Profile::Classic));

    let brand_new = ledger.place(Path::new("/brand-new"));
    assert_eq!(brand_new.seats, "auto");
    assert_eq!(brand_new.profile, None);
    assert!(live_rules(&brand_new).is_empty());

    let _ = std::fs::remove_dir_all(h);
}

/// MUST-FIX 1 Case (a): a Phase 2 ledger (`classic_migrated: true`, no `defaults_v3_migrated`) with
/// task-only (`/p`) and hosted-only (`/h`) places absent from `places` must preserve `seats == "ask"`
/// and migrate to `profile == Some("classic")` (`live_rules` == `classic` bundle), while a brand-new
/// place still defaults to `seats == "auto"` and `interactive`.
#[test]
fn o2_11_phase2_ledger_task_and_hosted_only_places_keep_ask_and_classic() {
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
        assert_eq!(
            p.profile.as_deref(),
            Some("classic"),
            "{existing} must migrate to classic"
        );
        assert_eq!(live_rules(&p), bundle(Profile::Classic), "{existing}");
    }

    let fresh = ledger.place(Path::new("/brand-new"));
    assert_eq!(fresh.seats, "auto");
    assert_eq!(fresh.profile, None);
    assert!(live_rules(&fresh).is_empty());

    let _ = std::fs::remove_dir_all(h);
}

/// MUST-FIX 1 Case (b): a Phase 2 ledger (`classic_migrated: true`, no `defaults_v3_migrated`) with
/// stored places (`profile: None`) whose `way` is `team`/`strict` or `review_paths` is non-empty
/// must migrate to `profile == Some("classic")` (`live_rules` == `classic` bundle). Once written
/// (`defaults_v3_migrated: true`), an owner explicitly setting `interactive` (`profile: None`) stays
/// `interactive` and is never re-migrated, while a brand-new place defaults to `auto` + `interactive`.
#[test]
fn o2_11_phase2_ledger_stored_places_migrate_to_classic_and_stay_interactive_once_cleared() {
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
    assert_eq!(q.profile.as_deref(), Some("classic"));
    assert_eq!(live_rules(&q), bundle(Profile::Classic));

    let r = ledger.place(Path::new("/r"));
    assert_eq!(r.seats, "ask");
    assert_eq!(r.profile.as_deref(), Some("classic"));
    assert_eq!(live_rules(&r), bundle(Profile::Classic));

    let solo = ledger.place(Path::new("/solo"));
    assert_eq!(solo.seats, "ask");
    assert_eq!(solo.profile, None);
    assert!(live_rules(&solo).is_empty());

    let off = ledger.place(Path::new("/off"));
    assert_eq!(off.seats, "ask");
    assert_eq!(off.profile, None);
    assert!(live_rules(&off).is_empty());

    // Owner explicitly sets /q back to interactive (`profile: None`): persisted with defaults_v3_migrated.
    ledger
        .set_rule(Path::new("/q"), |p| {
            p.profile = None;
            Ok(())
        })
        .unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(raw["classic_migrated"], true);
    assert_eq!(raw["defaults_v3_migrated"], true);

    // Re-reading never re-migrates /q back to classic; /r remains classic; brand-new defaults to auto + interactive.
    let q_after = ledger.place(Path::new("/q"));
    assert_eq!(q_after.seats, "ask");
    assert_eq!(q_after.profile, None);
    assert!(live_rules(&q_after).is_empty());

    let r_after = ledger.place(Path::new("/r"));
    assert_eq!(r_after.profile.as_deref(), Some("classic"));
    assert_eq!(live_rules(&r_after), bundle(Profile::Classic));

    let fresh = ledger.place(Path::new("/fresh"));
    assert_eq!(fresh.seats, "auto");
    assert_eq!(fresh.profile, None);
    assert!(live_rules(&fresh).is_empty());

    let _ = std::fs::remove_dir_all(h);
}

#[test]
fn policy_settled_pass_and_transport_held_writer_never_trigger_stalled() {
    let now = 10 * 3_600_000;
    let mut task = task_at("/p");
    task.review = Some(crate::ledger::Review {
        revision: "abc".into(),
        pass: true,
        note: "looks good".into(),
        by: "r1".into(),
        name: "Reviewer".into(),
        at: now - 2 * crate::liveness::STALL_MS,
        lead: false,
    });
    task.seats.push(delivered_reviewer());
    // Passed review at current revision with no explicit `task settle` signal: writer must never read stalled.
    let resting_after_pass = WriterView {
        last: now - crate::liveness::STALL_MS - 1_000,
        since: now - crate::liveness::STALL_MS - 1_000,
        ..writer(now)
    };
    assert_eq!(
        item_facts(&task, Some(&resting_after_pass), Some("abc"), now).stalled,
        None
    );

    // Unsettled task whose writer has a transport hold (e.g. ComposerDraft): must never read stalled.
    let open_task = task_at("/p");
    let held_writer = WriterView {
        dirty: true,
        held: true,
        last: now - crate::liveness::STALL_MS - 1_000,
        since: now - crate::liveness::STALL_MS - 1_000,
        ..writer(now)
    };
    assert_eq!(
        item_facts(&open_task, Some(&held_writer), Some("abc"), now).stalled,
        None
    );
}

#[test]
fn board_review_only_live_pending_reviewers_prevent_duplicates() {
    let mut task = task_at("/p");
    task.seats.push(
        serde_json::from_value(serde_json::json!({
            "session":"reader","name":"Reader","role":"reviewer","writes":false,"verdict":true,
            "at":2,"brief_delivery":{"revision":"current","acked":false}
        }))
        .unwrap(),
    );
    assert!(act::reviewer_active(&task, |_| true));
    assert!(!act::reviewer_active(&task, |_| false));
}
