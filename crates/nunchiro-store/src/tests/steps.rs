use super::*;
use serde_json::{Value, json};

/// Saves the record as it was and then as it is, each in one save, and gives the rows of the second save.
fn rows(kind: &str, was: &Value, now: &Value) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    for v in [was, now] {
        let saved = store.save(&cause(), |t| match v {
            Value::Null => t.remove(kind, "k"),
            v => t.put(kind, "k", 0, None, v.to_string()),
        });
        saved.unwrap();
    }
    let db = Connection::open(&path).unwrap();
    let sql = "SELECT kind || ' ' || coalesce(stays, '-') || ' ' || coalesce(was, '-') || ' ' || coalesce(now, '-')
        FROM change WHERE save = (SELECT max(id) FROM save) ORDER BY n";
    let mut sql = db.prepare(sql).unwrap();
    let all = sql.query_map([], |r| r.get(0)).unwrap();
    all.map(Result::unwrap).collect()
}

#[test]
fn a_change_says_what_it_was_and_how_long_it_stays() {
    let task = |more: Value| {
        let mut task = json!({"id": "t1", "created": 1, "title": "a"});
        let all = more.as_object().unwrap().clone();
        task.as_object_mut().unwrap().extend(all);
        task
    };
    let plain = task(json!({}));
    let seat = json!({"session": "s1", "model": "m1", "briefed": false});
    let long = "x".repeat(500);
    for (kind, was, now, want) in [
        ("task", Value::Null, plain.clone(), vec![r#"task 1 - {"created":1,"id":"t1","title":"a"}"#.to_string()]),
        ("task", plain.clone(), task(json!({"title": "b"})), vec![r#"task 0 {"title":"a"} {"title":"b"}"#.into()]),
        ("task", plain.clone(), task(json!({"notes": [long]})), vec![r#"task 0 {} {"notes":{"bytes":504}}"#.into()]),
        ("task", plain.clone(), task(json!({"closed": {"how": "done"}})), vec![r#"task 1 {} {"closed":{"how":"done"}}"#.into()]),
        ("task", plain.clone(), Value::Null, vec![r#"task 1 {"created":1,"id":"t1","title":"a"} -"#.into()]),
        // A new worker, and the same one with another model. That it was briefed is no step.
        ("task", plain.clone(), task(json!({"seats": [seat]})), vec![
            r#"task 1 {} {"seats":[{"briefed":false,"model":"m1","session":"s1"}]}"#.into(),
            r#"worker 1 - {"model":"m1","session":"s1"}"#.into(),
        ]),
        ("task", task(json!({"seats": [seat]})), task(json!({"seats": [{"session": "s1", "model": "m2"}]})), vec![
            r#"task 1 {"seats":[{"briefed":false,"model":"m1","session":"s1"}]} {"seats":[{"model":"m2","session":"s1"}]}"#.into(),
            r#"worker 1 - {"model":"m2","session":"s1"}"#.into(),
        ]),
        ("task", task(json!({"seats": [seat]})), task(json!({"seats": [{"session": "s1", "model": "m1", "briefed": true}]})), vec![
            r#"task 0 {"seats":[{"briefed":false,"model":"m1","session":"s1"}]} {"seats":[{"briefed":true,"model":"m1","session":"s1"}]}"#.into(),
        ]),
        ("task", plain.clone(), task(json!({"review": {"pass": true}})), vec![
            r#"task 1 {} {"review":{"pass":true}}"#.into(),
            r#"review 1 - {"pass":true}"#.into(),
        ]),
        // A review that goes with its folder is no result.
        ("task", task(json!({"review": {"pass": true}})), plain.clone(), vec![r#"task 0 {"review":{"pass":true}} {}"#.into()]),
        ("place", json!({"coordinator": "a"}), json!({"coordinator": "b"}), vec![r#"place 1 {"coordinator":"a"} {"coordinator":"b"}"#.into()]),
        ("place", json!({"way": "a"}), json!({"way": "b"}), vec![r#"place 0 {"way":"a"} {"way":"b"}"#.into()]),
        ("resolved", Value::Null, json!(5), vec![r#"resolved 1 - {"value":5}"#.into()]),
        ("resolved", json!(5), Value::Null, vec![r#"resolved 0 {"value":5} -"#.into()]),
        ("card", json!({"title": "a"}), Value::Null, vec![r#"card 1 {"title":"a"} -"#.into()]),
        ("seen", json!(1), json!(2), vec![r#"seen 0 {"value":1} {"value":2}"#.into()]),
        ("a new kind", json!({"a": 1}), json!({"a": 2}), vec![r#"a new kind - {"a":1} {"a":2}"#.into()]),
    ] {
        assert_eq!(rows(kind, &was, &now), want);
    }
}

#[test]
fn a_save_with_a_key_step_stays_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    let saved = store.save(&cause(), |t| {
        t.put("seen", "s1", 0, None, "1".into())?;
        t.put("a new kind", "k", 0, None, "{}".into())?;
        t.put("old_task", "t1@1", 0, None, "{}".into())
    });
    saved.unwrap();
    store
        .save(&cause(), |t| t.put("seen", "s1", 0, None, "2".into()))
        .unwrap();
    let db = Connection::open(&path).unwrap();
    let all =
        "SELECT group_concat(kind || coalesce(stays, '-')) FROM (SELECT * FROM change ORDER BY n)";
    let all: String = db.query_row(all, [], |r| r.get(0)).unwrap();
    assert_eq!(all, "a new kind-,old_task1,seen1,seen0");
}

#[test]
fn what_is_seen_again_gives_a_row_only_when_it_differs() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    for model in ["m1", "m1", "m2"] {
        let saved = store.save(&cause(), |t| {
            t.noted("worker", "t1@1", "s1", &json!({"model": model}))?;
            t.noted("worker", "t1@1", "s2", &json!({"model": "m1"}))
        });
        saved.unwrap();
    }
    let last = store.read().last_noted("worker", "t1@1", "s1");
    assert_eq!(last, Some(json!({"model": "m2"})));
    let db = Connection::open(&path).unwrap();
    let all = "SELECT group_concat(now, ' ') FROM (SELECT now FROM change WHERE kind = 'worker' ORDER BY n)";
    let all: String = db.query_row(all, [], |r| r.get(0)).unwrap();
    assert_eq!(all, r#"{"model":"m1"} {"model":"m1"} {"model":"m2"}"#);
}
