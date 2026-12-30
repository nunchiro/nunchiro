//! M2 O2-04 tests: additive Work Item schema, `version = 1` pre-M2 reader round-trip (§5.3),
//! one-time `ledger.json.pre-m2` backup, atomic `Stored.owed` (K10), `workers()` retry lineage,
//! link deduplication/cap, and pre-write secret redaction (`ORCH-1b` Amendment 2).

use super::links::{LINKS_MAX, MAX_FOLLOWS_HOPS, Worker, WorkerState, dedup_links, workers};
use super::redact::{REDACTED, redact_secrets};
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-m2-o2-04-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn seat(session: &str, at: u64, follows: Option<&str>) -> Seat {
    Seat {
        session: session.into(),
        name: format!("Worker · {session}"),
        role: "builder".into(),
        writes: true,
        briefed: false,
        worktree: None,
        at,
        bot: None,
        family: None,
        kind: None,
        follows: follows.map(Into::into),
        brief_delivery: None,
        briefed_by: None,
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    }
}

/// One proposed lesson, as it is stored.
fn learn(home: &Path, task: &str, text: &str, at: u64) -> Lesson {
    let entry = lessons::Entry {
        id: String::new(),
        project: "/p".into(),
        task: task.into(),
        lesson: Lesson {
            id: None,
            text: text.into(),
            name: "Builder · check".into(),
            role: "builder".into(),
            cites: None,
            at,
        },
        family: None,
        evidence: None,
        explain: None,
        session: None,
        outside: Default::default(),
        shown: None,
    };
    lessons::add(home, entry).unwrap();
    lessons::for_card(home, task).pop().unwrap()
}

fn bare_task(id: &str) -> Task {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "place": "/proj",
        "title": "Test item",
        "created": 1,
        "updated": 1
    }))
    .unwrap()
}

// --- Frozen pre-M2 reader structs (exact pre-M2 schema, no deny_unknown_fields) ---

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PreM2Stored {
    version: u32,
    next: u32,
    tasks: Vec<PreM2Task>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    places: BTreeMap<PathBuf, PreM2Place>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    hosted: BTreeSet<PathBuf>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PreM2Task {
    id: String,
    place: PathBuf,
    title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    accept: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lead: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    auto: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    worktrees: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    seats: Vec<PreM2Seat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    told: Vec<Told>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review: Option<Review>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    learned: Vec<Lesson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    merge: Option<MergeOk>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    granted: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    granted_into: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    staff_receipt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    closed: Option<Closed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stall: Option<Stall>,
    #[serde(default, skip_serializing_if = "Advance::is_empty")]
    advance: Advance,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    after: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ordered: Option<Ordered>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    released: Vec<String>,
    created: u64,
    updated: u64,
    #[serde(default)]
    fixes: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fixers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PreM2Seat {
    session: String,
    name: String,
    role: String,
    writes: bool,
    #[serde(default)]
    briefed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree: Option<PathBuf>,
    at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<crate::api::AgentKind>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PreM2Place {
    way: String,
    seats: String,
    #[serde(default = "super::defaults::on")]
    auto: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    #[serde(default)]
    ask_merge: bool,
    #[serde(default = "super::defaults::on")]
    ask_main: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    coordinator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    coordinator_gone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    judge: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    review_paths: Vec<String>,
    #[serde(default = "super::defaults::card")]
    unattended: String,
    #[serde(default = "super::defaults::on")]
    small_fixes: bool,
    #[serde(default)]
    one_heavy: bool,
    #[serde(default = "super::defaults::on")]
    reviewer_family: bool,
    #[serde(default = "super::defaults::budget_default")]
    turn_budget: u32,
    #[serde(default = "super::defaults::context_default")]
    context_handover: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direction: Option<crate::ledger::goal::Direction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trusted: Option<String>,
}

fn populated_m2_base_task() -> Task {
    let mut task = bare_task("t10");
    task.accept = vec!["tests green".into()];
    task.lead = Some("lead-1".into());
    task.worktrees = vec![PathBuf::from("/proj/wt-a")];
    task.after = vec!["t9".into()];
    task.ordered = Some(Ordered {
        by: "the user".into(),
        at: 11,
    });
    task.review = Some(Review {
        revision: "abc1234".into(),
        pass: true,
        note: "looks solid".into(),
        by: "s-rev".into(),
        name: "Reviewer · t10".into(),
        at: 20,
        lead: false,
    });
    task.merge = Some(MergeOk {
        revision: "abc1234".into(),
        at: 21,
        into: Some("main".into()),
        pr: true,
        reopened: false,
    });
    task.seats = vec![
        Seat {
            follows: None,
            brief_delivery: None,
            briefed_by: Some(BriefBy::Owner),
            worktree: Some(PathBuf::from("/proj/wt-a")),
            ..seat("s1", 10, None)
        },
        Seat {
            follows: Some("s1".into()),
            brief_delivery: None,
            briefed_by: Some(BriefBy::Session("lead-1".into())),
            ..seat("s2", 12, Some("s1"))
        },
        Seat {
            writes: false,
            role: "reviewer".into(),
            follows: None,
            brief_delivery: None,
            briefed_by: Some(BriefBy::Core),
            ..seat("s-rev", 18, None)
        },
    ];
    task
}

fn populated_m2_stored() -> Stored {
    let mut task = populated_m2_base_task();
    task.parent = Some("t1".into());
    task.links = vec![
        Link::Pr {
            repo: "nunchiro/nunchiro".into(),
            number: 484,
            seen: PrSeen::Open,
            seen_at: 25,
        },
        Link::File {
            path: PathBuf::from("crates/nunchiro-core/src/ledger/item.rs"),
        },
        Link::Url {
            url: "https://github.com/nunchiro/nunchiro/pull/484".into(),
        },
    ];
    task.signal = Some(Signal::new(
        "s2",
        SignalOutcome::Done,
        Some("abc1234".into()),
        "ready for review",
        19,
    ));
    task.wait = Some(Wait::new(WaitOn::Pr(484), "waiting on CI", "lead-1", 26).unwrap());
    task.ask = Some(
        Ask::new(
            "ask-1",
            "Ship now or wait?",
            vec!["Ship".into(), "Wait".into()],
            "lead-1",
            27,
        )
        .unwrap(),
    );
    task.custody = Custody {
        holder: CustodyHolder::Owner,
        since: 28,
        by: "owner".into(),
    };
    task.receipt = Some(ItemReceipt::new(
        "abc1234",
        "cargo test -p nunchiro-core",
        "ok: 42 passed",
        ReceiptBy::Core,
    ));
    task.watch = Watch {
        episode: "t10:abc1234:review".into(),
        alerts: 1,
        breaker: 2,
        breaker_open: false,
        ..Watch::default()
    };
    task.column = Some("review".into());
    task.pin = Some(Pin {
        column: "working".into(),
        over: "review".into(),
    });
    task.seq = 7;

    let mut places = BTreeMap::new();
    places.insert(
        PathBuf::from("/proj"),
        Place {
            way: "team".into(),
            seats: "edits".into(),
            profile: Some("unattended".into()),
            failover: vec!["official".into(), "second".into()],
            ..Place::default()
        },
    );
    let mut hosted = BTreeSet::new();
    hosted.insert(PathBuf::from("/proj"));

    Stored {
        pruned: None,
        version: 1,
        next: 11,
        tasks: vec![task],
        pending_heads: Default::default(),
        places,
        hosted,
        owed: vec![OwedWake {
            id: "w1".into(),
            to: "lead-1".into(),
            line: "s2 ended its turn · 1 commit ahead · tree clean".into(),
            at: 29,
        }],
        classic_migrated: true,
        defaults_v3_migrated: true,
    }
}

#[test]
fn pre_m2_v1_fixture_loads_cleanly_with_all_defaults() {
    let home = scratch("pre-m2-fixture");
    let fixture = r#"{
  "version": 1,
  "next": 2,
  "tasks": [{
    "id": "t1",
    "place": "/proj",
    "title": "Legacy task",
    "seats": [{
      "session": "s1",
      "name": "Builder · legacy",
      "role": "builder",
      "writes": true,
      "at": 100
    }],
    "created": 100,
    "updated": 100
  }],
  "places": {
    "/proj": { "way": "team", "seats": "ask" }
  }
}"#;
    std::fs::write(home.join("ledger.json"), fixture).unwrap();
    let ledger = Ledger::open(&home);
    let stored = ledger.read().unwrap();
    assert_eq!(stored.version, 1);
    assert!(stored.owed.is_empty());
    let task = &stored.tasks[0];
    assert_eq!(task.parent, None);
    assert!(task.links.is_empty());
    assert_eq!(task.signal, None);
    assert_eq!(task.wait, None);
    assert_eq!(task.ask, None);
    assert_eq!(task.custody, Custody::default());
    assert_eq!(task.custody.holder, CustodyHolder::Agent);
    assert_eq!(task.custody.since, 0);
    assert!(task.custody.by.is_empty());
    assert_eq!(task.receipt, None);
    assert_eq!(task.watch, Watch::default());
    assert_eq!(task.column, None);
    assert_eq!(task.pin, None);
    assert_eq!(task.seq, 0);
    assert_eq!(task.seats[0].follows, None);
    assert_eq!(task.seats[0].briefed_by, None);
    let place = &stored.places[Path::new("/proj")];
    // ORCH-2 Phase 2: an auto team place from before profiles reads classic (the one non-default).
    assert_eq!(place.profile.as_deref(), Some("classic"));
    assert!(place.failover.is_empty());

    // Version != 1 remains strictly refused.
    std::fs::write(
        home.join("ledger.json"),
        r#"{"version": 2, "next": 1, "tasks": []}"#,
    )
    .unwrap();
    assert!(ledger.read().unwrap_err().contains("version 2"));
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn pre_m2_reader_round_trips_fully_populated_m2_stored_without_data_loss() {
    let m2 = populated_m2_stored();
    let m2_json = serde_json::to_string_pretty(&m2).unwrap();

    // Verify all new M2 keys are present in the serialized JSON and version stays 1.
    let raw: serde_json::Value = serde_json::from_str(&m2_json).unwrap();
    assert_eq!(raw["version"], 1);
    for key in [
        "parent", "links", "signal", "wait", "ask", "custody", "receipt", "watch", "column", "pin",
        "seq",
    ] {
        assert!(raw["tasks"][0].get(key).is_some(), "missing task.{key}");
    }
    assert!(raw["tasks"][0]["seats"][1].get("follows").is_some());
    assert!(raw["tasks"][0]["seats"][0].get("briefed_by").is_some());
    assert!(raw["places"]["/proj"].get("profile").is_some());
    assert!(raw["places"]["/proj"].get("failover").is_some());
    assert!(raw.get("owed").is_some());

    // Deserialize with frozen pre-M2 reader, then re-serialize.
    let old: PreM2Stored = serde_json::from_str(&m2_json).expect("pre-M2 reader must succeed");
    let reserialized = serde_json::to_string_pretty(&old).unwrap();
    let reloaded: Stored = serde_json::from_str(&reserialized).expect("M2 reader reloads pre-M2");

    assert_eq!(old.version, 1);
    assert_eq!(old.next, 11);
    assert_eq!(old.hosted, m2.hosted);
    assert_eq!(old.tasks.len(), 1);
    let t = &old.tasks[0];
    let orig = &m2.tasks[0];
    assert_eq!(t.review, orig.review);
    assert_eq!(t.merge, orig.merge);
    assert_eq!(t.worktrees, orig.worktrees);
    assert_eq!(t.after, orig.after);
    assert_eq!(t.ordered, orig.ordered);
    assert_eq!(t.seats.len(), orig.seats.len());
    for (old_s, orig_s) in t.seats.iter().zip(&orig.seats) {
        assert_eq!(
            (
                &old_s.session,
                &old_s.name,
                &old_s.role,
                old_s.writes,
                &old_s.worktree,
                old_s.at
            ),
            (
                &orig_s.session,
                &orig_s.name,
                &orig_s.role,
                orig_s.writes,
                &orig_s.worktree,
                orig_s.at
            )
        );
    }
    // Pre-M2 writer drops unknown M2 fields and keeps pre-M2 fields intact on M2 reload.
    assert!(reloaded.owed.is_empty());
    assert_eq!(reloaded.tasks[0].review, orig.review);
    assert_eq!(reloaded.tasks[0].merge, orig.merge);
    assert_eq!(reloaded.tasks[0].after, orig.after);
    assert_eq!(reloaded.tasks[0].worktrees, orig.worktrees);
    assert_eq!(reloaded.tasks[0].parent, None);
    assert_eq!(reloaded.tasks[0].seq, 0);
}

#[test]
fn pre_m2_backup_is_created_once_and_never_overwritten() {
    let home = scratch("pre-m2-backup");
    let ledger_path = home.join("ledger.json");
    let backup_path = home.join("ledger.json.pre-m2");

    // Seed an existing pre-M2 ledger.json on disk.
    let original = r#"{"version":1,"next":2,"tasks":[{"id":"t1","place":"/p","title":"Pre-M2","created":1,"updated":1}]}"#;
    std::fs::write(&ledger_path, original).unwrap();
    assert!(!backup_path.exists());

    let ledger = Ledger::open(&home);
    // First write must create ledger.json.pre-m2 with the exact original bytes.
    let (t2, created) = ledger
        .make(Path::new("/p"), None, "Second task", &[], false, 2)
        .unwrap();
    assert!(created);
    assert!(backup_path.exists());
    assert_eq!(std::fs::read_to_string(&backup_path).unwrap(), original);

    // Subsequent writes must NEVER overwrite the existing .pre-m2 backup.
    ledger.close(&t2.id, "done", 3).unwrap();
    assert_eq!(std::fs::read_to_string(&backup_path).unwrap(), original);

    // A brand-new home with no existing ledger.json does not create a backup on initial creation.
    let fresh = scratch("pre-m2-fresh");
    let fresh_ledger = Ledger::open(&fresh);
    fresh_ledger
        .make(Path::new("/p"), None, "First", &[], false, 1)
        .unwrap();
    assert!(!fresh.join("ledger.json.pre-m2").exists());

    let _ = std::fs::remove_dir_all(home);
    let _ = std::fs::remove_dir_all(fresh);
}

#[test]
fn owed_wakes_commit_atomically_with_item_change_and_drain_across_reload() {
    let home = scratch("owed-wakes");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(Path::new("/p"), Some("lead"), "Ship O2-04", &[], false, 10)
        .unwrap();
    assert_eq!(task.seq, 0);

    // Atomic mutation + owed wake in one write (K10).
    let updated_seq = ledger
        .change_with_wakes(
            |tasks, owed| {
                let t = tasks.iter_mut().find(|t| t.id == task.id).unwrap();
                t.set_signal(Signal::new(
                    "w1",
                    SignalOutcome::Done,
                    Some("deadbeef".into()),
                    "all green",
                    20,
                ));
                owed.push(OwedWake {
                    id: "wake-1".into(),
                    to: "lead".into(),
                    line: "w1 settled t1 as done".into(),
                    at: 20,
                });
                Ok(true)
            },
            |tasks, _| tasks.iter().find(|t| t.id == task.id).unwrap().seq,
        )
        .unwrap();
    assert_eq!(updated_seq, 1);

    // Re-open from disk (simulating restart): both task mutation and owed wake survived.
    let reloaded = Ledger::open(&home);
    let tasks = reloaded.list().unwrap();
    assert_eq!(tasks[0].seq, 1);
    assert_eq!(
        tasks[0].signal.as_ref().map(|s| s.outcome),
        Some(SignalOutcome::Done)
    );
    assert_eq!(reloaded.owed_wakes().unwrap().len(), 1);

    // Idempotent enqueue_owed + partial drain_owed_by_ids + full drain_owed.
    let w1_dup = OwedWake {
        id: "wake-1".into(),
        to: "lead".into(),
        line: "dup".into(),
        at: 21,
    };
    assert!(!reloaded.enqueue_owed(w1_dup).unwrap());
    assert!(
        reloaded
            .enqueue_owed(OwedWake {
                id: "wake-2".into(),
                to: "lead".into(),
                line: "second wake".into(),
                at: 22,
            })
            .unwrap()
    );

    let acked = reloaded.drain_owed_by_ids(&["wake-1".into()]).unwrap();
    assert_eq!(acked.len(), 1);
    assert_eq!(acked[0].id, "wake-1");

    let still = Ledger::open(&home).owed_wakes().unwrap();
    assert_eq!(still.len(), 1);
    assert_eq!(still[0].id, "wake-2");

    let rest = reloaded.drain_owed().unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].id, "wake-2");
    assert!(Ledger::open(&home).owed_wakes().unwrap().is_empty());
    assert!(
        !std::fs::read_to_string(home.join("ledger.json"))
            .unwrap()
            .contains("\"owed\"")
    );

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn workers_collapses_chains_branches_and_handles_missing_ancestors() {
    let mut task = bare_task("t1");
    task.seats = vec![
        seat("s1", 1, None),
        seat("s2", 2, Some("s1")),
        seat("s3", 3, Some("s2")),
        // Independent worker (e.g., pre-M2 seat without follows)
        seat("r1", 4, None),
        // Branching retry from s1
        seat("s4", 5, Some("s1")),
        // Evicted ancestor s0
        seat("e1", 6, Some("s0")),
        seat("e2", 7, Some("e1")),
    ];

    let got = workers(&task, |id| match id {
        "s4" => WorkerState::Working,
        "r1" => WorkerState::Completed,
        "e2" => WorkerState::Unknown,
        _ => WorkerState::Stopped,
    });
    assert_eq!(
        got,
        vec![
            Worker {
                root: "s1".into(),
                current: "s4".into(),
                attempts: 4,
                state: WorkerState::Working,
            },
            Worker {
                root: "r1".into(),
                current: "r1".into(),
                attempts: 1,
                state: WorkerState::Completed,
            },
            Worker {
                root: "s0".into(),
                current: "e2".into(),
                attempts: 2,
                state: WorkerState::Unknown,
            },
        ]
    );
    assert!(WorkerState::Working.is_live());
    assert!(WorkerState::Unknown.is_live());
    assert!(!WorkerState::Completed.is_live());
    assert!(!WorkerState::Failed.is_live());
    assert!(!WorkerState::Stopped.is_live());
    assert!(!WorkerState::Missing.is_live());
}

#[test]
fn workers_handles_cycles_and_over_100_hop_chains_without_looping() {
    // Self-cycle + 2-cycle + tail into 2-cycle.
    let mut cyclic = bare_task("t-cyc");
    cyclic.seats = vec![
        seat("self", 1, Some("self")),
        seat("a", 2, Some("b")),
        seat("b", 3, Some("a")),
        seat("tail", 4, Some("b")),
    ];
    let got = workers(&cyclic, |_| WorkerState::Stopped);
    assert_eq!(
        got,
        vec![
            Worker {
                root: "self".into(),
                current: "self".into(),
                attempts: 1,
                state: WorkerState::Stopped,
            },
            Worker {
                root: "a".into(),
                current: "tail".into(),
                attempts: 3,
                state: WorkerState::Stopped,
            },
        ]
    );

    // Chain exceeding MAX_FOLLOWS_HOPS (100): must terminate cleanly.
    let mut deep = bare_task("t-deep");
    let total = MAX_FOLLOWS_HOPS + 10;
    for i in 0..total {
        let prev = i.checked_sub(1).map(|p| format!("s{p}"));
        deep.seats
            .push(seat(&format!("s{i}"), i as u64, prev.as_deref()));
    }
    let res = workers(&deep, |_| WorkerState::Completed);
    // Seats 0..=100 reach s0; seats 101..110 stop at 100 hops rather than looping.
    assert!(res.iter().any(|w| w.root == "s0" && w.attempts == 101));
    assert_eq!(
        res.iter().map(|w| w.attempts as usize).sum::<usize>(),
        total
    );
}

#[test]
fn links_dedup_and_enforce_64_cap() {
    let mut task = bare_task("t-links");
    let pr_open = Link::Pr {
        repo: "nunchiro/nunchiro".into(),
        number: 1,
        seen: PrSeen::Open,
        seen_at: 10,
    };
    let pr_merged = Link::Pr {
        repo: "nunchiro/nunchiro".into(),
        number: 1,
        seen: PrSeen::Merged,
        seen_at: 20,
    };
    assert!(task.add_link(pr_open.clone()).unwrap());
    assert!(
        !task.add_link(pr_open).unwrap(),
        "identical link is a no-op"
    );
    assert!(
        task.add_link(pr_merged.clone()).unwrap(),
        "updates PR state"
    );
    assert_eq!(task.links, vec![pr_merged]);
    assert_eq!(task.seq, 2);

    for i in 1..LINKS_MAX {
        task.add_link(Link::Url {
            url: format!("https://example.com/{i}"),
        })
        .unwrap();
    }
    assert_eq!(task.links.len(), LINKS_MAX);
    let err = task
        .add_link(Link::Url {
            url: "https://example.com/overflow".into(),
        })
        .unwrap_err();
    assert!(err.contains("64"), "{err}");

    let mut raw = vec![
        Link::File {
            path: "a.rs".into(),
        },
        Link::File {
            path: "a.rs".into(),
        },
        Link::File {
            path: "b.rs".into(),
        },
    ];
    dedup_links(&mut raw);
    assert_eq!(raw.len(), 2);
}

fn assert_redacted_cases(cases: &[(&str, String)]) {
    for (name, input) in cases {
        let got = redact_secrets(input);
        assert!(got.contains(REDACTED), "{name}: expected marker in {got:?}");
        assert_ne!(got, *input, "{name}: secret was not redacted");
        assert_eq!(redact_secrets(&got), got, "{name}: must be idempotent");
    }
}

#[test]
fn redact_secrets_strips_every_provider_token() {
    // Built at run time so GitHub secret scanning does not flag synthetic test fixtures.
    let join = |a: &str, b: &str| format!("{a}{b}");
    let cases = [
        (
            "anthropic",
            format!("key {}.", join("sk-ant-", "api03-AbCdEf1234567890_xyz")),
        ),
        (
            "openai",
            format!("key {}", join("sk-", "1234567890abcdefghijKLMNOP")),
        ),
        (
            "openai_proj",
            format!("key {}", join("sk-proj-", "AbCdEf1234567890_xyz")),
        ),
        (
            "ghp",
            format!("tok {}", join("ghp_", "1234567890abcdefghijklmnop1234")),
        ),
        (
            "gho",
            format!("tok {}", join("gho_", "1234567890abcdefghijklmnop1234")),
        ),
        (
            "ghu",
            format!("tok {}", join("ghu_", "1234567890abcdefghijklmnop1234")),
        ),
        (
            "ghs",
            format!("tok {}", join("ghs_", "1234567890abcdefghijklmnop1234")),
        ),
        (
            "ghr",
            format!("tok {}", join("ghr_", "1234567890abcdefghijklmnop1234")),
        ),
        (
            "github_pat",
            format!("tok {}", join("github_pat_", "11ABCDEF0123456789abcdef")),
        ),
        (
            "slack_b",
            format!("tok {}", join("xoxb-", "1234567890-abcdef123456")),
        ),
        (
            "slack_a",
            format!("tok {}", join("xoxa-", "2-1234567890-abcdef123456")),
        ),
        (
            "slack_p",
            format!("tok {}", join("xoxp-", "1234567890-abcdef123456")),
        ),
        (
            "slack_r",
            format!("tok {}", join("xoxr-", "1234567890-abcdef123456")),
        ),
        (
            "slack_s",
            format!("tok {}", join("xoxs-", "1234567890-abcdef123456")),
        ),
        (
            "aws_akia",
            format!("aws {}", join("AKIA", "IOSFODNN7EXAMPLE")),
        ),
        (
            "aws_asia",
            format!("aws {}", join("ASIA", "IOSFODNN7EXAMPLE")),
        ),
        (
            "google",
            format!("g {}", join("AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namBGewQe")),
        ),
        (
            "stripe_sk",
            format!("s {}", join("sk_live_", "51H8xYzAbCdEf1234567890")),
        ),
        (
            "stripe_rk",
            format!("s {}", join("rk_live_", "51H8xYzAbCdEf1234567890")),
        ),
    ];
    assert_redacted_cases(&cases);
}

#[test]
fn redact_secrets_strips_headers_generic_assignments_and_pem_blocks() {
    let cases = [
        (
            "bearer",
            "Use Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig".to_string(),
        ),
        (
            "auth_basic",
            "Authorization: Basic dXNlcjpzM2NyM3RwYXNz".to_string(),
        ),
        (
            "generic_api_key",
            format!("{}{}{}", "api_key=", "Ab3xK9mP", "2qR7vW4z"),
        ),
        (
            "generic_token",
            format!(
                "{}{}{}",
                "auth_token=", "9f8e7d6c", "5b4a3210fedcba9876543210"
            ),
        ),
        (
            "generic_secret",
            "client_secret=\"s3cr3t_V4lu3_99x\"".to_string(),
        ),
        (
            "generic_password",
            "DB_PASSWORD=correct-horse-battery-staple".to_string(),
        ),
        (
            "multiline_pw",
            format!("{}{}", "password:\nAb3xK9mP", "2qR7vW4z"),
        ),
    ];
    assert_redacted_cases(&cases);

    // PEM private key block (full and truncated).
    let pem_head = format!("-----{} RSA PRIVATE KEY-----", "BEGIN");
    let pem_tail = format!("-----{} RSA PRIVATE KEY-----", "END");
    let pem = format!("before\n{pem_head}\nMIIEpAIBAAKCAQEA123456\n{pem_tail}\nafter");
    assert_eq!(redact_secrets(&pem), format!("before\n{REDACTED}\nafter"));
    let ssh_head = format!("-----{} OPENSSH PRIVATE KEY-----", "BEGIN");
    let truncated_pem = format!("oops {ssh_head}\nb3BlbnNzaC1rZXktdjE=");
    assert_eq!(redact_secrets(&truncated_pem), format!("oops {REDACTED}"));
    // Provider tokens (including short-tail sk-proj- with trailing period) are stripped cleanly.
    let ant = format!("{}{}", "sk-ant-", "api03-AbCdEf1234567890");
    let got_ant = redact_secrets(&format!("Leaked {ant}."));
    assert!(!got_ant.contains(&ant) && got_ant.contains(REDACTED));
    let proj = format!("{}{}", "sk-proj-", "AbCdEf1234");
    assert_eq!(
        redact_secrets(&format!("Leaked {proj}.")),
        format!("Leaked {REDACTED}.")
    );
}

#[test]
fn redact_secrets_has_no_false_positives_on_shas_paths_prs_uuids_or_prose() {
    let benign = [
        "Merged commit 24439751f into main",
        "Full SHA 24439751f0123456789abcdef0123456789abcde verified clean",
        "Check crates/nunchiro-core/src/ledger/item.rs and /etc/ssl/private.key",
        "Waiting on PR #460 and #484 (pr:460)",
        "Request id 550e8400-e29b-41d4-a716-446655440000 completed",
        "3.5k tokens; max_tokens=100; the password prompt closed",
        "secret_key=550e8400-e29b-41d4-a716-446655440000",
        "private_key=/etc/ssl/private.key and access_key=crates/nunchiro-core/src/auth.rs",
        "access_key=<your-api-key-here> secret_key=${GITHUB_TOKEN}",
        "-----BEGIN CERTIFICATE-----\nMIID...cert\n-----END CERTIFICATE-----",
    ];
    for text in benign {
        assert_eq!(
            redact_secrets(text),
            text,
            "false positive redaction on benign input: {text:?}"
        );
    }
}

#[test]
fn ledger_learn_and_item_setters_redact_secrets_before_persisting() {
    let home = scratch("redact-persist");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(
            Path::new("/p"),
            Some("lead"),
            "Check secrets",
            &[],
            false,
            1,
        )
        .unwrap();

    let secret = format!("{}{}", "sk-ant-", "api03-SecretValue1234567890");
    let learned = learn(&home, &task.id, &format!("Never log {secret} in stderr"), 2);
    assert_eq!(learned.text, format!("Never log {REDACTED} in stderr"));
    let on_disk = std::fs::read_to_string(home.join("notes.json")).unwrap();
    assert!(
        !on_disk.contains(&secret),
        "raw secret landed in notes.json"
    );
    assert!(on_disk.contains(REDACTED));

    // Signal.note, Wait.note, Ask.text sanitizing constructors & setters.
    let mut item = bare_task("t-san");
    let gh_tok = format!("{}{}", "ghp_", "1234567890abcdefghijklmnop1234");
    let long_note = format!("failed with {gh_tok} {}", "a".repeat(250));
    item.set_signal(Signal::new(
        "s1",
        SignalOutcome::Failed,
        None,
        &long_note,
        3,
    ));
    let sig = item.signal.as_ref().unwrap();
    assert!(!sig.note.contains(&gh_tok));
    assert!(sig.note.contains(REDACTED));
    assert!(sig.note.chars().count() <= SIGNAL_NOTE_MAX);

    assert!(Wait::new(WaitOn::Other, "   ", "s1", 4).is_err());
    let sample_api_key = format!("{}{}", "Ab3xK9mP", "2qR7vW4z");
    item.set_wait(
        Wait::new(
            WaitOn::Pr(460),
            &format!("waiting on api_key={sample_api_key} rotation"),
            "s1",
            4,
        )
        .unwrap(),
    )
    .unwrap();
    let wait = item.wait.as_ref().unwrap();
    assert!(!wait.note.contains(&sample_api_key));
    assert!(wait.note.contains(REDACTED));

    let aws_key = format!("{}{}", "AKIA", "IOSFODNN7EXAMPLE");
    assert!(Ask::new("a1", "  ", vec![], "s1", 5).is_err());
    item.set_ask(
        Ask::new(
            "a1",
            "Rotate Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig now?",
            vec![format!("Use {aws_key}")],
            "s1",
            5,
        )
        .unwrap(),
    )
    .unwrap();
    let ask = item.ask.as_ref().unwrap();
    assert!(!ask.text.contains("eyJhbGciOi"));
    assert!(ask.text.contains(REDACTED));
    assert!(!ask.options[0].contains(&aws_key));
    assert!(ask.options[0].contains(REDACTED));

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn change_with_wakes_redacts_direct_mutations_before_persisting() {
    let home = scratch("redact-direct");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(
            Path::new("/p"),
            Some("lead"),
            "Check direct redaction",
            &[],
            false,
            1,
        )
        .unwrap();

    let direct_secret = format!("{}{}", "sk-proj-", "DirectWriteSecret1234567890");
    let returned = ledger
        .change_with_wakes(
            |tasks, _| {
                let t = tasks.iter_mut().find(|t| t.id == task.id).unwrap();
                t.signal = Some(Signal {
                    by: "w1".into(),
                    outcome: SignalOutcome::Blocked,
                    revision: None,
                    note: format!("direct write {direct_secret}"),
                    at: 6,
                    request_id: None,
                });
                Ok(true)
            },
            |tasks, _| tasks.iter().find(|t| t.id == task.id).cloned().unwrap(),
        )
        .unwrap();
    assert_eq!(returned.seq, 1);
    assert_eq!(
        returned.signal.as_ref().unwrap().note,
        format!("direct write {REDACTED}")
    );
    let on_disk_after = std::fs::read_to_string(home.join("ledger.json")).unwrap();
    assert!(
        !on_disk_after.contains(&direct_secret),
        "direct mutation leaked secret to ledger.json"
    );
    assert!(on_disk_after.contains(&format!("direct write {REDACTED}")));

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn learn_and_item_fields_inherit_logs_mask_and_registered_live_tokens() {
    let home = scratch("logs-mask-compat");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(Path::new("/p"), Some("lead"), "Logs mask", &[], false, 1)
        .unwrap();

    let live_tok = format!("nunchiro_live_tok_{}", crate::store::new_id().unwrap());
    crate::logs::register(&live_tok, "session");

    let cases = [
        (
            "short_pw",
            "avoid password: hunter22 in fixtures".to_string(),
            "hunter22",
        ),
        (
            "short_tok",
            "avoid token=abcdefgh in logs".to_string(),
            "abcdefgh",
        ),
        (
            "cookie",
            "never store cookie=sess_abc123_xyz".to_string(),
            "sess_abc123_xyz",
        ),
        (
            "creds",
            "strip credentials=user_secret_99".to_string(),
            "user_secret_99",
        ),
        (
            "live_tok",
            format!("leaked {live_tok} here"),
            live_tok.as_str(),
        ),
    ];
    for (idx, (label, text, needle)) in cases.iter().enumerate() {
        let stored = learn(&home, &task.id, text, 10 + idx as u64);
        assert!(
            !stored.text.contains(needle),
            "{label}: leaked in {:?}",
            stored.text
        );
        assert!(
            stored.text.contains(REDACTED),
            "{label}: missing marker in {:?}",
            stored.text
        );
    }

    let sig = Signal::new(
        "s1",
        SignalOutcome::Done,
        None,
        &format!("sig {live_tok}"),
        20,
    );
    assert!(!sig.note.contains(&live_tok) && sig.note.contains(REDACTED));
    let wait = Wait::new(WaitOn::Other, &format!("wait {live_tok}"), "s1", 21).unwrap();
    assert!(!wait.note.contains(&live_tok) && wait.note.contains(REDACTED));
    let ask = Ask::new(
        "a1",
        &format!("ask {live_tok}?"),
        vec![format!("opt {live_tok}")],
        "s1",
        22,
    )
    .unwrap();
    assert!(!ask.text.contains(&live_tok) && ask.text.contains(REDACTED));
    assert!(!ask.options[0].contains(&live_tok) && ask.options[0].contains(REDACTED));
    let receipt = ItemReceipt::new(
        "abc1234",
        &format!("cmd {live_tok}"),
        &format!("out {live_tok}"),
        ReceiptBy::Core,
    );
    assert!(!receipt.command.contains(&live_tok) && receipt.command.contains(REDACTED));
    assert!(!receipt.result.contains(&live_tok) && receipt.result.contains(REDACTED));

    crate::logs::unregister(&live_tok);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn link_url_redacts_embedded_credentials_and_query_tokens_without_corrupting_normal_urls() {
    let home = scratch("link-url-redact");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(Path::new("/p"), Some("lead"), "Link redact", &[], false, 1)
        .unwrap();

    let gh_tok = format!("{}{}", "ghp_", "1234567890abcdefghijklmnop1234");
    let cred_url = format!("https://x-access-token:{gh_tok}@github.com/org/repo.git");
    let query_url =
        "https://github.com/org/repo/pull/487?access_token=my_secret_val&tab=files#diff-1";
    let normal_gh = "https://github.com/nunchiro/nunchiro/pull/487";
    let normal_gl = "https://gitlab.com/org/sub/repo/-/merge_requests/42#note_99";

    let returned = ledger
        .change_with_wakes(
            |tasks, _| {
                let t = tasks.iter_mut().find(|t| t.id == task.id).unwrap();
                t.links.push(Link::Url {
                    url: cred_url.clone(),
                });
                t.links.push(Link::Url {
                    url: query_url.into(),
                });
                t.links.push(Link::Url {
                    url: normal_gh.into(),
                });
                t.links.push(Link::Url {
                    url: normal_gl.into(),
                });
                Ok(true)
            },
            |tasks, _| tasks.iter().find(|t| t.id == task.id).cloned().unwrap(),
        )
        .unwrap();

    // Task::add_link also redacts URL secrets immediately.
    let mut mem = bare_task("t-url-mem");
    assert!(
        mem.add_link(Link::Url {
            url: cred_url.clone(),
        })
        .unwrap()
    );
    assert_eq!(
        mem.links[0],
        Link::Url {
            url: format!("https://x-access-token:{REDACTED}@github.com/org/repo.git"),
        }
    );

    let reloaded = ledger.list().unwrap();
    assert_eq!(returned, reloaded[0]);
    let urls: Vec<&str> = reloaded[0]
        .links
        .iter()
        .filter_map(|l| match l {
            Link::Url { url } => Some(url.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        urls[0],
        format!("https://x-access-token:{REDACTED}@github.com/org/repo.git")
    );
    assert_eq!(
        urls[1],
        format!("https://github.com/org/repo/pull/487?access_token={REDACTED}&tab=files#diff-1")
    );
    assert_eq!(urls[2], normal_gh);
    assert_eq!(urls[3], normal_gl);
    let on_disk = std::fs::read_to_string(home.join("ledger.json")).unwrap();
    assert!(!on_disk.contains(&gh_tok));
    assert!(!on_disk.contains("my_secret_val"));

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn returned_tasks_match_persisted_seq_and_redacted_text() {
    let home = scratch("return-consistency");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(Path::new("/p"), Some("lead"), "Consistent", &[], false, 1)
        .unwrap();

    let merged = ledger.merge_ok(&task.id, "deadbeef", 2).unwrap();
    let on_disk = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert_eq!(merged.seq, on_disk.seq, "merge_ok returned stale seq");
    assert_eq!(merged, on_disk);

    let place = Place::default();
    let granted = ledger
        .merge_granted(&task.id, "cafebabe", "main", true, &place, 3)
        .unwrap();
    let on_disk = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert_eq!(granted.seq, on_disk.seq, "merge_granted returned stale seq");
    assert_eq!(granted, on_disk);

    // Direct mutation via change_task_with_wakes returns finalized seq + redacted text.
    let updated = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.signal = Some(Signal {
                by: "s1".into(),
                outcome: SignalOutcome::Blocked,
                revision: None,
                note: "password: hunter22".into(),
                at: 4,
                request_id: None,
            });
            Ok(true)
        })
        .unwrap();
    let on_disk = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert_eq!(updated.seq, granted.seq + 1);
    assert_eq!(updated, on_disk);
    assert_eq!(
        updated.signal.as_ref().unwrap().note,
        format!("password: {REDACTED}")
    );

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn enqueue_owed_enforces_bounded_cap_dropping_oldest() {
    let home = scratch("owed-cap");
    let ledger = Ledger::open(&home);

    let total = (OWED_MAX + 14) as u64;
    for i in 0..total {
        assert!(
            ledger
                .enqueue_owed(OwedWake {
                    id: format!("w-{i}"),
                    to: "lead".into(),
                    line: format!("wake {i}"),
                    at: i,
                })
                .unwrap()
        );
    }
    let pending = ledger.owed_wakes().unwrap();
    assert_eq!(pending.len(), OWED_MAX);
    assert_eq!(pending.first().unwrap().id, "w-14");
    assert_eq!(pending.last().unwrap().id, format!("w-{}", total - 1));

    // Bulk push via change_with_wakes is also bounded to OWED_MAX.
    let count = ledger
        .change_with_wakes(
            |_, owed| {
                for j in 0..20u64 {
                    owed.push(OwedWake {
                        id: format!("bulk-{j}"),
                        to: "lead".into(),
                        line: format!("bulk {j}"),
                        at: 1000 + j,
                    });
                }
                Ok(true)
            },
            |_, owed| owed.len(),
        )
        .unwrap();
    assert_eq!(count, OWED_MAX);
    let pending = ledger.owed_wakes().unwrap();
    assert_eq!(pending.len(), OWED_MAX);
    assert_eq!(pending.last().unwrap().id, "bulk-19");

    let _ = std::fs::remove_dir_all(home);
}
