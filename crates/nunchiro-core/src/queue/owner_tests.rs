use super::*;

fn home(tag: &str) -> PathBuf {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-owner-{tag}-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    home
}
fn widget(hash: &str) -> OwnerAsk {
    OwnerAsk::Approval {
        subject: crate::approval::SubjectKind::Widget,
        name: "w".into(),
        level: crate::approval::Level::Read,
        hash: hash.into(),
    }
}

#[test]
fn a_goal_end_card_survives_a_reopen() {
    let home = home("goal-end");
    let card = OwnerAsk::GoalEnd {
        place: "/p".into(),
        goal: "Docs pass".into(),
        at: 5,
        started: Some(6),
    };
    Queue::open(&home)
        .unwrap()
        .ask_owner("s1", card.clone())
        .unwrap();
    let items = Queue::open(&home).unwrap().owner_items();
    assert_eq!(items.len(), 1, "a core restart dropped the goal end card");
    assert_eq!(items[0].owner, Some(card));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_playbook_card_survives_a_reopen() {
    let home = home("playbook");
    let card = OwnerAsk::Playbook {
        place: "/p".into(),
        text: "seats = \"ask\"\n".into(),
        hash: "h".into(),
        changes: "seats: ask".into(),
        full: vec!["seats: ask".into()],
        cut: false,
        unreadable: false,
    };
    Queue::open(&home)
        .unwrap()
        .ask_owner("s1", card.clone())
        .unwrap();
    let items = Queue::open(&home).unwrap().owner_items();
    assert_eq!(items.len(), 1, "a core restart dropped the playbook card");
    assert_eq!(items[0].owner, Some(card));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn one_item_per_subject_survives_a_reopen() {
    let home = home("reopen");
    let mut q = Queue::open(&home).unwrap();
    let first = q.ask_owner("s1", widget("a")).unwrap();
    assert_eq!(q.ask_owner("s2", widget("a")).unwrap(), first);
    let second = q.ask_owner("s1", widget("b")).unwrap();
    assert_ne!(second, first, "a new hash replaces the ask");
    q.ask_owner(
        "s1",
        OwnerAsk::PermissionAnswers {
            project: "/p".into(),
        },
    )
    .unwrap();
    let items = Queue::open(&home).unwrap().owner_items();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|i| i.actionable && i.kind == Kind::Owner));
    assert_eq!(items[0].owner, Some(widget("b")));
    // Session callers' lookup never finds an owner item.
    assert!(q.decision(&second).is_err());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_setup_ask_for_a_gone_worktree_is_dropped_on_load() {
    let home = home("setup-gone");
    let setup = |name: &str| OwnerAsk::Setup {
        path: home.join("wt").join(name),
        hash: "h".into(),
    };
    fs::create_dir_all(home.join("wt/kept")).unwrap();
    fs::create_dir_all(home.join("wt/gone")).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", setup("kept")).unwrap();
    q.ask_owner("s1", setup("gone")).unwrap();
    // A parent that is not there (an unmounted volume) is no proof the worktree went.
    let unmounted = OwnerAsk::Setup {
        path: home.join("no-volume/wt"),
        hash: "h".into(),
    };
    q.ask_owner("s1", unmounted.clone()).unwrap();
    // A folder that cannot be looked into (no search permission) is no proof either.
    use std::os::unix::fs::PermissionsExt;
    let locked = home.join("locked");
    fs::create_dir(&locked).unwrap();
    let unreadable = OwnerAsk::Setup {
        path: locked.join("wt"),
        hash: "h".into(),
    };
    q.ask_owner("s1", unreadable.clone()).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    fs::remove_dir(home.join("wt/gone")).unwrap();
    let owners: Vec<_> = Queue::open(&home)
        .unwrap()
        .owner_items()
        .into_iter()
        .filter_map(|i| i.owner)
        .collect();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(owners, vec![setup("kept"), unmounted, unreadable]);
    fs::remove_dir_all(home).unwrap();
}

// A worktree removed while the core runs (auto-clean, git worktree remove, rm): the core's sweep drops its ask too.
#[test]
fn a_setup_ask_for_a_gone_worktree_is_dropped_by_the_sweep() {
    let home = home("setup-sweep");
    let setup = |name: &str| OwnerAsk::Setup {
        path: home.join("wt").join(name),
        hash: "h".into(),
    };
    fs::create_dir_all(home.join("wt/kept")).unwrap();
    fs::create_dir_all(home.join("wt/gone")).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", setup("kept")).unwrap();
    q.ask_owner("s1", setup("gone")).unwrap();
    fs::remove_dir(home.join("wt/gone")).unwrap();
    q.drop_gone_setups().unwrap();
    let owners: Vec<_> = q
        .owner_items()
        .into_iter()
        .filter_map(|i| i.owner)
        .collect();
    assert_eq!(owners, vec![setup("kept")]);
    fs::remove_dir_all(home).unwrap();
}

const SEND: &str = "mcp__gmail__send_message";
fn outward(body: &str) -> OwnerAsk {
    let args = json!({"to":["a@b.co"],"subject":"s","body":body});
    OwnerAsk::Outward {
        hash: crate::approval::outward_call_hash(SEND, &args),
        tool: SEND.into(),
        args,
        source: None,
        new_domains: vec!["b.co".into()],
        from: "Chief".into(),
        yes_at: None,
        lines: vec![],
        effect: None,
        effect_id: None,
    }
}

#[test]
fn outward_lines_and_effect_are_additive() {
    let legacy = outward("hi");
    let raw = serde_json::to_string(&legacy).unwrap();
    assert!(!raw.contains("\"lines\""), "{raw}");
    assert!(!raw.contains("\"effect\""), "{raw}");
    let decoded: OwnerAsk = serde_json::from_str(&raw).unwrap();
    assert_eq!(decoded, legacy);
}

// Ticket 1002 lane 2: one card per exact copy; only Outbox cards older than the limit expire, and a tick with
// none that old writes nothing.
#[test]
fn outbox_cards_bind_their_copy_and_expire() {
    let home = home("outbox");
    let mut q = Queue::open(&home).unwrap();
    let a = q.ask_owner("s1", outward("hi")).unwrap();
    assert_eq!(q.ask_owner("s1", outward("hi")).unwrap(), a);
    let b = q.ask_owner("s1", outward("hi!")).unwrap();
    assert_ne!(a, b);
    q.ask_owner("s1", widget("w")).unwrap();
    assert_eq!(q.owner_items().len(), 3);
    let file = home.join("queue.json");
    let saved = fs::metadata(&file).unwrap().modified().unwrap();
    let now = now_ms();
    let is = |i: &Decision| matches!(i.owner, Some(OwnerAsk::Outward { .. }));
    assert!(q.expire_owner(now, 60_000, is).unwrap().is_empty());
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), saved);
    let gone = q.expire_owner(now + 120_000, 60_000, is).unwrap();
    assert_eq!(gone.len(), 2);
    let left = Queue::open(&home).unwrap().owner_items();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].owner, Some(widget("w")));
    fs::remove_dir_all(home).unwrap();
}

// Ticket 1002 lane 2: a yes is spendable once, only after its undo time, only for the exact call and by the session
// that staged it, until it lapses; neither the yes nor the approval is kept on disk.
#[test]
fn an_approved_card_is_spent_once() {
    let home = home("spend");
    let mut q = Queue::open(&home).unwrap();
    let id = q.ask_owner("s1", outward("hi")).unwrap();
    let Some(OwnerAsk::Outward { hash, .. }) = q.owner_decision(&id).unwrap().owner else {
        panic!()
    };
    let none = |_: &Decision| vec![];
    let (undo, spend) = (10_000, 600_000);
    assert!(
        q.outbox_spend("s1", SEND, &hash, 0).is_none(),
        "asked, not approved"
    );
    // A yes undone within its 10 s is never approved.
    q.outbox_yes(&id, Some(1_000));
    assert!(q.outbox_ripe(10_999, undo, spend, none).unwrap().is_empty());
    q.outbox_yes(&id, None);
    assert!(q.outbox_ripe(99_000, undo, spend, none).unwrap().is_empty());
    assert!(q.outbox_spend("s1", SEND, &hash, 99_000).is_none());
    assert_eq!(q.owner_items().len(), 1, "the undone card waits again");
    // The yes is memory only: the store never has it, and a reopened queue has none.
    q.outbox_yes(&id, Some(100_000));
    assert_eq!(
        q.owner_items()[0].owner.as_ref().map(|o| matches!(
            o,
            OwnerAsk::Outward {
                yes_at: Some(_),
                ..
            }
        )),
        Some(true)
    );
    assert!(
        !fs::read_to_string(home.join("queue.json"))
            .unwrap()
            .contains("yes_at")
    );
    assert!(
        Queue::open(&home)
            .unwrap()
            .outbox_ripe(999_999, undo, spend, none)
            .unwrap()
            .is_empty()
    );
    // Left alone: approved after 10 s, the card leaves the owner list.
    assert_eq!(q.outbox_ripe(110_000, undo, spend, none).unwrap().len(), 1);
    assert!(q.owner_items().is_empty());
    assert!(
        q.outbox_spend("s1", SEND, &"0".repeat(64), 110_001)
            .is_none(),
        "another call"
    );
    assert!(
        q.outbox_spend("s1", "mcp__gmail__reply", &hash, 110_001)
            .is_none(),
        "another tool"
    );
    assert!(
        q.outbox_spend("s2", SEND, &hash, 110_001).is_none(),
        "another session"
    );
    assert_eq!(q.outbox_spend("s1", SEND, &hash, 110_001).unwrap().id, id);
    assert!(
        q.outbox_spend("s1", SEND, &hash, 110_002).is_none(),
        "spent once"
    );
    // Another approved card lapses after 10 minutes unspent.
    let id2 = q.ask_owner("s1", outward("again")).unwrap();
    let Some(OwnerAsk::Outward { hash: h2, .. }) = q.owner_decision(&id2).unwrap().owner else {
        panic!()
    };
    q.outbox_yes(&id2, Some(200_000));
    q.outbox_ripe(210_000, undo, spend, none).unwrap();
    assert!(q.outbox_lapsed(809_999).is_empty());
    assert_eq!(q.outbox_lapsed(810_000)[0].id, id2);
    assert!(q.outbox_spend("s1", SEND, &h2, 800_000).is_none());
    fs::remove_dir_all(home).unwrap();
}

// Ticket 1002 lane 2: a newer core's owner kind is left out at load; the rest of the store opens, and the card is
// written back untouched.
#[test]
fn an_unknown_owner_kind_is_left_out() {
    let home = home("unknown-kind");
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", widget("a")).unwrap();
    q.ask_owner("s1", outward("x")).unwrap();
    drop(q);
    let mut disk: Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    disk["owner"][1]["owner"]["type"] = json!("from_the_future");
    fs::write(home.join("queue.json"), serde_json::to_vec(&disk).unwrap()).unwrap();
    let mut q = Queue::open(&home).unwrap();
    let items = q.owner_items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].owner, Some(widget("a")));
    // Round 2: kept as it was, through a save that changes the store, for the newer core to read again.
    q.ask_owner("s1", widget("b")).unwrap();
    drop(q);
    let again: Value = serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    let kept: Vec<&Value> = again["owner"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["owner"]["type"] == "from_the_future")
        .collect();
    assert_eq!(kept, [&disk["owner"][1]]);
    assert!(
        Queue::open(&home)
            .unwrap()
            .owner_items()
            .iter()
            .all(|i| i.owner.is_some())
    );
    // A known kind that is broken still refuses the store.
    disk["owner"][1]["owner"]["type"] = json!("outward");
    disk["owner"][1]["owner"]["hash"] = json!(7);
    fs::write(home.join("queue.json"), serde_json::to_vec(&disk).unwrap()).unwrap();
    assert!(Queue::open(&home).is_err());
    fs::remove_dir_all(home).unwrap();
}

// Ticket 1002 lane 2: the kept recipient domains survive a reopen, newest last, at most DOMAINS_MAX.
#[test]
fn outbox_domains_are_kept_and_capped() {
    let home = home("domains");
    let mut q = Queue::open(&home).unwrap();
    for n in 0..crate::outbox::DOMAINS_MAX + 2 {
        q.keep_outbox_domains(&[format!("d{n}.co")]).unwrap();
    }
    q.keep_outbox_domains(&["d2.co".into()]).unwrap();
    let q = Queue::open(&home).unwrap();
    assert!(!q.outbox_domain_known("d0.co") && !q.outbox_domain_known("d1.co"));
    assert!(q.outbox_domain_known("d2.co") && q.outbox_domain_known("d65.co"));
    assert_eq!(q.disk.outbox_domains.len(), crate::outbox::DOMAINS_MAX);
    assert_eq!(q.disk.outbox_domains.last().unwrap(), "d2.co");
    fs::remove_dir_all(home).unwrap();
}

// Look v33 S3-3: a failed session's closed items never make it wait again when a later change recounts them.
#[test]
fn a_closed_sessions_old_item_never_waits_again() {
    let home = home("closed-waits");
    let mut q = Queue::open(&home).unwrap();
    q.register("s1", AgentKind::Claude, 1).unwrap();
    let ask = json!({"tool_name":"Bash","tool_input":{"command":"touch x"}});
    q.observe("s1", "PermissionRequest", &ask, "hook", 2)
        .unwrap();
    assert!(q.attention("s1").waiting);
    q.close("s1", true).unwrap();
    assert!(!q.attention("s1").waiting && q.attention("s1").failed);
    q.remove("another-item").unwrap(); // any later change recounts every session
    assert!(!q.attention("s1").waiting);
    fs::remove_dir_all(home).unwrap();
}

// Seeing the same request again keeps the item's id and its first time, so oldest-first order holds.
#[test]
fn a_repeated_sighting_keeps_the_first_time() {
    let home = home("first-time");
    let mut q = Queue::open(&home).unwrap();
    q.register("s1", AgentKind::Claude, 1).unwrap();
    let ask = json!({"tool_name":"Bash","tool_input":{"command":"touch x"}});
    q.observe("s1", "PermissionRequest", &ask, "hook", 2)
        .unwrap();
    let first = q.items()[0].clone();
    q.observe("s1", "PermissionRequest", &ask, "hook", 5)
        .unwrap();
    let again = &q.items()[0];
    assert_eq!(
        (again.id.as_str(), again.observed_at),
        (first.id.as_str(), 2)
    );
    fs::remove_dir_all(home).unwrap();
}

// v1b-40: owner items stay actionable across a reopen, so they are the item a set-aside file must not bring back.
#[test]
fn queue_newer_version_set_aside() {
    let home = home("aside");
    let mut q = Queue::open(&home).unwrap();
    q.register("s1", AgentKind::Claude, 1).unwrap();
    q.observe(
        "s1",
        "PermissionRequest",
        &json!({"tool_name":"Bash","tool_input":{"command":"touch x"}}),
        "hook",
        2,
    )
    .unwrap();
    q.ask_owner("s1", widget("a")).unwrap();
    drop(q);
    let mut disk: Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    // V2-1a: this core reads 1 and 2, so 3 is the newer core's.
    disk["version"] = json!(3);
    let bytes = serde_json::to_vec(&disk).unwrap();
    fs::write(home.join("queue.json"), &bytes).unwrap();
    let q = Queue::open(&home).unwrap();
    assert!(q.items().is_empty());
    assert!(q.owner_items().is_empty());
    assert!(!home.join("queue.json").exists());
    let kept = store::aside_fixture::asides(&home);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].0.starts_with("queue.json.v3."), "{}", kept[0].0);
    assert_eq!(kept[0].1, bytes);
    drop(q);
    // A later start does not find the kept items either.
    let q = Queue::open(&home).unwrap();
    assert!(q.items().is_empty() && q.owner_items().is_empty());
    fs::remove_dir_all(home).unwrap();
}

// v1b-40 r2: a newer core's queue past this core's 8 MiB cap is set aside too; an over-cap version 1 is still refused.
#[test]
fn an_over_cap_newer_queue_is_set_aside() {
    let home = home("over-cap");
    let pad = "x".repeat(MAX_STORE as usize + 1);
    let v1 = format!(r#"{{"version":1,"sessions":{{}},"seen":{{}},"pad":"{pad}"}}"#);
    fs::write(home.join("queue.json"), &v1).unwrap();
    assert_eq!(
        Queue::open(&home).err().as_deref(),
        Some("invalid queue file")
    );
    assert_eq!(fs::read(home.join("queue.json")).unwrap(), v1.as_bytes());
    // Only an object: an over-cap array or a version without its object stays malformed.
    for bad in [
        format!("[2{}]", " ".repeat(pad.len())),
        format!(" [{{\"version\":2,\"pad\":\"{pad}\"}}]"),
    ] {
        fs::write(home.join("queue.json"), &bad).unwrap();
        assert_eq!(
            Queue::open(&home).err().as_deref(),
            Some("invalid queue file")
        );
        assert_eq!(fs::read(home.join("queue.json")).unwrap(), bad.as_bytes());
    }
    let v2 = format!(r#"{{"pad":"{pad}","version":3}}"#);
    fs::write(home.join("queue.json"), &v2).unwrap();
    let q = Queue::open(&home).unwrap();
    assert!(q.items().is_empty() && q.owner_items().is_empty());
    let kept = store::aside_fixture::asides(&home);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].1 == v2.as_bytes());
    fs::remove_dir_all(home).unwrap();
}

// V2-1a: a v1 queue is read, copied once to `queue.json.v1`, and written as version 2.
#[test]
fn queue_v1_backup_kept() {
    let home = home("v1");
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", widget("a")).unwrap();
    drop(q);
    let mut disk: Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    assert_eq!(disk["version"], 2);
    disk["version"] = json!(1);
    let v1 = serde_json::to_vec(&disk).unwrap();
    fs::write(home.join("queue.json"), &v1).unwrap();
    let mut q = Queue::open(&home).unwrap();
    assert_eq!(q.owner_items().len(), 1);
    assert_eq!(fs::read(home.join("queue.json.v1")).unwrap(), v1);
    // Replaces the item (same widget, new hash), so the queue is written.
    q.ask_owner("s1", widget("b")).unwrap();
    let written: Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    assert_eq!(written["version"], 2);
    drop(q);
    assert_eq!(Queue::open(&home).unwrap().owner_items().len(), 1);
    assert_eq!(fs::read(home.join("queue.json.v1")).unwrap(), v1);
    fs::remove_dir_all(home).unwrap();
}

// v1b-40 r2: the queue is opened before it is judged; a FIFO in its place is refused, not waited on.
#[test]
fn a_fifo_queue_is_refused_without_hanging() {
    let home = home("fifo");
    let fifo = std::ffi::CString::new(
        home.join("queue.json")
            .into_os_string()
            .into_encoded_bytes(),
    )
    .unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert_eq!(
        Queue::open(&home).err().as_deref(),
        Some("invalid queue file")
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_broken_owner_item_refuses_the_store_and_leaves_it_unchanged() {
    let home = home("broken");
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", widget("a")).unwrap();
    let good = fs::read(home.join("queue.json")).unwrap();
    let mut disk: Value = serde_json::from_slice(&good).unwrap();
    for (field, bad) in [
        ("kind", json!("permission")),
        ("owner", Value::Null),
        ("session_id", json!("../x")),
        ("text", json!(7)),
    ] {
        let mut broken = disk.clone();
        broken["owner"][0][field] = bad;
        let bytes = serde_json::to_vec(&broken).unwrap();
        fs::write(home.join("queue.json"), &bytes).unwrap();
        assert!(Queue::open(&home).is_err(), "{field}");
        assert_eq!(fs::read(home.join("queue.json")).unwrap(), bytes);
    }
    disk["owner"] = json!([disk["owner"][0].clone(), disk["owner"][0].clone()]);
    fs::write(home.join("queue.json"), serde_json::to_vec(&disk).unwrap()).unwrap();
    assert!(Queue::open(&home).is_err(), "duplicate id");
    fs::remove_dir_all(home).unwrap();
}

// An older CLI reads a newer core's snapshot (`agent list`, `status`): an owner ask kind it does not know reads as
// `OwnerAsk::Unknown`, never as an error that loses the whole reply.
#[test]
fn unknown_ask_kind_reads_in_old_cli() {
    let home = home("old-cli");
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", widget("a")).unwrap();
    let mut item = serde_json::to_value(&q.owner_items()[0]).unwrap();
    item["owner"] = json!({"type": "a_kind_from_a_newer_core", "extra": 1});
    let reply = serde_json::from_value::<crate::api::Reply>(json!({
        "type": "snapshot",
        "sessions": [],
        "owner_decisions": [item],
    }));
    let Ok(crate::api::Reply::Snapshot {
        owner_decisions, ..
    }) = reply
    else {
        panic!("the snapshot does not read: {reply:?}");
    };
    assert_eq!(
        serde_json::to_value(&owner_decisions[0].owner).unwrap()["type"],
        "unknown"
    );
    fs::remove_dir_all(home).unwrap();
}

// The retired role proposal kind is gone from the code; a store that still holds one opens, leaves it out, and keeps
// it on disk untouched.
#[test]
fn a_stored_role_ask_still_loads() {
    let home = home("role");
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", widget("a")).unwrap();
    q.ask_owner("s1", outward("x")).unwrap();
    drop(q);
    let mut disk: Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    disk["owner"][1]["owner"] = json!({
        "type": "role",
        "role": {"name": "Architect", "kind": "claude", "writes": false},
        "why": "x",
        "place": "/nowhere",
    });
    fs::write(home.join("queue.json"), serde_json::to_vec(&disk).unwrap()).unwrap();
    let mut q = Queue::open(&home).unwrap();
    assert_eq!(q.owner_items().len(), 1);
    q.ask_owner("s1", outward("y")).unwrap();
    drop(q);
    let again: Value = serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    assert!(
        again["owner"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["owner"]["type"] == "role")
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn known_in_v010_classifies_legacy_and_post_v010_owner_asks() {
    let p = PathBuf::from("/tmp/p");
    // v0.1.0-known variants
    assert!(widget("a").known_in_v010());
    assert!(outward("x").known_in_v010());
    assert!(OwnerAsk::LeadAccounts.known_in_v010());
    assert!(OwnerAsk::PermissionAnswers { project: p.clone() }.known_in_v010());
    assert!(
        OwnerAsk::Setup {
            path: p.clone(),
            hash: "h".into()
        }
        .known_in_v010()
    );
    // All post-v0.1.0 variants + Unknown must return false so v0.1.0 Request::List never fails.
    let post_v010 = [
        OwnerAsk::SealAgentBrowser,
        OwnerAsk::EffectUnknown {
            effect_id: "eff-1".into(),
            op: "calendar_create".into(),
            target: "calendar:Work".into(),
            at: 1,
        },
        OwnerAsk::ItemAsk {
            source: None,
            task: "t".into(),
            title: "T".into(),
            place: p.clone(),
            ask_id: "a".into(),
            text: "q".into(),
            options: vec![],
            by: "w".into(),
        },
        OwnerAsk::FaceOffer {
            bot: "b".into(),
            bot_name: "B".into(),
            from: "f".into(),
            place: p.clone(),
            stage: None,
            sha256: None,
            accent: None,
            extra: None,
        },
        OwnerAsk::SkillDiff {
            name: "s".into(),
            base: None,
            next: String::new(),
            hunks: vec![],
            item: None,
            outside: false,
            revert: false,
            staged: String::new(),
        },
        OwnerAsk::Install {
            key: "k".into(),
            name: "N".into(),
            job: "J".into(),
            group: crate::templates::TemplateGroup::Work,
            subject: None,
            place: p.clone(),
            hash: "h".into(),
            source_dir: None,
            parts: vec![],
            reach: crate::caps::Reach::default(),
            staged_by_owner: false,
            staged_by_label: None,
            details: crate::templates::InstallDetails::default(),
            imported: false,
            dropped: vec![],
        },
        OwnerAsk::Step {
            space: "sp".into(),
            verb: crate::browser::Verb::Tabs {},
            label: "L".into(),
            fields: vec![],
            url: "https://example.com".into(),
            shot: "s".into(),
            state: "st".into(),
            note: None,
            hands: None,
        },
        OwnerAsk::Lease {
            space: "sp".into(),
            host: "example.com".into(),
            note: None,
            hands: None,
        },
        OwnerAsk::Handoff {
            space: "sp".into(),
            reason: crate::browser::step::HandoffReason::Pay,
            label: "Pay".into(),
            host: "example.com".into(),
            link: None,
            hands: None,
        },
        hands_handoff(),
        hands_fill(),
        OwnerAsk::MachinePolicy {
            target: crate::machines::meta::MetaTarget::ThisMac,
            patch: crate::machines::policy::PolicyPatch::default(),
            reason: "r".into(),
            summary: "s".into(),
            from: "f".into(),
            place: p,
        },
        OwnerAsk::Unknown,
    ];
    for ask in &post_v010 {
        assert!(!ask.known_in_v010(), "must be filtered for v0.1.0: {ask:?}");
    }
}

fn hands_fill() -> OwnerAsk {
    let OwnerAsk::HandsHandoff { space, place, .. } = hands_handoff() else {
        unreachable!()
    };
    OwnerAsk::HandsFill {
        space,
        kind: nunchiro_vocab::FillKind::Code,
        place,
        field: Some("Code".into()),
        plain: true,
        state: "snap-1:2:hash".into(),
        note: None,
    }
}

fn hands_handoff() -> OwnerAsk {
    OwnerAsk::HandsHandoff {
        space: "s1".into(),
        kind: "sign_in".into(),
        place: nunchiro_vocab::VerifiedPlace {
            app_name: "Chat".into(),
            bundle_id: "com.example.chat".into(),
            team_id: "ABCDE12345".into(),
            signer: None,
            web: Some(nunchiro_vocab::WebPlace::read(
                Some("https://id.example.com"),
                Some("https://example.com"),
            )),
        },
        note: Some("The session ran out".into()),
    }
}

/// The card opens again in this build, whole. An older build does not know its tag: it sets the card aside, reads the
/// rest of the store and writes the card back untouched.
#[test]
fn a_sign_in_card_survives_a_downgrade_and_back() {
    let home = home("sign-in-downgrade");
    let mut q = Queue::open(&home).unwrap();
    q.ask_owner("s1", widget("a")).unwrap();
    q.ask_owner("s1", hands_handoff()).unwrap();
    drop(q);
    let read = || -> Value {
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap()
    };
    let q = Queue::open(&home).unwrap();
    let asks: Vec<_> = q
        .owner_items()
        .into_iter()
        .filter_map(|i| i.owner)
        .collect();
    assert_eq!(asks, [widget("a"), hands_handoff()]);
    drop(q);

    let mut disk = read();
    let card = disk["owner"][1].clone();
    assert_eq!(card["owner"]["type"], "hands_handoff", "its own outer tag");
    let before: Vec<&str> = OWNER_KINDS
        .iter()
        .copied()
        .filter(|k| *k != "hands_handoff")
        .collect();
    let mut aside = vec![];
    assert_eq!(partition_kinds(&mut disk, &mut aside, &before), 0);
    assert_eq!(aside, [card]);
    assert_eq!(disk["owner"].as_array().map(Vec::len), Some(1));
    let kept: Decision = serde_json::from_value(disk["owner"][0].clone()).unwrap();
    assert_eq!(kept.owner, Some(widget("a")));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn model_adopt_card_includes_harness_and_caps_one_pending_per_session() {
    let home = home("model-adopt-guard");
    let mut q = Queue::open(&home).unwrap();
    let first = OwnerAsk::ConfigChange {
        before: nunchiro_wire::staffing::Style::Balanced,
        after: nunchiro_wire::staffing::Style::Balanced,
        why: "Adopt sonnet".into(),
        expected: "h1".into(),
        model_adopt: Some(ModelAdoptAsk {
            role: "Builder".into(),
            harness: "claude".into(),
            before_model: None,
            model: "sonnet".into(),
        }),
    };
    let second = OwnerAsk::ConfigChange {
        before: nunchiro_wire::staffing::Style::Balanced,
        after: nunchiro_wire::staffing::Style::Balanced,
        why: "Adopt opus".into(),
        expected: "h2".into(),
        model_adopt: Some(ModelAdoptAsk {
            role: "Reviewer".into(),
            harness: "claude".into(),
            before_model: None,
            model: "opus".into(),
        }),
    };
    q.ask_owner("s1", first).unwrap();
    q.ask_owner("s1", second).unwrap();
    let items = q.owner_items();
    assert_eq!(
        items.len(),
        1,
        "one agent session must not queue multiple pending config adoption cards"
    );
    assert_eq!(items[0].text, "Adopt opus (claude) for Reviewer?");
    fs::remove_dir_all(home).unwrap();
}
