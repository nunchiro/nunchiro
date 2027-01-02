//! On a home with the task database a card and its task are one save.
use super::*;
use crate::{api::BoardReq, database, ledger::Ledger};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};

#[test]
fn a_card_and_its_task_are_one_save() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ask = |request| handle(&home, &[], Request::Board(request));
    let put = |id: Option<String>, title: &str| BoardReq::BoardPut {
        id,
        title: title.into(),
        note: String::new(),
        session_id: None,
        column: None,
        work: None,
    };
    ask(put(None, "First")).unwrap();
    let files = ["ledger.json", "board.json"].map(|f| home.join(f));
    let old = files.each_ref().map(|f| fs::read(f).ok());
    for half in ["prepare", "finish"] {
        database::move_home(&home, half).unwrap();
    }
    let _running = database::start(&home).unwrap();
    let store = database::of(&home).unwrap().unwrap();
    let card = || persistence::Disk::load(&home).unwrap().manual[0].clone();
    let id = card().id;
    let task = || {
        Ledger::open(&home)
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
    };
    assert!(task().is_some(), "the card has its task");

    let saves = store.read().saves;
    ask(put(Some(id.clone()), "Second")).unwrap();
    assert_eq!(
        (card().title, task().unwrap().title),
        ("Second".into(), "Second".into())
    );
    assert_eq!(store.read().saves, saves + 1, "one save for both");

    // The second half fails: the first one is not saved either.
    let before = store.read();
    let failed = crate::ledger::together(&home, || {
        Ledger::open(&home).remove_manual_item(&id)?;
        assert!(task().is_none(), "the open save sees its own change");
        let mut disk = persistence::Disk::load(&home)?;
        disk.manual.push(disk.manual[0].clone());
        disk.save(&home)
    });
    assert!(failed.is_err());
    assert_eq!(store.read(), before);
    assert!(task().is_some());

    let saves = store.read().saves;
    ask(put(None, "With its task")).unwrap();
    assert_eq!(store.read().saves, saves + 1, "also a new card");
    let made = persistence::Disk::load(&home).unwrap().manual.remove(1);
    let listed = Ledger::open(&home).list().unwrap();
    assert!(listed.iter().any(|t| t.id == made.id));
    ask(BoardReq::BoardDelete { id: made.id }).unwrap();

    let saves = store.read().saves;
    ask(BoardReq::BoardDelete { id: id.clone() }).unwrap();
    assert!(task().is_none() && persistence::Disk::load(&home).unwrap().manual.is_empty());
    assert_eq!(store.read().saves, saves + 1, "one save for both");
    assert_eq!(files.each_ref().map(|f| fs::read(f).ok()), old);
}

/// A look at the Board can begin before another request and end after it. It must not write what it read.
#[test]
fn a_look_at_the_board_brings_no_deleted_card_back() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    title(&home, 0);
    let ledger = Ledger::open(&home);
    let load = || persistence::Disk::load(&home).unwrap();
    // An open card from before the cards had tasks, and a finished one.
    let mut disk = load();
    let open = disk.manual[0].id.clone();
    disk.item_meta.clear();
    let done = disk
        .columns
        .iter()
        .find(|c| c.states.contains(&State::Done));
    let mut card = disk.manual[0].clone();
    (card.id, card.column) = (crate::store::new_id().unwrap(), done.unwrap().id.clone());
    let finished = card.id.clone();
    disk.manual.push(card);
    disk.save(&home).unwrap();
    ledger.remove_manual_item(&open).unwrap();
    for half in ["prepare", "finish"] {
        database::move_home(&home, half).unwrap();
    }
    let _running = database::start(&home).unwrap();

    let (mut old, mut tasks) = (load(), ledger.list().unwrap());
    let delete = BoardReq::BoardDelete { id: finished };
    handle(&home, &[], Request::Board(delete)).unwrap();
    items::project(&home, &mut old, &[], &mut tasks, None).unwrap();
    let left: Vec<_> = load().manual.into_iter().map(|c| c.id).collect();
    assert_eq!(left, std::slice::from_ref(&open));

    // A look alone gives an old card its task too, inside its own save.
    ledger.remove_manual_item(&open).unwrap();
    let mut disk = load();
    disk.item_meta.clear();
    crate::ledger::together(&home, || disk.save(&home)).unwrap();
    handle(&home, &[], Request::Board(BoardReq::BoardSnapshot)).unwrap();
    assert!(ledger.list().unwrap().iter().any(|t| t.id == open));
}

/// A finished card that is deleted: an Undo brings back the card only, so its closed task must stay beside the list.
#[test]
fn a_deleted_finished_card_keeps_its_task() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    title(&home, 0);
    for half in ["prepare", "finish"] {
        database::move_home(&home, half).unwrap();
    }
    let _running = database::start(&home).unwrap();
    let disk = persistence::Disk::load(&home).unwrap();
    let id = disk.manual[0].id.clone();
    let done = disk
        .columns
        .iter()
        .find(|c| c.states.contains(&State::Done));
    let moved = BoardReq::BoardMove {
        source: Source::Manual,
        id: id.clone(),
        column: done.unwrap().id.clone(),
    };
    for request in [moved, BoardReq::BoardDelete { id: id.clone() }] {
        handle(&home, &[], Request::Board(request)).unwrap();
    }
    assert!(Ledger::open(&home).list().unwrap().is_empty());
    let left = database::of(&home).unwrap().unwrap().read().old_tasks();
    let left = left.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(
        (&left[0]["id"], &left[0]["title"]),
        (&id.into(), &"Title 0".into())
    );
}

/// The user edits one card while the cards of closed tasks go to Done: no change may write over the other one.
#[test]
fn an_answer_and_a_retired_card_keep_both_changes() {
    const ROUNDS: usize = 40;
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    title(&home, 0);
    let mut disk = persistence::Disk::load(&home).unwrap();
    for n in 0..ROUNDS {
        let mut card = disk.manual[0].clone();
        card.id = crate::store::new_id().unwrap();
        card.session_id = Some(format!("seat{n}"));
        disk.manual.push(card);
    }
    disk.save(&home).unwrap();
    Ledger::open(&home)
        .make(&home, None, "Base", &[], false, 1)
        .unwrap();
    for half in ["prepare", "finish"] {
        database::move_home(&home, half).unwrap();
    }
    let _running = database::start(&home).unwrap();
    let load = || persistence::Disk::load(&home).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| {
            for n in 1..=ROUNDS {
                title(&home, n);
                assert_eq!(load().manual[0].title, format!("Title {n}"));
            }
        });
        for n in 0..ROUNDS {
            retire_task(&home, &[format!("seat{n}")], "done").unwrap();
        }
    });
    let disk = load();
    let done = disk
        .columns
        .iter()
        .find(|c| c.states.contains(&State::Done));
    let done = &done.unwrap().id;
    let open = disk.manual[1..]
        .iter()
        .filter(|c| c.column != *done)
        .count();
    assert_eq!((disk.manual[0].title.as_str(), open), ("Title 40", 0));
}

/// The process ends here, as by a power cut, at its save number STORE_SAVE.
pub(crate) fn stop(at: &str) {
    static LEFT: AtomicU32 = AtomicU32::new(0);
    if std::env::var("STORE_STOP").is_ok_and(|stop| stop == at) {
        let save: u32 = std::env::var("STORE_SAVE").unwrap().parse().unwrap();
        if LEFT.fetch_add(1, Ordering::Relaxed) + 1 == save {
            unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
            // This thread can run on for a moment before the signal ends it.
            loop {
                std::thread::park();
            }
        }
    }
}
/// The card with its task, and the plan of the project of `home`.
fn title(home: &Path, n: usize) {
    let id = persistence::Disk::load(home)
        .unwrap()
        .manual
        .first()
        .map(|c| c.id.clone());
    let put = BoardReq::BoardPut {
        id,
        title: format!("Title {n}"),
        note: String::new(),
        session_id: None,
        column: None,
        work: None,
    };
    handle(home, &[], Request::Board(put)).unwrap();
}
fn road(home: &Path, words: &[&str]) {
    crate::ledger::road::operate_in_test(home, home, words);
}
fn plan_cards(home: &Path) -> Vec<String> {
    let store = database::of(home).unwrap().unwrap();
    let plan = store
        .read()
        .plan(home.to_str().unwrap(), false)
        .unwrap()
        .unwrap();
    let plan: serde_json::Value = serde_json::from_str(&plan).unwrap();
    let stages = plan["stages"].as_array().unwrap().iter();
    let cards = stages.flat_map(|s| s["cards"].as_array().unwrap());
    cards.map(|c| c["id"].as_str().unwrap().into()).collect()
}
/// Change `n`: a new title of the card and its task, a new idea, or a task from this idea.
fn change(home: &Path, n: usize) {
    match n % 3 {
        1 => title(home, n),
        2 => road(home, &["idea", "add", &format!("Idea {n}")]),
        _ => {
            let cards = plan_cards(home);
            let idea = cards.iter().find(|id| id.starts_with('i')).unwrap();
            road(home, &["idea", "convert", idea]);
        }
    }
}
/// The title, the ideas of the plan and its tasks after `n` changes.
fn after(n: usize) -> (String, usize, usize) {
    let titled = if n == 0 { 0 } else { n - (n - 1) % 3 };
    let (ideas, tasks) = ((n + 1) / 3, n / 3);
    (format!("Title {titled}"), ideas - tasks, tasks)
}
fn now(home: &Path) -> (String, usize, usize) {
    let card = persistence::Disk::load(home).unwrap().manual.remove(0);
    let tasks = Ledger::open(home).list().unwrap();
    let tasks = tasks.iter().filter(|t| t.title != "Base");
    let (own, made): (Vec<_>, Vec<_>) = tasks.partition(|t| t.id == card.id);
    assert_eq!(own[0].title, card.title, "the card and its task");
    let (ideas, named): (Vec<_>, Vec<_>) = plan_cards(home)
        .into_iter()
        .partition(|id| id.starts_with('i'));
    let made: std::collections::BTreeSet<_> = made
        .into_iter()
        .map(crate::ledger::road::card_key)
        .collect();
    assert_eq!(
        made,
        named.iter().cloned().collect(),
        "the plan and its tasks"
    );
    (card.title, ideas.len(), named.len())
}

/// 20 stops with signal 9: three at each place of a save, and eight at any time. After the next start each change is there
/// whole or not at all, and each one that was answered is there.
#[test]
fn a_stop_leaves_each_change_whole_or_not_there() {
    let places = ["edited", "half", "given", "saved"];
    let placed = (0..12).map(|n| (places[n % 4], n / 4 + 1));
    for (at, save) in placed.chain((0..8).map(|n| ("", n + 1))) {
        let dir = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(dir.path()).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("board::database_tests::the_process_that_is_stopped")
            .env("STORE_DIR", &home)
            .env("STORE_STOP", at)
            .env("STORE_SAVE", save.to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut answered = 0;
        for line in lines.map_while(Result::ok) {
            let Some((_, n)) = line.rsplit_once("answered ") else {
                continue;
            };
            answered = n.parse().unwrap();
            if at.is_empty() && answered == save {
                let (from, wait) = (std::time::Instant::now(), 300 * save as u128);
                while from.elapsed().as_micros() < wait {
                    std::hint::spin_loop();
                }
                child.kill().unwrap();
            }
        }
        let end = child.wait().unwrap();
        let signal = std::os::unix::process::ExitStatusExt::signal(&end);
        assert_eq!(signal, Some(libc::SIGKILL), "{at} {save}: {end:?}");
        let _running = database::start(&home).unwrap();
        let found = now(&home);
        let done = (answered..=answered + 1).find(|n| after(*n) == found);
        let done = done.unwrap_or_else(|| panic!("{at} {save}: {answered} answered, {found:?}"));
        if !at.is_empty() {
            assert_eq!(done - answered, usize::from(at == "saved"), "{at} {save}");
        }
        // One save has more than one place of this kind.
        if !["", "half"].contains(&at) {
            assert_eq!(answered, save - 1, "{at} {save}");
        }
        change(&home, done + 1);
        assert_eq!(now(&home), after(done + 1), "{at} {save}: the next change");
    }
}
/// Only the stop test gives it a home, in a process of its own.
#[test]
fn the_process_that_is_stopped() {
    let Some(home) = std::env::var_os("STORE_DIR").map(std::path::PathBuf::from) else {
        return;
    };
    // Not in the process that looks afterwards: its check of the Board files would open the database again.
    title(&home, 0);
    // A plan file says only the hash of its project: the move knows the project by its task.
    Ledger::open(&home)
        .make(&home, None, "Base", &[], false, 1)
        .unwrap();
    road(&home, &["stage", "add", "Next"]);
    for half in ["prepare", "finish"] {
        database::move_home(&home, half).unwrap();
    }
    let _running = database::start(&home).unwrap();
    for n in 1..240 {
        change(&home, n);
        println!("answered {n}");
    }
}
