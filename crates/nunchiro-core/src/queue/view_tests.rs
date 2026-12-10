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
    assert_eq!(v.actions.last(), Some(&Action::Words));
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
    let asks = all(&[], &owner, &Device::PAIRED);
    let wire = serde_json::to_string(&(paired, asks)).unwrap();
    assert!(!wire.contains("h-exact"), "{wire}");
}

#[test]
fn a_paired_snapshot_request_gets_the_paired_projection() {
    let owner = vec![owner_item(outward())];
    let reply = crate::api::Reply::Snapshot {
        sessions: vec![],
        keep_awake_held: false,
        board_decisions: vec![],
        asks: all(&[], &owner, &Device::MAC),
        owner_decisions: owner,
        problem: None,
    };
    let frame = json!({"id": 7, "response": {"Ok": reply}});
    assert!(frame.to_string().contains("h-exact"));
    let out = paired_frame(frame);
    assert_eq!(out["id"], 7);
    assert_eq!(out["response"]["Ok"]["type"], "snapshot");
    assert_eq!(
        out["response"]["Ok"]["asks"][0]["actions"],
        json!([{"type": "handle_on_mac"}])
    );
    assert!(!out.to_string().contains("h-exact"), "{out}");
    // Any other reply passes as it was; a snapshot that does not read is refused.
    let ack = json!({"id": 8, "response": {"Ok": {"type": "ack"}}});
    assert_eq!(paired_frame(ack.clone()), ack);
    let broken =
        paired_frame(json!({"id": 9, "response": {"Ok": {"type": "snapshot", "sessions": 3}}}));
    assert!(broken["response"]["Err"].is_string(), "{broken}");
}
