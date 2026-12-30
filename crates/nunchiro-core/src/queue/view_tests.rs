use super::view::*;
use super::*;

fn owner_item(ask: OwnerAsk) -> Decision {
    Decision {
        id: "i1".into(),
        session_id: "s1".into(),
        scope: "owner".into(),
        kind: Kind::Owner,
        text: "the core's sentence".into(),
        choices: vec![],
        sources: BTreeSet::new(),
        observed_at: 5,
        actionable: true,
        reconciled: false,
        hook_event_id: None,
        screen_text: None,
        owner: Some(ask),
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

fn outward() -> OwnerAsk {
    OwnerAsk::Outward {
        tool: "mcp__mail__send".into(),
        args: json!({"to": ["a@example.com"]}),
        source: None,
        new_domains: vec![],
        from: "Chief".into(),
        hash: "h-exact".into(),
        yes_at: None,
        lines: vec![crate::outbox::Line {
            label: "To".into(),
            value: "a@example.com".into(),
        }],
        effect: None,
        effect_id: None,
    }
}

#[test]
fn phone_tier_covers_every_owner_kind() {
    let listed: Vec<&str> = PHONE_TIERS.iter().map(|(k, _)| *k).collect();
    for kind in super::owner::OWNER_KINDS {
        assert!(listed.contains(kind), "{kind}: no phone tier");
    }
    for kind in [
        "lead_accounts",
        "setup",
        "codex_reset",
        "trigger",
        "playbook",
        "bot",
        "session_close",
        "seal_agent_browser",
    ] {
        assert!(listed.contains(&kind), "{kind}: not listed by name");
    }
    // Each kind once, and each a real kind (a unit kind reads from its tag alone; the others fail on a missing field,
    // never as an unknown variant).
    let mut sorted = listed.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), listed.len());
    for kind in &listed {
        let read = serde_json::from_value::<OwnerAsk>(json!({ "type": kind }));
        assert!(
            read.as_ref().is_ok_and(|a| *a != OwnerAsk::Unknown)
                || read.is_err_and(|e| e.to_string().contains("missing field")),
            "{kind}: not a kind"
        );
    }
    assert_eq!(phone_tier("a_kind_added_later"), PhoneTier::T3b);
    assert_eq!(phone_tier("role"), PhoneTier::T3b);
    assert_eq!(phone_tier("item_ask"), PhoneTier::T1);
    assert_eq!(phone_tier("outward"), PhoneTier::T2);
}

#[test]
fn unknown_shape_and_tier_and_action_read_closed() {
    let v: Shape = serde_json::from_value(json!("hologram")).unwrap();
    assert_eq!(v, Shape::Unknown);
    let t: Tier = serde_json::from_value(json!("blink")).unwrap();
    assert_eq!(t, Tier::MacOnly);
    let a: Action = serde_json::from_value(json!({"type": "teleport"})).unwrap();
    assert_eq!(a, Action::Unknown);
    // An ask of a kind this build does not know: cancel only, on the Mac only.
    let view = view(&owner_item(OwnerAsk::Unknown), &Device::MAC);
    assert_eq!((view.shape, view.tier), (Shape::Unknown, Tier::MacOnly));
    assert_eq!(view.actions, [Action::No]);
}

#[test]
fn item_ask_is_a_reply_with_chips_and_words() {
    let ask = OwnerAsk::ItemAsk {
        source: None,
        task: "t7".into(),
        title: "Pick".into(),
        place: "/p".into(),
        ask_id: "ask-1".into(),
        text: "Which way?".into(),
        options: vec!["Left".into(), "Middle".into(), "Right".into()],
        by: "s1".into(),
    };
    let v = view(&owner_item(ask), &Device::MAC);
    assert_eq!((v.shape, v.tier), (Shape::Reply, Tier::Tap));
    assert_eq!(v.title, "Task t7 (Pick) asks you:");
    assert_eq!(v.says.as_deref(), Some("Which way?"));
    assert_eq!(
        v.actions[2],
        Action::Choose {
            index: 2,
            label: "Right".into()
        }
    );
    assert_eq!(v.actions.last(), Some(&Action::Words { index: None }));
    assert!(!v.actions.contains(&Action::Yes));
    assert_eq!(v.blocks.as_deref(), Some("s1"));
    assert_eq!(v.kind, "item_ask");
}

#[test]
fn watch_device_never_receives_outward_evidence_or_yes() {
    let item = owner_item(outward());
    let mac = view(&item, &Device::MAC);
    assert_eq!(mac.evidence.as_deref(), Some("h-exact"));
    assert!(mac.actions.contains(&Action::Yes));
    assert_eq!(
        (mac.undo_ms, mac.expires_ms),
        (Some(10_000), Some(5 + 86_400_000))
    );
    let phone = view(&item, &Device::PAIRED);
    assert_eq!(phone.evidence, None);
    assert_eq!(phone.actions, [Action::HandleOnMac]);
    assert!(
        !phone
            .body
            .iter()
            .any(|b| matches!(b, Block::Witness { .. }))
    );
    // The whole wire, not just the fields: the exact hash never appears.
    assert!(!serde_json::to_string(&phone).unwrap().contains("h-exact"));
    // The same ask keeps one id and one bound on every device.
    assert_eq!((mac.id, mac.bound), (phone.id, phone.bound));
}

#[test]
fn a_session_question_is_a_reply_and_a_dialog_stays_on_the_mac() {
    let mut q = owner_item(OwnerAsk::Unknown);
    q.owner = None;
    q.kind = Kind::Question;
    q.text = "Pick a color".into();
    q.choices = vec![Choice {
        label: "Red".into(),
        keys: vec!["1".into()],
        changes_settings: false,
    }];
    let v = view(&q, &Device::PAIRED);
    assert_eq!(v.shape, Shape::Reply);
    assert_eq!(v.says.as_deref(), Some("Pick a color"));
    assert_eq!(
        v.actions[0],
        Action::Choose {
            index: 0,
            label: "Red".into()
        }
    );
    q.kind = Kind::Dialog;
    assert_eq!(view(&q, &Device::PAIRED).actions, [Action::HandleOnMac]);
    // A bound moves when the state it describes moves.
    let before = view(&q, &Device::MAC).bound;
    q.text = "Pick a colour".into();
    assert_ne!(view(&q, &Device::MAC).bound, before);
}

#[test]
fn watch_device_snapshot_never_carries_the_outward_hash() {
    let owner = vec![owner_item(outward())];
    let mac = legacy_for(owner.clone(), &Device::MAC);
    assert!(serde_json::to_string(&mac).unwrap().contains("h-exact"));
    let paired = legacy_for(owner.clone(), &Device::PAIRED);
    // The raw call depends on outbox scope, not on the device being a Mac: a Mac without that scope reads none.
    let no_outbox = Device {
        mac: true,
        outbox: false,
    };
    assert!(legacy_for(owner.clone(), &no_outbox).is_empty());
    let asks = all(&[], &owner, &Device::PAIRED);
    let wire = serde_json::to_string(&(paired, asks)).unwrap();
    // Neither the hash nor what it hashes (the exact tool and arguments): a device could compute the hash from those.
    for exact in ["h-exact", "mcp__mail__send", "\"args\""] {
        assert!(!wire.contains(exact), "{exact}: {wire}");
    }
}

#[test]
fn a_snapshot_is_built_for_the_device_that_reads_it() {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-view-snapshot-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&home).unwrap();
    let mut sessions = crate::sessions::Sessions::open(&home).unwrap();
    sessions.queue.ask_owner("s1", outward()).unwrap();
    let read = |dev: &Device| match sessions.snapshot(dev) {
        Ok(crate::api::Reply::Snapshot {
            owner_decisions,
            asks,
            ..
        }) => (owner_decisions, asks),
        other => panic!("{other:?}"),
    };
    let (owner, asks) = read(&Device::MAC);
    assert_eq!(owner.len(), 1);
    assert!(asks[0].actions.contains(&Action::Yes));
    // A paired device gets no raw owner item and the paired projection only.
    let (owner, asks) = read(&Device::PAIRED);
    assert!(owner.is_empty());
    assert_eq!(asks[0].actions, [Action::HandleOnMac]);
    let wire = serde_json::to_string(&asks).unwrap();
    for exact in ["h-exact", "mcp__mail__send", "\"args\""] {
        assert!(!wire.contains(exact), "{exact}: {wire}");
    }
    let _ = std::fs::remove_dir_all(home);
}

fn session_prompt(kind: Kind, rows: &[(&str, bool)]) -> Decision {
    let mut d = owner_item(OwnerAsk::Unknown);
    d.owner = None;
    d.kind = kind;
    d.choices = rows
        .iter()
        .map(|(label, settings)| Choice {
            label: (*label).into(),
            keys: vec![],
            changes_settings: *settings,
        })
        .collect();
    d
}

#[test]
fn a_session_chip_carries_its_index_in_the_full_choices() {
    let d = session_prompt(
        Kind::Dialog,
        &[
            ("Yes, and don't ask again", true),
            ("A", false),
            ("B", false),
        ],
    );
    let v = view(&d, &Device::MAC);
    let chips: Vec<_> = v
        .actions
        .iter()
        .filter(|a| matches!(a, Action::Choose { .. }))
        .collect();
    assert_eq!(
        chips,
        [
            &Action::Choose {
                index: 1,
                label: "A".into()
            },
            &Action::Choose {
                index: 2,
                label: "B".into()
            },
        ]
    );
}

#[test]
fn a_session_question_free_text_row_is_words_with_its_index() {
    let d = session_prompt(
        Kind::Question,
        &[("Red", false), ("Type something.", false)],
    );
    let v = view(&d, &Device::MAC);
    assert_eq!(
        v.actions,
        [
            Action::Choose {
                index: 0,
                label: "Red".into()
            },
            Action::Words { index: Some(1) },
            Action::No,
        ]
    );
}

#[test]
fn no_yes_of_any_shape_reaches_a_device_without_outbox() {
    let ask = OwnerAsk::GoalEnd {
        place: "/p".into(),
        goal: "Ship it".into(),
        at: 1,
        started: None,
    };
    let v = view(
        &owner_item(ask),
        &Device {
            mac: true,
            outbox: false,
        },
    );
    assert_eq!(v.shape, Shape::Reply);
    assert!(!v.actions.contains(&Action::Yes), "{:?}", v.actions);
}

fn schedule(change: &str) -> OwnerAsk {
    serde_json::from_value(json!({
        "type": "schedule",
        "change": change,
        "run": {"kind": "claude", "project": "/p"},
        "when": {"at": "09:00"},
        "place": "/p",
        "line": "Every day at 09:00",
    }))
    .unwrap()
}

#[test]
fn a_schedule_tier_follows_its_change() {
    let tier = |change| view(&owner_item(schedule(change)), &Device::MAC).tier;
    assert_eq!(tier("add"), Tier::StepUp);
    assert_eq!(tier("resume"), Tier::StepUp);
    assert_eq!(tier("pause"), Tier::Tap);
    assert_eq!(tier("remove"), Tier::MacOnly);
    assert_eq!(tier("edit"), Tier::MacOnly);
    assert_eq!(tier("a_change_added_later"), Tier::MacOnly);
}

#[test]
fn a_snapshot_with_an_unknown_block_reads() {
    let mut ask = serde_json::to_value(view(&owner_item(outward()), &Device::MAC)).unwrap();
    ask["body"] = json!([{"type": "hologram", "beam": 3}, {"type": "text", "text": "hi"}]);
    let snapshot = json!({"type": "snapshot", "sessions": [], "asks": [ask]});
    let reply: crate::api::Reply = serde_json::from_value(snapshot).unwrap();
    let crate::api::Reply::Snapshot { asks, .. } = reply else {
        panic!("not a snapshot")
    };
    assert_eq!(
        asks[0].body,
        [Block::Unknown, Block::Text { text: "hi".into() }]
    );
}

#[test]
fn an_unknown_ask_says_answer_it_on_a_supported_mac() {
    let v = view(&owner_item(OwnerAsk::Unknown), &Device::MAC);
    assert_eq!(v.title, super::owner::UNKNOWN_ASK);
}

/// A witnessed Step, a Lease and a pay hand-off are the Mac's: a paired device gets no yes and no Step evidence, and a
/// pay hand-off has no yes on any device.
#[test]
fn step_lease_and_pay_are_mac_only_and_pay_has_no_yes() {
    let step: OwnerAsk = serde_json::from_value(json!({
        "type": "step", "space": "s1", "verb": {"verb": "click", "index": 4}, "label": "Send",
        "url": "https://mail.example.com/", "shot": "ab", "state": "state-hash",
    }))
    .unwrap();
    let lease: OwnerAsk =
        serde_json::from_value(json!({"type": "lease", "space": "s1", "host": "example.com"}))
            .unwrap();
    let pay: OwnerAsk = serde_json::from_value(json!({
        "type": "handoff", "space": "s1", "reason": "pay", "label": "Buy", "host": "shop.example.com",
        "link": "https://shop.example.com/cart",
    }))
    .unwrap();
    let mac = view(&owner_item(step.clone()), &Device::MAC);
    assert_eq!((mac.shape, mac.tier), (Shape::Confirm, Tier::MacOnly));
    assert_eq!(mac.actions, [Action::Yes, Action::No, Action::TakeControl]);
    assert_eq!(mac.evidence.as_deref(), Some("state-hash"));
    let mac = view(&owner_item(lease.clone()), &Device::MAC);
    assert_eq!((mac.shape, mac.tier), (Shape::Confirm, Tier::MacOnly));
    assert_eq!(mac.actions, [Action::Yes, Action::No]);
    let mac = view(&owner_item(pay.clone()), &Device::MAC);
    assert_eq!((mac.shape, mac.tier), (Shape::Handoff, Tier::MacOnly));
    assert_eq!(mac.actions, [Action::OpenLink, Action::No]);
    for ask in [step, lease, pay] {
        let item = owner_item(ask);
        let phone = view(&item, &Device::PAIRED);
        assert_eq!(phone.actions, [Action::HandleOnMac], "{}", phone.kind);
        assert_eq!(phone.evidence, None);
        assert!(
            !serde_json::to_string(&phone)
                .unwrap()
                .contains("state-hash")
        );
        // Not even a Mac without outbox scope gets a yes.
        let no_outbox = Device {
            mac: true,
            outbox: false,
        };
        assert!(!view(&item, &no_outbox).actions.contains(&Action::Yes));
    }
}
