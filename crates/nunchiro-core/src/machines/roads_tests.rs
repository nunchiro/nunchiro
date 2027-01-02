use super::roads::{Own, Road, Roads, merge, own, touch};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

fn plan(title: &str) -> Value {
    json!({"v":1,"stages":[
        {"name":"One","goal":"SECRET goal","cards":[
            {"id":"i1","title":title,"by":"SECRET user","not_now":"SECRET reason","note":"SECRET note","needs":["t1@10"]},
            {"id":"t1@10","title":"Build"}]},
        {"name":"Someday","kind":"later","cards":[]}]})
}

#[test]
fn own_stages_cross_without_private_words_and_are_read_again_only_after_a_change_or_a_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, place) = (tmp.path(), "/SECRET/shop");
    let key = crate::team::face::sha256_hex(place.as_bytes());
    let file = home.join("roads").join(format!("{key}.json"));
    std::fs::create_dir(home.join("roads")).unwrap();
    let put = |text: &str| std::fs::write(&file, text).unwrap();
    let store = Mutex::new(Own::default());
    let ask = || {
        own(
            &store,
            home,
            BTreeSet::from([place.to_string(), "/other".into()]),
        )
    };
    let road = || match ask() {
        Roads::Present { mut projects } => projects.remove(&key),
        other => panic!("{other:?}"),
    };
    let title = || match road() {
        Some(Road::Stages { stages }) => stages[0].cards[0].title.clone(),
        other => format!("{other:?}"),
    };

    put(&plan("Plan").to_string());
    let sent = json!(ask());
    let words = sent.to_string();
    for private in ["SECRET", "i1", "t1@10"] {
        assert!(!words.contains(private), "{private}: {words}");
    }
    let stages = &sent["projects"][&key]["stages"];
    assert_eq!(stages[1]["kind"], "later");
    let (idea, task) = (&stages[0]["cards"][0], &stages[0]["cards"][1]);
    assert_eq!(
        (&idea["state"], &idea["not_now"]),
        (&json!("idea"), &json!(true))
    );
    assert_eq!(
        idea["edges"][task["id"].as_str().unwrap()],
        json!({"needs":true})
    );

    // No change was told, so the file is not read.
    put(&plan("Plan 2").to_string());
    assert_eq!(title(), "Plan");
    touch();
    assert_eq!(title(), "Plan 2");

    // A damaged file is a failed read, it stays where it is for the owner's own read, and it is tried again.
    put("{");
    touch();
    assert_eq!(road(), Some(Road::Failed));
    assert!(file.exists());
    put(&plan("Plan 3").to_string());
    assert_eq!(title(), "Plan 3");

    // Without the archive, the state of its closed task is not known.
    let archive = home.join("task-archive.jsonl");
    std::fs::create_dir(&archive).unwrap();
    touch();
    assert_eq!(road(), Some(Road::Failed));
    std::fs::remove_dir(&archive).unwrap();
    assert_eq!(title(), "Plan 3");

    std::fs::remove_dir_all(home.join("roads")).unwrap();
    touch();
    assert_eq!(road(), None);
}

#[test]
fn stages_of_a_former_mac_behind_the_same_alias_are_dropped() {
    let road = Road::Stages { stages: vec![] };
    let projects = BTreeMap::from([("a".to_string(), road)]);
    let held = merge(None, "first", Some(Roads::Present { projects }));
    let kept = merge(held.as_ref(), "first", None).unwrap();
    assert_eq!(kept.projects.len(), 1);
    assert!(merge(held.as_ref(), "second", None).is_none());
    let other = merge(held.as_ref(), "second", Some(Roads::Failed)).unwrap();
    assert!(other.projects.is_empty());
}
