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
        // The app takes the review from a worker that got no brief.
        ("task", task(json!({"seats": [seat]})), task(json!({"seats": [{"session": "s1", "model": "m1", "verdict": false, "kind": "codex"}]})), vec![
            r#"task 0 {"seats":[{"briefed":false,"model":"m1","session":"s1"}]} {"seats":[{"kind":"codex","model":"m1","session":"s1","verdict":false}]}"#.into(),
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

/// The words of the user in a package, a plan and a card of the Board: one rule for every way to write them.
#[test]
fn the_words_of_a_package_a_plan_and_a_card_stay_when_they_are_replaced() {
    let quote = |text: &str| json!({"text": text, "who": "K", "by": "a session", "at": 3});
    let brief = json!({"session": "s1", "name": "n", "text": "b".repeat(900), "at": 5});
    let background = |text: &str| json!({"background": {"text": text, "by": "the user", "at": 4}});
    let see = json!({"text": "a page", "approved": {"by": "the user", "at": 6}, "at": 2});
    let goal = |text: &str| json!({"stages": [{"name": "Now", "goal": text, "cards": [{"id": "i1", "title": "idea"}, {"id": "t1@1", "title": "task"}]}]});
    let note = |text: &str| json!({"title": "a", "note": text, "column": "next"});
    let brief_row = format!("step brief t1@1 {brief}");
    for (who, kind, was, now, want, stays) in [
        (
            "s1",
            "package",
            json!({}),
            json!({"excerpt": [quote("long")]}),
            vec!["quote K false long"],
            true,
        ),
        // Taken out again: the row of the words stays, and that they went.
        (
            "s1",
            "package",
            json!({"excerpt": [quote("long")]}),
            json!({}),
            vec![],
            true,
        ),
        (
            "user",
            "package",
            background("old"),
            background("new"),
            vec!["background user true new"],
            true,
        ),
        (
            "s1",
            "package",
            background("old"),
            background("new"),
            vec!["background the user false new"],
            true,
        ),
        (
            "user",
            "package",
            json!({}),
            json!({"see": [see]}),
            vec!["approved the user true a page", "see user true a page"],
            true,
        ),
        (
            "s1",
            "package",
            json!({}),
            json!({"links": [{"target": "x"}]}),
            vec![],
            false,
        ),
        (
            "rule",
            "package",
            json!({}),
            json!({"briefs": [brief]}),
            vec![brief_row.as_str()],
            true,
        ),
        (
            "user",
            "road",
            goal("old"),
            goal("new"),
            vec!["goal user true new"],
            true,
        ),
        (
            "core",
            "road",
            json!({}),
            goal("new"),
            vec!["goal user false new", "idea user false idea"],
            true,
        ),
        ("s1", "road", goal("old"), goal("new"), vec![], false),
        (
            "user",
            "card",
            note("old"),
            note("new"),
            vec!["note user true new"],
            true,
        ),
        ("s1", "card", note("old"), note("new"), vec![], false),
        (
            "s1",
            "card",
            note("a"),
            json!({"title": "a", "note": "a", "column": "done"}),
            vec![],
            true,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (store, path) = fresh(dir.path());
        let save = |who: &str, v: &Value| {
            let cause = Cause {
                who: who.into(),
                ..cause()
            };
            let key = if kind == "card" { "c1" } else { "t1" };
            store
                .save(&cause, |t| t.put(kind, key, 0, None, v.to_string()))
                .unwrap();
        };
        let task = json!({"id": "t1", "created": 1}).to_string();
        store
            .save(&cause(), |t| t.put("task", "t1", 0, None, task))
            .unwrap();
        save(who, &was);
        let (_, n) = store.save(&cause(), |_| Ok(())).unwrap();
        save(who, &now);
        let db = Connection::open(&path).unwrap();
        let sql = format!("SELECT text FROM (
            SELECT n, 'step ' || kind || ' ' || key || ' ' || now AS text FROM change WHERE was IS NULL AND n > {n}
            UNION SELECT n, part || ' ' || who || ' ' || iif(heard, 'true', 'false') || ' ' || text FROM words WHERE n > {n} AND at > 0)
            ORDER BY n");
        let mut sql = db.prepare(&sql).unwrap();
        let rows = sql.query_map([], |r| r.get::<_, String>(0)).unwrap();
        let rows: Vec<String> = rows.map(Result::unwrap).collect();
        assert_eq!(rows, want, "{who} {kind} {now}");
        let sql = format!("SELECT stays FROM change WHERE kind = '{kind}' AND was IS NOT NULL");
        let kept: bool = db.query_row(&sql, [], |r| r.get(0)).unwrap();
        assert_eq!(kept, stays, "{who} {kind} {now}");
    }
}

#[test]
fn the_history_answers_what_was_said_and_seen() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = fresh(dir.path());
    let words = |text: &str, at| Words {
        at,
        who: "user".into(),
        session: None,
        whose: Whose::Owner,
        kind: "task".into(),
        key: "t1@1".into(),
        part: "note".into(),
        text: text.into(),
        heard: true,
        outside: None,
    };
    let saved = store.save(&cause(), |t| {
        t.event("worker", "t1@1", &json!({"model": "m1"}))?;
        t.event("worker", "t1@1", &json!({"model": "m2"}))?;
        t.words(words("one", 5))
    });
    saved.unwrap();
    let models = [json!({"model": "m1"}), json!({"model": "m2"})];
    assert_eq!(store.steps("worker", "t1@1"), Ok(models.to_vec()));
    assert_eq!(store.steps("worker", "t2@1"), Ok(vec![]));
    for (text, at, want) in [("one", 5, true), ("one", 6, false), ("one more", 5, false)] {
        assert_eq!(store.has_words(&words(text, at)), Ok(want), "{text} {at}");
    }
}
