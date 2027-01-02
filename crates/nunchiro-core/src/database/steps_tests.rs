use super::*;
use crate::{database, ledger::Ledger, pr_live};
use nunchiro_store::Store;
use std::fs;

/// The steps of one kind that are in the database of `home`, in their order.
fn rows(store: &Store, kind: &str, of: &str) -> Option<Value> {
    store.read().last_noted(kind, "t1@1", of)
}

#[test]
fn a_worker_and_a_merge_are_noted_once_and_again_when_they_differ() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    let file = home.join("ledger.json");
    let mut all: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    all["tasks"][0]["seats"] =
        json!([{"session": "s1", "name": "n", "role": "r", "writes": true, "at": 1}]);
    all["tasks"][0]["links"] = json!([{"kind": "pr", "repo": "O/r", "number": 7}]);
    fs::write(&file, all.to_string()).unwrap();
    database::move_home(&home, "prepare").unwrap();
    database::move_home(&home, "finish").unwrap();
    database::start(&home).unwrap();
    let store = database::of(&home).unwrap().unwrap();

    let run = |model: &str, permission: &str| {
        let run =
            json!({"session": "s1", "model": model, "effort": "high", "permission": permission});
        vec![("s1".to_string(), run), ("no task".to_string(), json!({}))]
    };
    let answer = |state: &str| {
        let pull = json!({"number": 7, "state": state, "baseRefName": "main", "mergedAt": "T", "mergeCommit": {"oid": "c0"}});
        json!({"data": {"repository": {"p7": pull}}}).to_string()
    };
    let merges = |state: &str| {
        pr_live::note_merges("O", "r", &[7], answer(state).as_bytes());
        let mut all = pr_live::merges();
        all.retain(|(repo, _), _| repo == "o/r");
        all
    };
    note(&home, run("m1", "ask"), merges("OPEN")).unwrap();
    let mac = machine_id(&home);
    let worker = |model: &str| json!({"session": "s1", "model": model, "effort": "high", "permission": "ask", "mac": mac});
    assert_eq!(rows(&store, "worker", "s1"), Some(worker("m1")));
    assert_eq!(rows(&store, "merge", "o/r#7"), None);

    // Another model in the middle is a row, and the permission stays that of the start.
    note(&home, run("m2", "full-access"), merges("MERGED")).unwrap();
    assert_eq!(rows(&store, "worker", "s1"), Some(worker("m2")));
    let merge =
        json!({"repo": "O/r", "number": 7, "base": "main", "merge_commit": "c0", "merged_at": "T"});
    assert_eq!(rows(&store, "merge", "o/r#7"), Some(merge));

    let n = store.read().n;
    *LAST.lock().unwrap() = None;
    note(&home, run("m2", "full-access"), merges("MERGED")).unwrap();
    assert_eq!(store.read().n, n, "nothing new is no row");
    database::stop(&home);
}
