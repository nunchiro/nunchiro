//! On a home with the task database a card and its task are one save.
use super::*;
use crate::{api::BoardReq, database, ledger::Ledger};
use std::fs;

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
    database::start(&home).unwrap();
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
    ask(BoardReq::BoardDelete { id: id.clone() }).unwrap();
    assert!(task().is_none() && persistence::Disk::load(&home).unwrap().manual.is_empty());
    assert_eq!(store.read().saves, saves + 1, "one save for both");
    assert_eq!(files.each_ref().map(|f| fs::read(f).ok()), old);
    drop(store);
    database::stop(&home);
}
