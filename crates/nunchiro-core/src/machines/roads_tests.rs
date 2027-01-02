use super::roads::{Old, Own, own, touch};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Mutex};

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
        let places = BTreeSet::from([place.to_string(), "/other".into()]);
        own(&store, home, Some(places))
    };
    let road = |key: &str| ask().projects.remove(key).map(|r| (r.old, r.stages));
    let title = || {
        let (old, stages) = road(&key).unwrap();
        (old, stages[0].cards[0].title.clone())
    };
    let good = |title: &str| (None, title.to_string());
    let failed = |title: &str| (Some(Old::Failed), title.to_string());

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
    assert_eq!(title(), good("Plan"));
    touch();
    assert_eq!(title(), good("Plan 2"));

    // A damaged file keeps the last stages, it stays where it is for the owner's own read, and only it is tried again.
    let other_key = crate::team::face::sha256_hex(b"/other");
    let other = home.join("roads").join(format!("{other_key}.json"));
    let put_other = |text: &str| std::fs::write(&other, plan(text).to_string()).unwrap();
    put_other("Other");
    put("{");
    touch();
    assert_eq!(title(), failed("Plan 2"));
    assert!(file.exists());
    put_other("Other 2");
    put(&plan("Plan 3").to_string());
    assert_eq!(title(), good("Plan 3"));
    assert_eq!(road(&other_key).unwrap().1[0].cards[0].title, "Other");
    // What a repair set aside is no plan.
    std::fs::rename(&other, other.with_extension("json.v1.x.aside")).unwrap();
    touch();
    assert_eq!(road(&other_key), None);

    // A list of projects that is not complete takes no stages away, and the next list is read.
    let part = own(&store, home, None);
    assert_eq!((part.old, part.projects.len()), (Some(Old::Failed), 1));
    assert_eq!((ask().old, title()), (None, good("Plan 3")));

    // Without the archive, the state of its closed task is not known.
    let archive = home.join("task-archive.jsonl");
    std::fs::create_dir(&archive).unwrap();
    touch();
    assert_eq!(title(), failed("Plan 3"));
    std::fs::remove_dir(&archive).unwrap();
    assert_eq!(title(), good("Plan 3"));

    // A damaged line of the archive matters only while a card of this plan is not found.
    let built = r#"{"v":1,"id":"t1","created":10,"title":"Built","closed":null}"#;
    std::fs::write(&archive, "not json\n").unwrap();
    touch();
    assert_eq!(title(), failed("Plan 3"));
    std::fs::write(&archive, format!("not json\n{built}\n")).unwrap();
    let (old, stages) = road(&key).unwrap();
    assert_eq!((old, &*stages[0].cards[1].title), (None, "Built"));
    std::fs::remove_file(&archive).unwrap();

    std::fs::remove_dir_all(home.join("roads")).unwrap();
    touch();
    assert_eq!(road(&key), None);
}
