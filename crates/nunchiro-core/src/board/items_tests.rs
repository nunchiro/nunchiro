//! O2-07 board integration tests: `Source::Item`, `State::Waiting`, §3.3 derived status priority,
//! `waiting` isolation from `Needs decision`, code-item `Pin` set/auto-clear & agent refusal,
//! manual-card migration + code-item promotion + `board.json` compat, session dedup, and `orch.items = "off"`.
use crate::api::{BoardReq, Reply, Request, Session};
use crate::board::{
    self, CODE_ITEM_MOVE_REFUSED, Receipt, Source,
    rights::{Writer, serve, serve_with_merging},
};
use crate::ledger::{Ask, Ledger, Link, PrSeen, Ready, Signal, SignalOutcome, Wait, WaitOn};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) fn temp_home(tag: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-o207-board-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn make_session(
    id: &str,
    label: &str,
    project: &Path,
    working: bool,
    waiting: bool,
) -> Session {
    let mut s: Session = serde_json::from_value(json!({
        "id": id,
        "kind": "claude",
        "project": project,
        "cwd": project,
        "label": label,
        "state": "running",
        "pid": 1,
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
    }))
    .unwrap();
    s.attention.working = working;
    s.attention.waiting = waiting;
    s.attention.last_activity = 10;
    s
}

fn snap(home: &Path, sessions: &[Session], merging: &[String]) -> board::Snapshot {
    match serve_with_merging(
        home,
        sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardSnapshot),
        merging,
    )
    .unwrap()
    {
        Reply::BoardSnapshot { board } => board,
        other => panic!("expected BoardSnapshot, got {other:?}"),
    }
}

fn find_card<'a>(board: &'a board::Snapshot, id: &str) -> &'a Value {
    board
        .cards
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("card {id} not found in {:?}", board.cards))
}

#[test]
fn derived_status_priority_table_and_waiting_never_enters_needs_decision() {
    let home = temp_home("derived-priority");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);

    // 1. Planned code item (has worktree, no seat worked yet -> To do).
    let (planned, _) = ledger
        .make(&proj, None, "Planned code item", &[], false, 1)
        .unwrap();
    ledger
        .attach(&planned.id, &proj.join("wt-plan"), 2)
        .unwrap();

    // 2. Working code item (live working writer -> Working).
    let (working, _) = ledger
        .make(&proj, None, "Working item", &[], false, 3)
        .unwrap();
    ledger
        .seat_on(&working.id, "w-run", "Builder", None, 4, &|_| true)
        .unwrap();

    // 3. Waiting code item (has live working writer AND open wait -> waiting beats working,
    // stays in phase column Working, NEVER enters Needs decision, NEVER raises a Decision item).
    let (waiting, _) = ledger
        .make(&proj, None, "Waiting CI item", &[], false, 5)
        .unwrap();
    ledger
        .seat_on(&waiting.id, "w-wait", "Builder", None, 6, &|_| true)
        .unwrap();
    ledger
        .change_task_with_wakes(&waiting.id, |t, _| {
            t.set_wait(Wait::new(WaitOn::Pr(460), "CI checks", "w-wait", 7)?)?;
            Ok(true)
        })
        .unwrap();

    // 4. Review code item (writer settled with Signal::Done -> Review).
    let (review, _) = ledger
        .make(&proj, None, "Ready for review", &[], false, 8)
        .unwrap();
    ledger
        .seat_on(&review.id, "w-rev", "Builder", None, 9, &|_| true)
        .unwrap();
    ledger
        .change_task_with_wakes(&review.id, |t, _| {
            t.set_signal(Signal::new(
                "w-rev",
                SignalOutcome::Done,
                None,
                "all green",
                10,
            ));
            Ok(true)
        })
        .unwrap();

    // 5. Needs-you code item (has open wait AND open ask -> needs_you beats waiting -> Needs decision + Decision item).
    let (needs, _) = ledger
        .make(&proj, None, "Needs owner answer", &[], false, 11)
        .unwrap();
    ledger
        .seat_on(&needs.id, "w-ask", "Builder", None, 12, &|_| true)
        .unwrap();
    ledger
        .change_task_with_wakes(&needs.id, |t, _| {
            t.set_wait(Wait::new(WaitOn::Other, "external", "w-ask", 13)?)?;
            t.set_ask(Ask::new(
                "ask-1",
                "Ship today?",
                vec!["yes".into()],
                "w-ask",
                14,
            )?)?;
            Ok(true)
        })
        .unwrap();

    // 6. Done code item (closed as done -> Done) & Dropped code item (closed as dropped -> hidden).
    let (done_t, _) = ledger
        .make(&proj, None, "Finished item", &[], false, 15)
        .unwrap();
    ledger
        .attach(&done_t.id, &proj.join("wt-done"), 16)
        .unwrap();
    ledger.close(&done_t.id, "done", 17).unwrap();
    let (dropped, _) = ledger
        .make(&proj, None, "Dropped item", &[], false, 18)
        .unwrap();
    ledger
        .attach(&dropped.id, &proj.join("wt-drop"), 19)
        .unwrap();
    ledger.close(&dropped.id, "dropped", 20).unwrap();

    let sessions = vec![
        make_session("w-run", "codex-run", &proj, true, false),
        make_session("w-wait", "codex-wait", &proj, true, false),
        make_session("w-rev", "codex-rev", &proj, false, false),
        make_session("w-ask", "codex-ask", &proj, false, false),
        make_session("unlinked", "free-shell", &proj, false, false),
    ];

    let board = snap(&home, &sessions, &[]);
    // Default 5 columns unchanged.
    assert_eq!(board.columns.len(), 5);
    assert_eq!(find_card(&board, &planned.id)["column"], "todo");
    assert_eq!(find_card(&board, &planned.id)["item_status"], "planned");
    assert_eq!(find_card(&board, &working.id)["column"], "working");
    assert_eq!(find_card(&board, &working.id)["item_status"], "working");

    // `waiting` stays in phase column (`working`), has wait_note, NEVER enters needs-decision.
    let wait_card = find_card(&board, &waiting.id);
    assert_eq!(wait_card["item_status"], "waiting");
    assert_eq!(wait_card["column"], "working");
    assert_eq!(wait_card["wait_note"], "CI checks");

    assert_eq!(find_card(&board, &review.id)["column"], "review");
    assert_eq!(find_card(&board, &review.id)["item_status"], "review");

    let needs_card = find_card(&board, &needs.id);
    assert_eq!(needs_card["column"], "needs-decision");
    assert_eq!(needs_card["item_status"], "needs_you");

    assert_eq!(find_card(&board, &done_t.id)["column"], "done");
    assert_eq!(find_card(&board, &done_t.id)["item_status"], "done");
    assert!(
        !board.cards.iter().any(|c| c["id"] == dropped.id),
        "dropped items must be hidden"
    );

    // Decisions: ONLY `needs` raises a Decision item; `waiting` NEVER does.
    let decisions = board::decisions(&home);
    assert_eq!(decisions.len(), 1, "decisions: {decisions:?}");
    assert_eq!(decisions[0].identity, format!("item:{}", needs.id));

    // Session deduplication: linked sessions have no Source::Session card; unlinked keeps its card.
    assert!(
        !board
            .cards
            .iter()
            .any(|c| c["source"] == "session" && c["id"] == "w-run")
    );
    assert!(
        !board
            .cards
            .iter()
            .any(|c| c["source"] == "session" && c["id"] == "w-wait")
    );
    assert!(
        board
            .cards
            .iter()
            .any(|c| c["source"] == "session" && c["id"] == "unlinked")
    );

    // Custom `Waiting` column in board.toml claims `State::Waiting`.
    fs::write(
        home.join("board.toml"),
        "version = 2\n\
        [[columns]]\nid = \"todo\"\ntitle = \"To do\"\n\
        [[columns]]\nid = \"working\"\ntitle = \"Working\"\nstates = [\"working\"]\n\
        [[columns]]\nid = \"waiting\"\ntitle = \"Waiting\"\nstates = [\"waiting\"]\n\
        [[columns]]\nid = \"needs-decision\"\ntitle = \"Needs decision\"\nstates = [\"needs_decision\"]\nneeds_decision = true\n\
        [[columns]]\nid = \"review\"\ntitle = \"Review\"\nstates = [\"review\"]\n\
        [[columns]]\nid = \"done\"\ntitle = \"Done\"\nstates = [\"done\"]\nproof = true\n",
    )
    .unwrap();
    let custom = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&custom, &waiting.id)["column"], "waiting");
    assert_eq!(find_card(&custom, &waiting.id)["item_status"], "waiting");

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn code_item_pin_auto_clears_owner_close_has_undo_and_agent_move_refused() {
    let home = temp_home("pin-and-refuse");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);
    let (item, _) = ledger
        .make(&proj, None, "Ship feature", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&item.id, "w1", "Builder", None, 2, &|_| true)
        .unwrap();

    let sessions = vec![make_session("w1", "codex-1", &proj, true, false)];
    let before = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&before, &item.id)["column"], "working");

    // Agent CANNOT move a code item -> refused cleanly + refusal recorded in history.
    let err = serve(
        &home,
        &sessions,
        Writer::Session("w1"),
        Request::Board(BoardReq::BoardMove {
            source: Source::Item,
            id: item.id.clone(),
            column: "review".into(),
        }),
    )
    .unwrap_err();
    assert_eq!(err, CODE_ITEM_MOVE_REFUSED);
    let after_refuse = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&after_refuse, &item.id)["column"], "working");
    assert_eq!(
        find_card(&after_refuse, &item.id)["history"][0]["kind"],
        "refused"
    );

    // Owner drags code item to Review -> stores Pin { column: "review", over: "working" }.
    serve(
        &home,
        &sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardMove {
            source: Source::Item,
            id: item.id.clone(),
            column: "review".into(),
        }),
    )
    .unwrap();
    let pinned = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&pinned, &item.id)["column"], "review");
    assert_eq!(
        find_card(&pinned, &item.id)["pin"],
        json!({"column": "review", "over": "working"})
    );

    // Derived status changes (`needs_you` via open ask) -> core automatically clears `pin`!
    ledger
        .change_task_with_wakes(&item.id, |t, _| {
            t.set_ask(Ask::new("a1", "Need token?", vec![], "w1", 20)?)?;
            Ok(true)
        })
        .unwrap();
    let cleared = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&cleared, &item.id)["column"], "needs-decision");
    assert!(find_card(&cleared, &item.id)["pin"].is_null());
    let persisted = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == item.id)
        .unwrap();
    assert!(persisted.pin.is_none(), "stale pin must be cleared on disk");

    // Owner drop on Done closes the item (never refused) and keeps Undo.
    serve(
        &home,
        &sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardMove {
            source: Source::Item,
            id: item.id.clone(),
            column: "done".into(),
        }),
    )
    .unwrap();
    let closed = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&closed, &item.id)["column"], "done");
    assert_eq!(find_card(&closed, &item.id)["can_undo"], true);
    assert!(
        ledger
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == item.id)
            .unwrap()
            .closed
            .is_some()
    );

    // Undo reopens the item back to its previous derived state.
    serve(
        &home,
        &sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardUndo {
            id: item.id.clone(),
        }),
    )
    .unwrap();
    let undone = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&undone, &item.id)["column"], "needs-decision");
    assert!(
        ledger
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == item.id)
            .unwrap()
            .closed
            .is_none()
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn manual_card_migration_board_json_compat_promotion_and_orch_items_off_rollback() {
    let home = temp_home("manual-migrate-rollback");
    let proj = home.join("proj");

    // Seed a legacy board.json manual card with waits_on, ref, group, note, history.
    let created = serve(
        &home,
        &[],
        Writer::Owner,
        Request::Board(BoardReq::BoardAdd {
            title: "Blocker card".into(),
            group: Some("M2".into()),
            reference: None,
            waits_on: None,
            attachments: None,
            work: None,
        }),
    )
    .unwrap();
    let Reply::BoardSnapshot { board: b1 } = created else {
        panic!();
    };
    let blocker_id = b1.cards[0]["id"].as_str().unwrap().to_string();

    let created2 = serve(
        &home,
        &[],
        Writer::Owner,
        Request::Board(BoardReq::BoardAdd {
            title: "Manual design card".into(),
            group: Some("M2".into()),
            reference: Some("docs/spec.md".into()),
            waits_on: Some(vec![blocker_id.clone()]),
            attachments: None,
            work: None,
        }),
    )
    .unwrap();
    let Reply::BoardSnapshot { board: b2 } = created2 else {
        panic!();
    };
    let card_id = b2
        .cards
        .iter()
        .find(|c| c["title"] == "Manual design card")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Verify migration into ledger.json manual item with same id, column, waits_on -> after, ref -> link,
    // AND board.json's `manual` list stays synced for Phase-4 rollback.
    let ledger = Ledger::open(&home);
    let tasks = ledger.list().unwrap();
    let migrated = tasks
        .iter()
        .find(|t| t.id == card_id)
        .expect("migrated to ledger");
    assert!(!migrated.is_code_item());
    assert_eq!(migrated.column.as_deref(), Some("todo"));
    assert_eq!(migrated.after, vec![blocker_id.clone()]);
    assert_eq!(
        migrated.links,
        vec![Link::File {
            path: PathBuf::from("docs/spec.md")
        }]
    );
    let raw_board: Value =
        serde_json::from_slice(&fs::read(home.join("board.json")).unwrap()).unwrap();
    assert!(
        raw_board["manual"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == card_id),
        "board.json manual list stays synced until Phase 4"
    );

    // Promote the manual item to a code item by adding a PR link -> derived status takes over and renders as Source::Item!
    ledger
        .change_task_with_wakes(&card_id, |t, _| {
            t.add_link(Link::Pr {
                repo: "nunchiro/nunchiro".into(),
                number: 510,
                seen: PrSeen::Open,
                seen_at: 50,
            })?;
            Ok(true)
        })
        .unwrap();
    let promoted = snap(&home, &[], &[]);
    let matches: Vec<_> = promoted
        .cards
        .iter()
        .filter(|c| c["id"] == card_id)
        .collect();
    assert_eq!(matches.len(), 1, "no duplicate card after promotion");
    assert_eq!(matches[0]["source"], "item");
    assert_eq!(matches[0]["is_code_item"], true);
    assert_eq!(
        matches[0]["item_status"], "waiting",
        "blocked by open after item"
    );

    // Rollback: orch.items = "off" restores pre-O2-07 board emission (0 Source::Item cards, manual cards from board.json).
    let (extra_task, _) = ledger
        .make(&proj, None, "Ledger-only task", &[], false, 99)
        .unwrap();
    ledger
        .seat_on(&extra_task.id, "s-linked", "Builder", None, 100, &|_| true)
        .unwrap();
    let sessions = vec![make_session("s-linked", "codex-s", &proj, true, false)];

    let with_items = snap(&home, &sessions, &[]);
    assert!(
        with_items
            .cards
            .iter()
            .any(|c| c["source"] == "item" && c["id"] == extra_task.id)
    );
    assert!(
        !with_items
            .cards
            .iter()
            .any(|c| c["source"] == "session" && c["id"] == "s-linked")
    );

    fs::write(
        home.join("settings.json"),
        json!({"features": {"orch.items": "off"}}).to_string(),
    )
    .unwrap();
    let rolled_back = snap(&home, &sessions, &[]);
    assert!(!rolled_back.cards.iter().any(|c| c["source"] == "item"));
    assert!(
        rolled_back
            .cards
            .iter()
            .any(|c| c["source"] == "session" && c["id"] == "s-linked")
    );
    assert!(
        rolled_back
            .cards
            .iter()
            .any(|c| c["source"] == "manual" && c["id"] == card_id)
    );

    // Also verify manual item created via `board_done` closes cleanly with receipt.
    fs::write(
        home.join("settings.json"),
        json!({"features": {"orch.items": "on"}}).to_string(),
    )
    .unwrap();
    serve(
        &home,
        &sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardDone {
            id: extra_task.id.clone(),
            receipt: Some(Receipt {
                sha: "abc1234".into(),
                command: "cargo test".into(),
                result: "pass".into(),
            }),
        }),
    )
    .unwrap();
    let done_snap = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&done_snap, &extra_task.id)["column"], "done");
    assert_eq!(
        find_card(&done_snap, &extra_task.id)["receipt"]["result"],
        "pass"
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn agent_board_done_on_code_item_is_refused_while_owner_done_closes_it() {
    let home = temp_home("mf1-agent-done-refused");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);
    let (item, _) = ledger
        .make(&proj, None, "Protected code item", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&item.id, "w1", "Builder", None, 2, &|_| true)
        .unwrap();
    let sessions = vec![make_session("w1", "codex-1", &proj, true, false)];
    let receipt = Receipt {
        sha: "abc1234".into(),
        command: "cargo test".into(),
        result: "ok 1 passed".into(),
    };

    // Seated worker calling BoardDone with receipt on a code item must be refused.
    let err = serve(
        &home,
        &sessions,
        Writer::Session("w1"),
        Request::Board(BoardReq::BoardDone {
            id: item.id.clone(),
            receipt: Some(receipt.clone()),
        }),
    )
    .unwrap_err();
    assert_eq!(err, CODE_ITEM_MOVE_REFUSED);
    let persisted = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == item.id)
        .unwrap();
    assert!(
        persisted.closed.is_none(),
        "agent BoardDone must leave task open"
    );

    // Second wall: direct handle_as with non-owner actor must also refuse BoardDone on code item.
    let err2 = board::handle_as(
        &home,
        &sessions,
        Request::Board(BoardReq::BoardDone {
            id: item.id.clone(),
            receipt: Some(receipt.clone()),
        }),
        "codex-1",
    )
    .unwrap_err();
    assert_eq!(err2, CODE_ITEM_MOVE_REFUSED);
    let persisted2 = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == item.id)
        .unwrap();
    assert!(persisted2.closed.is_none());

    // Owner BoardDone still closes the code item cleanly.
    serve(
        &home,
        &sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardDone {
            id: item.id.clone(),
            receipt: Some(receipt),
        }),
    )
    .unwrap();
    let closed = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == item.id)
        .unwrap();
    assert!(closed.closed.is_some());

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn done_manual_cards_never_evict_closed_code_tasks_or_block_open_max() {
    let home = temp_home("mf2-sf4-manual-limits");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);

    // 3 closed code tasks in ledger.json.
    let mut closed_ids = Vec::new();
    for i in 0..3u64 {
        let (t, _) = ledger
            .make(&proj, None, &format!("Closed code {i}"), &[], false, 10 + i)
            .unwrap();
        ledger
            .attach(&t.id, &proj.join(format!("wt-{i}")), 20 + i)
            .unwrap();
        ledger.close(&t.id, "done", 30 + i).unwrap();
        closed_ids.push(t.id);
    }

    // Seed 205 Done manual cards + 205 Open manual cards directly into board.json.
    let mut manual_cards = Vec::new();
    for i in 0..205u64 {
        manual_cards.push(json!({
            "id": format!("done-m-{i}"),
            "title": format!("Done manual {i}"),
            "note": "",
            "session_id": null,
            "column": "done",
            "updated_at": 100 + i,
            "last_moved_at": 100 + i,
            "history": [],
        }));
    }
    for i in 0..205u64 {
        manual_cards.push(json!({
            "id": format!("open-m-{i}"),
            "title": format!("Open manual {i}"),
            "note": "",
            "session_id": null,
            "column": "todo",
            "updated_at": 500 + i,
            "last_moved_at": 500 + i,
            "history": [],
        }));
    }
    let board_json = json!({
        "version": 1,
        "columns": [
            {"id": "todo", "title": "To do", "states": [], "needs_decision": false},
            {"id": "working", "title": "Working", "states": ["working"], "needs_decision": false},
            {"id": "needs-decision", "title": "Needs decision", "states": ["needs_decision"], "needs_decision": true},
            {"id": "review", "title": "Review", "states": ["review"], "needs_decision": false},
            {"id": "done", "title": "Done", "states": ["done"], "needs_decision": false, "proof": true},
        ],
        "config_stamp": null,
        "config_error": null,
        "seen": {},
        "manual": manual_cards,
        "held": {},
    });
    fs::write(
        home.join("board.json"),
        serde_json::to_vec(&board_json).unwrap(),
    )
    .unwrap();

    let _ = snap(&home, &[], &[]);

    let tasks = ledger.list().unwrap();
    for id in &closed_ids {
        assert!(
            tasks.iter().any(|t| &t.id == id && t.closed.is_some()),
            "closed code task {id} must never be evicted by Done manual cards"
        );
    }
    assert!(
        !tasks.iter().any(|t| t.id.starts_with("done-m-")),
        "Done manual cards must not be copied into ledger.json"
    );

    // 205 open manual items must NEVER block `task new` or observed worktree triggers (OPEN_MAX=200).
    let (new_task, _) = ledger
        .make(&proj, None, "Fresh code task", &[], false, 1000)
        .expect("task new must not be blocked by open manual cards");
    assert!(new_task.closed.is_none());
    let obs = ledger
        .observe_worktree(
            &proj,
            None,
            &proj.join("wt-fresh"),
            "wt-fresh",
            None,
            true,
            1001,
        )
        .expect("observe_worktree must not be blocked by open manual cards");
    assert!(obs.auto);

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn manual_migration_is_one_way_and_never_clobbers_ledger_state_on_snapshot() {
    let home = temp_home("sf1-sf2-one-way-migration");

    // Create two open manual cards via BoardAdd.
    let Reply::BoardSnapshot { board: b1 } = serve(
        &home,
        &[],
        Writer::Owner,
        Request::Board(BoardReq::BoardAdd {
            title: "Manual blocker".into(),
            group: None,
            reference: None,
            waits_on: None,
            attachments: None,
            work: None,
        }),
    )
    .unwrap() else {
        panic!();
    };
    let blocker_id = b1.cards[0]["id"].as_str().unwrap().to_string();

    let Reply::BoardSnapshot { board: b2 } = serve(
        &home,
        &[],
        Writer::Owner,
        Request::Board(BoardReq::BoardAdd {
            title: "Manual card".into(),
            group: None,
            reference: None,
            waits_on: None,
            attachments: None,
            work: None,
        }),
    )
    .unwrap() else {
        panic!();
    };
    let card_id = b2
        .cards
        .iter()
        .find(|c| c["title"] == "Manual card")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Update `after` and close via ledger (`task after` / `task done`).
    let ledger = Ledger::open(&home);
    ledger
        .set_after(&card_id, std::slice::from_ref(&blocker_id), "owner", 200)
        .unwrap();
    ledger.close(&card_id, "done", 300).unwrap();

    // Subsequent board snapshot MUST NOT clobber `closed` or `after` from stale board.json!
    let _ = snap(&home, &[], &[]);
    let task = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == card_id)
        .expect("manual item still in ledger");
    assert!(
        task.closed.is_some(),
        "snapshot must not clear ledger closed state"
    );
    assert_eq!(
        task.after,
        vec![blocker_id],
        "snapshot must not overwrite ledger after"
    );

    // Steady-state snapshot must not recreate an already-migrated manual card once removed from ledger.
    assert!(ledger.remove_manual_item(&card_id).unwrap().is_some());
    let _ = snap(&home, &[], &[]);
    assert!(
        !ledger.list().unwrap().iter().any(|t| t.id == card_id),
        "already-migrated manual card must not be recreated on snapshot"
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn pin_over_needs_you_with_pending_merge_survives_decisions_read() {
    let home = temp_home("sf3-pin-survives-decisions");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);
    let (item, _) = ledger
        .make(&proj, None, "Merging pinned item", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&item.id, "w1", "Builder", None, 2, &|_| true)
        .unwrap();
    let sessions = vec![make_session("w1", "codex-1", &proj, true, false)];
    let merging = vec![item.id.clone()];

    // With a pending merge card, derived status is `needs_you`. Owner pins it to `review`.
    serve_with_merging(
        &home,
        &sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardMove {
            source: Source::Item,
            id: item.id.clone(),
            column: "review".into(),
        }),
        &merging,
    )
    .unwrap();
    let pinned = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == item.id)
        .unwrap();
    assert_eq!(
        pinned.pin,
        Some(crate::ledger::Pin {
            column: "review".into(),
            over: "needs_you".into(),
        })
    );

    // Background decisions read (board::observe -> decisions::refresh -> items::project with empty merging)
    // MUST NOT clear the pin!
    board::observe(&home, || sessions.clone()).unwrap();
    let after_decisions = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == item.id)
        .unwrap();
    assert_eq!(
        after_decisions.pin, pinned.pin,
        "decisions read with incomplete merging must never clear Task.pin"
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn board_derive_and_task_show_agree_on_dropped_blocker_and_waiting() {
    let home = temp_home("sf5-unified-derive");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);

    let (b_drop, _) = ledger
        .make(&proj, None, "Dropped prereq", &[], false, 1)
        .unwrap();
    let (b_open, _) = ledger
        .make(&proj, None, "Open prereq", &[], false, 2)
        .unwrap();

    let (t_drop, _) = ledger
        .make(&proj, None, "Blocked on dropped", &[], false, 3)
        .unwrap();
    ledger.attach(&t_drop.id, &proj.join("wt-drop"), 4).unwrap();
    ledger
        .set_after(&t_drop.id, std::slice::from_ref(&b_drop.id), "owner", 5)
        .unwrap();
    ledger.close(&b_drop.id, "dropped", 6).unwrap();

    let (t_wait, _) = ledger
        .make(&proj, None, "Blocked on open", &[], false, 7)
        .unwrap();
    ledger.attach(&t_wait.id, &proj.join("wt-wait"), 8).unwrap();
    ledger
        .set_after(&t_wait.id, std::slice::from_ref(&b_open.id), "owner", 9)
        .unwrap();

    let board = snap(&home, &[], &[]);
    let all = ledger.list().unwrap();
    let mut views: Vec<_> = all
        .iter()
        .cloned()
        .map(|t| {
            let blks = crate::ledger::blockers(&t, &all);
            let mut v = crate::ledger::view(t, &|_| crate::ledger::SeatNow::default(), vec![], "");
            v.blockers = blks;
            v
        })
        .collect();
    crate::ledger::enrich_views(&mut views, &std::collections::BTreeMap::new());

    for id in [&t_drop.id, &t_wait.id] {
        let card = find_card(&board, id);
        let view = views.iter().find(|v| &v.task.id == id).unwrap();
        assert_eq!(
            card["item_status"].as_str(),
            view.status.as_deref(),
            "status mismatch for {id}"
        );
        assert_eq!(
            card["why"].as_str(),
            view.why.as_deref(),
            "why mismatch for {id}"
        );
        assert_eq!(
            card["next_actor"].as_str(),
            view.next_actor.as_deref(),
            "next_actor mismatch for {id}"
        );
    }
    assert_eq!(find_card(&board, &t_drop.id)["item_status"], "needs_you");
    assert_eq!(find_card(&board, &t_wait.id)["item_status"], "waiting");

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn sf_a_manual_item_board_task_put_attaches_session_and_close_write_skips_code_items() {
    let home = temp_home("sfa-o208-wire");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);
    let (manual_item, _) = ledger
        .make(&proj, None, "Pure ledger manual item", &[], false, 1)
        .unwrap();
    let sessions = vec![make_session("w1", "codex-1", &proj, true, false)];

    let before = snap(&home, &sessions, &[]);
    assert_eq!(find_card(&before, &manual_item.id)["source"], "item");
    assert_eq!(find_card(&before, &manual_item.id)["is_code_item"], false);

    // SF-A: Owner Start session attaches a live session onto a pure ledger manual item via BoardTaskPut.
    serve(
        &home,
        &sessions,
        Writer::Owner,
        Request::Board(BoardReq::BoardTaskPut {
            id: manual_item.id.clone(),
            group: None,
            reference: None,
            receipt: None,
            waits_on: None,
            attachments: Some(vec![board::Attachment {
                session_id: "w1".into(),
                role: "worker".into(),
            }]),
        }),
    )
    .unwrap();

    let after = snap(&home, &sessions, &[]);
    let card = find_card(&after, &manual_item.id);
    assert_eq!(card["is_code_item"], true);
    assert_eq!(card["session_id"], "w1");
    assert!(
        !after
            .cards
            .iter()
            .any(|c| c["source"] == "session" && c["id"] == "w1"),
        "attached session must deduplicate onto its promoted item card"
    );

    // O2-08 close_write integration: agent BoardDone / BoardMove on a code item returns Ok(None)
    // so guard_board_close never closes the ledger item before serve refuses with CODE_ITEM_MOVE_REFUSED.
    let cw_done = board::rights::close_write(
        &home,
        &sessions,
        "w1",
        &Request::Board(BoardReq::BoardDone {
            id: manual_item.id.clone(),
            receipt: Some(Receipt {
                sha: "abc".into(),
                command: "cargo test".into(),
                result: "ok".into(),
            }),
        }),
    )
    .unwrap();
    assert!(
        cw_done.is_none(),
        "code-item BoardDone must skip close_write"
    );
    let cw_move = board::rights::close_write(
        &home,
        &sessions,
        "w1",
        &Request::Board(BoardReq::BoardMove {
            source: board::Source::Item,
            id: manual_item.id.clone(),
            column: "done".into(),
        }),
    )
    .unwrap();
    assert!(
        cw_move.is_none(),
        "code-item BoardMove must skip close_write"
    );

    // MUST-FIX 1: BoardPut into Done on any Source::Item card (manual or code) must return None from close_write
    // because serve/plan_put only applies BoardPut to Source::Manual cards.
    let (manual_item2, _) = ledger
        .make(&proj, None, "Second manual item", &[], false, 2)
        .unwrap();
    for item_id in [&manual_item.id, &manual_item2.id] {
        let cw_put = board::rights::close_write(
            &home,
            &sessions,
            "w1",
            &Request::Board(BoardReq::BoardPut {
                id: Some(item_id.clone()),
                title: "Renamed".into(),
                note: String::new(),
                session_id: None,
                column: Some("done".into()),
                work: None,
            }),
        )
        .unwrap();
        assert!(
            cw_put.is_none(),
            "BoardPut into Done on Source::Item {item_id} must skip close_write"
        );
    }

    // SHOULD-FIX 1: BoardTaskPut refuses >1 writer attachment on a manual item, refuses code items with a clear
    // error, and enforces one open task per session via seat_with_role (and agents cannot reach it).
    let sessions2 = vec![
        make_session("w1", "codex-1", &proj, true, false),
        make_session("w2", "codex-2", &proj, true, false),
    ];
    let multi_err = serve(
        &home,
        &sessions2,
        Writer::Owner,
        Request::Board(BoardReq::BoardTaskPut {
            id: manual_item2.id.clone(),
            group: None,
            reference: None,
            receipt: None,
            waits_on: None,
            attachments: Some(vec![
                board::Attachment {
                    session_id: "w1".into(),
                    role: "worker".into(),
                },
                board::Attachment {
                    session_id: "w2".into(),
                    role: "worker".into(),
                },
            ]),
        }),
    )
    .unwrap_err();
    assert!(multi_err.contains("at most one writer"), "{multi_err}");

    let code_err = serve(
        &home,
        &sessions2,
        Writer::Owner,
        Request::Board(BoardReq::BoardTaskPut {
            id: manual_item.id.clone(),
            group: None,
            reference: None,
            receipt: None,
            waits_on: None,
            attachments: Some(vec![board::Attachment {
                session_id: "w2".into(),
                role: "worker".into(),
            }]),
        }),
    )
    .unwrap_err();
    assert!(code_err.contains("code item"), "{code_err}");

    let agent_err = serve(
        &home,
        &sessions2,
        Writer::Session("w2"),
        Request::Board(BoardReq::BoardTaskPut {
            id: manual_item2.id.clone(),
            group: None,
            reference: None,
            receipt: None,
            waits_on: None,
            attachments: Some(vec![board::Attachment {
                session_id: "w2".into(),
                role: "worker".into(),
            }]),
        }),
    )
    .unwrap_err();
    assert!(agent_err.contains("not found"), "{agent_err}");

    // Attaching w1 (currently seated on manual_item) onto manual_item2 moves w1 off manual_item.
    serve(
        &home,
        &sessions2,
        Writer::Owner,
        Request::Board(BoardReq::BoardTaskPut {
            id: manual_item2.id.clone(),
            group: None,
            reference: None,
            receipt: None,
            waits_on: None,
            attachments: Some(vec![board::Attachment {
                session_id: "w1".into(),
                role: "worker".into(),
            }]),
        }),
    )
    .unwrap();
    let tasks_after = ledger.list().unwrap();
    let t1 = tasks_after.iter().find(|t| t.id == manual_item.id).unwrap();
    let t2 = tasks_after
        .iter()
        .find(|t| t.id == manual_item2.id)
        .unwrap();
    assert!(t1.seats.is_empty(), "w1 must leave prior open task");
    assert_eq!(t2.seats.len(), 1);
    assert_eq!(t2.seats[0].session, "w1");
    assert!(t2.ever_code);

    let _ = fs::remove_dir_all(&home);
}

/// One code item with writer `w1`, changed by `edit`, as the Board shows it beside `sessions`.
fn card_of_writer(
    tag: &str,
    sessions: &[Session],
    edit: impl FnMut(&mut crate::ledger::Task),
) -> Value {
    let home = temp_home(tag);
    let mut edit = edit;
    let ledger = Ledger::open(&home);
    let (item, _) = ledger
        .make(&home.join("proj"), None, "Item", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&item.id, "w1", "Builder", None, 2, &|_| true)
        .unwrap();
    ledger
        .change_task_with_wakes(&item.id, |t, _| {
            edit(t);
            Ok(true)
        })
        .unwrap();
    let task = ledger.of_seat("w1").unwrap();
    if let Some(mut review) = task.review {
        fs::create_dir_all(&task.place).unwrap();
        crate::ledger::policy_git(&task.place, &["init", "-q"]);
        crate::ledger::policy_git(&task.place, &["commit", "-qm", "initial", "--allow-empty"]);
        review.revision = crate::ledger::revision(&task.place).unwrap();
        ledger.fixture_review(&item.id, review).unwrap();
    }
    let card = find_card(&snap(&home, sessions, &[]), &item.id).clone();
    let _ = fs::remove_dir_all(&home);
    card
}

/// Writer `w1` after its agent quit, with one finished turn.
fn ended_writer() -> Session {
    let mut s = make_session("w1", "codex-1", Path::new("/proj"), false, false);
    s.agent_ended = true;
    s.completion_seq = 1;
    s
}

fn verdict(pass: bool, at: u64) -> crate::ledger::Review {
    crate::ledger::Review {
        revision: "r1".into(),
        pass,
        note: String::new(),
        by: "rev".into(),
        name: "Reviewer".into(),
        at,
        lead: false,
    }
}

fn assert_not_ready(card: &Value, why: &str) {
    assert_eq!(card["item_status"], "planned", "{card}");
    assert_eq!(card["state"], "idle", "{card}");
    assert_eq!(card["column"], "todo", "{card}");
    assert_eq!(card["why"], why, "{card}");
}

#[test]
fn ended_writer_without_result_is_not_review() {
    for (tag, sessions) in [("ended", vec![ended_writer()]), ("missing", vec![])] {
        let card = card_of_writer(tag, &sessions, |_| {});
        assert_not_ready(&card, "stopped with no result");
    }
}

#[test]
fn changes_requested_is_not_done() {
    for (tag, sessions) in [("rej-ended", vec![ended_writer()]), ("rej-missing", vec![])] {
        let card = card_of_writer(tag, &sessions, |t| {
            t.set_signal(Signal::new("w1", SignalOutcome::Done, None, "", 10));
            t.review = Some(verdict(false, 11));
        });
        assert_not_ready(&card, "changes requested");
    }
}

#[test]
fn failed_or_blocked_signal_is_not_review() {
    for (outcome, why) in [
        (SignalOutcome::Failed, "settled as failed"),
        (SignalOutcome::Blocked, "settled as blocked"),
    ] {
        let card = card_of_writer("unsuccessful", &[ended_writer()], |t| {
            t.set_signal(Signal::new("w1", outcome, None, "", 10));
        });
        assert_not_ready(&card, why);
    }
}

#[test]
fn the_newer_of_signal_and_verdict_decides_review() {
    let card = |signal: Option<(SignalOutcome, u64)>, review: Option<(bool, u64)>| {
        card_of_writer("newer", &[ended_writer()], |t| {
            if let Some((outcome, at)) = signal {
                t.set_signal(Signal::new("w1", outcome, None, "", at));
            }
            t.review = review.map(|(pass, at)| verdict(pass, at));
        })
    };
    let status = |signal, review| card(signal, review)["item_status"].clone();
    use SignalOutcome::{Done, Failed};
    assert_eq!(status(Some((Done, 10)), None), "review");
    assert_eq!(status(None, Some((true, 10))), "review");
    assert_eq!(status(Some((Done, 10)), Some((true, 11))), "review");
    // Reworked after the changes were requested: ready for another look.
    let reworked = card(Some((Done, 12)), Some((false, 11)));
    assert_eq!(reworked["item_status"], "review");
    assert_eq!(reworked["why"], "settled as done");
    // At the same time, the verdict decides.
    assert_eq!(status(Some((Done, 11)), Some((false, 11))), "planned");
    // An approval does not hide a later failure.
    assert_eq!(status(Some((Failed, 12)), Some((true, 11))), "planned");
}

#[test]
fn board_review_regression_brief_provenance_lineage_and_pins() {
    let home = temp_home("brief");
    let project = home.join("repo");
    let ledger = Ledger::open(&home);
    let (parent, _) = ledger
        .make(&project, None, "Mission", &[], false, 1)
        .unwrap();
    let (task, _) = ledger
        .make(&project, Some("lead"), "Change", &[], false, 2)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.parent = Some(parent.id.clone());
            t.after.push("gone".into());
            Ok(true)
        })
        .unwrap();
    let call = |v| {
        let req: BoardReq = serde_json::from_value(v).unwrap();
        serde_json::to_value(serve(&home, &[], Writer::Owner, req.into()).unwrap()).unwrap()
    };
    let response = call(json!({"op":"board_brief","id":task.id}));
    let brief = &response["briefing"];
    assert_eq!(brief["title"]["by"], "lead");
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.auto = true;
            Ok(true)
        })
        .unwrap();
    assert_eq!(
        call(json!({"op":"board_brief","id":task.id}))["briefing"]["title"]["by"],
        "seat"
    );
    assert_eq!(brief["route_line"]["by"], "core");
    assert_eq!(brief["review_stale"]["value"], false);
    assert_eq!(brief["lineage"][0]["item"], parent.id);
    assert_eq!(brief["blocked"][0]["value"]["stage"], "missing");
    call(json!({"op":"board_pin","id":task.id,"kind":"codex"}));
    assert_eq!(
        serde_json::to_value(ledger.place(&project)).unwrap()["pins"]["reviewer"],
        "codex"
    );
    fs::remove_dir_all(home).unwrap();
}

/// The date of a task in Done is its last move on the board, else its last change. In other columns it has none.
#[test]
fn done_date_of_a_task_is_its_last_move() {
    let home = temp_home("done-date");
    let ledger = Ledger::open(&home);
    let id = ledger
        .make(&home.join("proj"), None, "Task", &[], false, 1)
        .unwrap()
        .0
        .id;
    let date = || {
        let card = find_card(&snap(&home, &[], &[]), &id).clone();
        (card["column"].clone(), card["done_at"].clone())
    };
    ledger.close(&id, "done", 1000).unwrap();
    ledger
        .change_task_with_wakes(&id, |t, _| {
            t.updated = 9000;
            Ok(true)
        })
        .unwrap();
    assert_eq!(date(), (json!("done"), json!(9000)));
    let to = |column: &str| {
        let to = json!({"op": "board_move", "source": "item", "id": id, "column": column});
        let to = serde_json::from_value(to).unwrap();
        serve(&home, &[], Writer::Owner, Request::Board(to)).unwrap();
        find_card(&snap(&home, &[], &[]), &id)["last_moved_at"].clone()
    };
    to("todo");
    assert_eq!(date(), (json!("todo"), Value::Null));
    let moved = to("done");
    assert_eq!(date(), (json!("done"), moved));
    let _ = fs::remove_dir_all(&home);
}

fn mark_ready(ledger: &Ledger, id: &str) {
    ledger
        .change_task_with_wakes(id, |task, _| {
            task.ready = Some(Ready {
                at: 42,
                by: "owner".into(),
                session: None,
                role: "Builder".into(),
                worktree: None,
            });
            Ok(true)
        })
        .unwrap();
}

#[test]
fn released_manual_card_becomes_an_item_and_undo_does_not_release_it_again() {
    let home = temp_home("ready-undo");
    let ledger = Ledger::open(&home);
    let add = BoardReq::BoardAdd {
        title: "Manual card".into(),
        group: None,
        reference: None,
        waits_on: None,
        attachments: None,
        work: None,
    };
    let Reply::BoardSnapshot { board } =
        serve(&home, &[], Writer::Owner, Request::Board(add)).unwrap()
    else {
        panic!()
    };
    let manual = board
        .cards
        .iter()
        .find(|c| c["title"] == "Manual card")
        .unwrap();
    let id = manual["id"].as_str().unwrap();
    mark_ready(&ledger, id);
    let current = || find_card(&snap(&home, &[], &[]), id).clone();
    let promoted = current();
    assert_eq!(promoted["source"], "item");
    assert_eq!(
        promoted["ready"],
        json!({"role":"Builder","by":"owner","at":42})
    );
    let done = BoardReq::BoardMove {
        source: Source::Item,
        id: id.into(),
        column: "done".into(),
    };
    serve(&home, &[], Writer::Owner, Request::Board(done)).unwrap();
    let record = || {
        ledger
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    };
    assert!(record().closed.is_some() && record().ready.is_none());
    let undo = crate::api::BoardTaskRequest::BoardUndo { id: id.into() };
    board::handle_task(&home, &[], undo, "owner").unwrap();
    assert!(record().closed.is_none() && record().ready.is_none());
}

#[test]
fn ready_now_follows_blockers_claims_custody_breakers_wait_damage_and_remote_pin() {
    let home = temp_home("ready-now");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let ledger = Ledger::open(&home);
    let make = |title, at| {
        ledger
            .make(&proj, None, title, &[], false, at)
            .unwrap()
            .0
            .id
    };
    let (blocker, code, plain) = (make("First", 1), make("Code", 2), make("Plain", 3));
    ledger.attach(&code, &proj.join("wt"), 4).unwrap();
    let state = |id: &str, can: bool, ready: bool| {
        let view = snap(&home, &[], &[]);
        let c = find_card(&view, id);
        assert_eq!(c["can_ready"], can, "{id}");
        assert_eq!(c["ready_now"], ready, "{id}");
    };
    for id in [&code, &plain] {
        ledger
            .set_after(id, std::slice::from_ref(&blocker), "owner", 5)
            .unwrap();
        state(id, true, false);
        mark_ready(&ledger, id);
        state(id, true, false);
    }
    ledger.close(&blocker, "done", 20).unwrap();
    for id in [&code, &plain] {
        state(id, true, true);
    }
    let change = |edit: fn(&mut crate::ledger::Task), can, ready| {
        ledger
            .change_task_with_wakes(&plain, |t, _| {
                edit(t);
                Ok(true)
            })
            .unwrap();
        state(&plain, can, ready);
    };
    change(
        |t| {
            t.set_wait(Wait::new(WaitOn::Other, "external", "owner", 21).unwrap())
                .unwrap()
        },
        true,
        false,
    );
    change(
        |t| {
            t.wait = None;
            t.custody.holder = crate::ledger::CustodyHolder::Owner
        },
        false,
        false,
    );
    change(
        |t| {
            t.custody.holder = crate::ledger::CustodyHolder::Agent;
            t.watch.breaker_open = true
        },
        false,
        false,
    );
    change(|t| t.watch.breaker_open = false, true, true);
    for remote in [true, false] {
        ledger
            .set_rule(&proj, |p| {
                p.default_machine = remote.then(|| "studio".into());
                Ok(())
            })
            .unwrap();
        state(&plain, !remote, !remote);
    }
    let edit = |args: &[&str]| crate::ledger::road::operate_in_test(&home, &proj, args);
    edit(&["link", &plain]);
    edit(&["defer", &plain, "Rain"]);
    state(&plain, false, false);
    assert_eq!(find_card(&snap(&home, &[], &[]), &plain)["not_now"], true);
    let dir = home.join("roads");
    let stem = crate::ledger::road::test_stem(&home, &proj);
    fs::write(dir.join(format!("{stem}.json.v1.x.aside")), "{}").unwrap();
    state(&code, false, false);
}

/// A Board that cannot read the tasks says so: no Board without them, no card deleted, no question taken away.
#[test]
fn an_unreadable_ledger_keeps_the_card_and_the_questions() {
    let home = temp_home("unread-ledger");
    let proj = home.join("proj");
    let ledger = Ledger::open(&home);
    let put = BoardReq::BoardPut {
        id: None,
        title: "Manual card".into(),
        note: String::new(),
        session_id: None,
        column: None,
        work: None,
    };
    serve(&home, &[], Writer::Owner, Request::Board(put)).unwrap();
    let id = snap(&home, &[], &[]).cards[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (task, _) = ledger.make(&proj, None, "Asks", &[], false, 1).unwrap();
    ledger.attach(&task.id, &proj.join("wt"), 2).unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_ask(Ask::new("ask-1", "Which?", vec![], "s-asker", 3)?)?;
            Ok(true)
        })
        .unwrap();
    board::observe(&home, Vec::new).unwrap();
    let asked = || board::decisions(&home).iter().any(|d| d.id == task.id);
    assert!(asked());
    let (file, cards) = (home.join("ledger.json"), home.join("board.json"));
    let (good, before) = (fs::read(&file).unwrap(), fs::read(&cards).unwrap());
    fs::write(&file, "{ not json").unwrap();
    for request in [
        BoardReq::BoardDelete { id: id.clone() },
        BoardReq::BoardSnapshot,
    ] {
        let why = serve(&home, &[], Writer::Owner, Request::Board(request)).unwrap_err();
        assert!(why.contains("ledger.json"), "{why}");
    }
    assert_eq!(fs::read(&cards).unwrap(), before);
    // Past the time after which an unchanged Board is published again.
    std::thread::sleep(std::time::Duration::from_millis(150));
    let why = board::observe(&home, Vec::new).unwrap_err();
    assert!(why.contains("ledger.json"), "{why}");
    assert!(asked(), "the question stays");
    fs::write(&file, good).unwrap();
    board::observe(&home, Vec::new).unwrap();
    assert!(asked());
    let _ = fs::remove_dir_all(&home);
}

/// A card and its task change together. When one file cannot be read or written, the request is an error, and the card
/// is not gone while its task stays (or the other way round).
#[test]
fn a_card_and_its_task_change_together_or_the_request_is_an_error() {
    let home = temp_home("mirror");
    let ledger = Ledger::open(&home);
    let put = |id: Option<String>, title: &str| BoardReq::BoardPut {
        id,
        title: title.into(),
        note: String::new(),
        session_id: None,
        column: None,
        work: None,
    };
    let ask = |request| serve(&home, &[], Writer::Owner, Request::Board(request));
    ask(put(None, "Manual card")).unwrap();
    let id = snap(&home, &[], &[]).cards[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (file, cards) = (home.join("ledger.json"), home.join("board.json"));
    let before = fs::read(&cards).unwrap();
    for request in [
        put(Some(id.clone()), "New title"),
        BoardReq::BoardMove {
            source: Source::Manual,
            id: id.clone(),
            column: "review".into(),
        },
        BoardReq::BoardDelete { id: id.clone() },
    ] {
        let name = format!("{request:?}");
        crate::store::FAIL_WRITE.set(Some(file.clone()));
        ask(request).expect_err(&name);
        assert!(crate::store::FAIL_WRITE.take().is_none(), "{name}");
        assert_eq!(fs::read(&cards).unwrap(), before, "{name}");
    }
    let mut saved = 0;
    for good in 0..20 {
        ask(put(None, "Deleted")).unwrap();
        let all = snap(&home, &[], &[]).cards;
        let card = all.iter().find(|c| c["title"] == "Deleted").unwrap();
        let id = card["id"].as_str().unwrap().to_string();
        crate::store::FAIL_READ.set(Some((file.clone(), good, 2)));
        let done = ask(BoardReq::BoardDelete { id: id.clone() }).map(drop);
        let failed = crate::store::read_failed();
        let task = ledger.list().unwrap().iter().any(|t| t.id == id);
        let all = snap(&home, &[], &[]).cards;
        let card = all.iter().any(|c| c["id"] == id.as_str());
        assert_eq!(card, task, "read {good}: {done:?}");
        match done {
            Ok(()) => assert!(!card, "read {good}"),
            // The delete is saved; only the Board after it could not be read.
            Err(why) if !card => {
                assert!(why.starts_with("The change is saved"), "{why}");
                saved += 1;
            }
            Err(_) => ask(BoardReq::BoardDelete { id }).map(drop).unwrap(),
        }
        if !failed {
            break;
        }
    }
    assert_eq!(saved, 1);
    // A new card: when it is saved and the Board after it is not, the reason says so.
    for good in 0..20 {
        let title = format!("Put {good}");
        crate::store::FAIL_READ.set(Some((file.clone(), good, 2)));
        let done = ask(put(None, &title)).map(drop);
        let failed = crate::store::read_failed();
        let kept = (snap(&home, &[], &[]).cards.iter()).any(|c| c["title"] == title.as_str());
        let said = done
            .as_ref()
            .map_or_else(|e| e.starts_with("The change is saved"), |_| true);
        assert_eq!(kept, said, "read {good}: {done:?}");
        if !failed {
            break;
        }
    }
    // One failed read of an unchanged file leaves its mark only until the next tick.
    board::observe(&home, Vec::new).unwrap();
    crate::store::FAIL_READ.set(Some((cards.clone(), 0, 2)));
    ask(BoardReq::BoardSnapshot).unwrap_err();
    assert_eq!(crate::store::unread::list(&home)[0].file, "board.json");
    board::observe(&home, Vec::new).unwrap();
    assert_eq!(crate::store::unread::list(&home), []);
    // A damaged file that the user moved away leaves no mark.
    fs::write(&cards, "{ not json").unwrap();
    board::observe(&home, Vec::new).unwrap_err();
    assert_eq!(crate::store::unread::list(&home)[0].file, "board.json");
    fs::remove_file(&cards).unwrap();
    board::observe(&home, Vec::new).unwrap();
    assert_eq!(crate::store::unread::list(&home), []);
    let _ = fs::remove_dir_all(&home);
}
