//! What the window sends for one card: what it saw of it, and where the card goes.
use super::*;

const CHANGED: &str = "Somebody changed this card. Look again.";

#[test]
fn road_round8_stage_undo_checks_the_stage_before_removing_or_renaming_it() {
    let (tmp, place) = plan();
    let run = |words: &[&str]| run(tmp.path(), &place, words);
    let added = run(&["stage", "add", "Next"]).unwrap();
    let rev = added["stages"][2]["rev"].as_str().unwrap();
    let named = run(&["stage", "rename", "Next", "Soon"]).unwrap();
    let named_rev = named["stages"][2]["rev"].as_str().unwrap();
    run(&["--expect", named_rev, "stage", "rename", "Soon", "Next"]).unwrap();
    let undo = ["--expect", rev, "stage", "delete", "Next"];
    run(&["move", "ia", "Next", "--end"]).unwrap();
    assert!(run(&undo).is_err());
    assert_eq!(ids(&run(&["show"]).unwrap(), 2), ["ia"]);
    run(&["move", "ia", "Harvest", "--end"]).unwrap();
    assert_eq!(run(&undo).unwrap()["stages"].as_array().unwrap().len(), 2);
}

/// Harvest holds a, b and c; Market holds d. All are ideas of the user, but the Lead placed b.
fn plan() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let place = tmp.path().join("p");
    fs::create_dir(&place).unwrap();
    let path = file(tmp.path(), &place);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let idea = |id: &str, by: &str| json!({"id": id, "title": id, "by": by});
    let road = json!({"v": 1, "stages": [
        {"name": "Harvest", "cards": [idea("ia", "user"), idea("ib", "lead"), idea("ic", "user")]},
        {"name": "Market", "cards": [idea("id", "user")]},
    ]});
    fs::write(&path, road.to_string()).unwrap();
    (tmp, place)
}

fn ids(view: &Value, stage: usize) -> Vec<&str> {
    let cards = view["stages"][stage]["cards"].as_array().unwrap();
    cards
        .iter()
        .map(|c| c["card"]["id"].as_str().unwrap())
        .collect()
}

fn row<'a>(view: &'a Value, id: &str) -> &'a Value {
    let stages = view["stages"].as_array().unwrap();
    let mut rows = stages.iter().flat_map(|s| s["cards"].as_array().unwrap());
    rows.find(|c| c["card"]["id"] == id).unwrap()
}

fn rev(view: &Value, id: &str) -> String {
    row(view, id)["rev"]
        .as_str()
        .expect("a card says its revision")
        .into()
}

#[test]
fn road_place_refuses_a_card_that_changed_since_the_window_saw_it() {
    let (tmp, place) = plan();
    let run = |words: &[&str]| run(tmp.path(), &place, words);
    let seen = run(&["show"]).unwrap();
    let (a, b) = (rev(&seen, "ia"), rev(&seen, "ib"));
    assert_ne!(a, b);
    run(&["move", "ia", "Market", "--end"]).unwrap();
    let refused = |words: &[&str]| assert_eq!(run(words).unwrap_err(), CHANGED, "{words:?}");
    refused(&["--expect", &a, "defer", "ia", "Rain"]);
    refused(&["--expect", &a, "place", "ia", r#"{"stage":"Harvest"}"#]);
    refused(&["--expect", &a, "unlink", "t9@1"]); // a card that is gone changed too
    refused(&["--expect", &b, "defer", "ib", "Rain"]); // the card before it went away
    // The card before c is the same one: c is as it was seen.
    let c = rev(&seen, "ic");
    let after = run(&["--expect", &c, "defer", "ic", "Rain"]).unwrap();
    assert_eq!(row(&after, "ic")["card"]["not_now"], "Rain");
    refused(&["--expect", &c, "resume", "ic"]);
    assert_eq!(run(&["show", "ic"]).unwrap()["rev"], rev(&after, "ic"));
    run(&["--expect", &rev(&after, "ic"), "resume", "ic"]).unwrap();
    // Without the option the command line works as before.
    run(&["defer", "ia", "Rain"]).unwrap();
    assert!(run(&["--expect", &b]).is_err());
}

#[test]
fn road_place_undo_leaves_the_order_of_another_window() {
    let (tmp, place) = plan();
    let run = |words: &[&str]| run(tmp.path(), &place, words);
    let last = r#"{"stage":"Harvest"}"#;
    let moved = run(&["place", "ib", last]).unwrap();
    assert_eq!(ids(&moved, 0), ["ia", "ic", "ib"]);
    run(&["move", "ib", "Harvest", "--before", "ia"]).unwrap(); // the other window
    let back = r#"{"stage":"Harvest","before":["ic"],"former":{"by":"lead"}}"#;
    let seen = rev(&moved, "ib");
    let undo = run(&["--expect", &seen, "place", "ib", back]);
    assert_eq!(undo.unwrap_err(), CHANGED);
    assert_eq!(ids(&run(&["show"]).unwrap(), 0), ["ib", "ia", "ic"]);
}

#[test]
fn road_place_undo_brings_back_the_whole_former_entry() {
    let (tmp, place) = plan();
    let run = |words: &[&str]| run(tmp.path(), &place, words);
    let seen = run(&["show"]).unwrap();
    let to = |v: Value| v.to_string();
    let market = to(json!({"stage": "Market", "before": ["id"]}));
    let moved = run(&["--expect", &rev(&seen, "ib"), "place", "ib", &market]).unwrap();
    assert_eq!(ids(&moved, 1), ["ib", "id"]);
    assert_eq!(row(&moved, "ib")["card"]["by"], "user");
    let back = to(json!({"stage": "Harvest", "before": ["ic"], "former": {"by": "lead"}}));
    let undone = run(&["--expect", &rev(&moved, "ib"), "place", "ib", &back]).unwrap();
    assert_eq!(undone["stages"], seen["stages"]); // also who placed it, so the Lead can move it again
    // The reason of "Not now" comes back with a former entry, and stays with a plain move.
    let held = run(&["defer", "ia", "Rain"]).unwrap();
    let there = run(&["place", "ia", &market]).unwrap();
    assert_eq!(row(&there, "ia")["card"]["not_now"], "Rain");
    let up = run(&["resume", "ia"]).unwrap();
    let former = to(
        json!({"stage": "Harvest", "before": ["ib", "ic"], "former": {"by": "user", "not_now": "Rain"}}),
    );
    let again = run(&["--expect", &rev(&up, "ia"), "place", "ia", &former]).unwrap();
    assert_eq!(again["stages"], held["stages"]);
}

#[test]
fn road_place_goes_to_the_nearest_place_when_a_neighbour_is_gone() {
    let (tmp, place) = plan();
    let run = |words: &[&str]| run(tmp.path(), &place, words);
    let back = r#"{"stage":"Harvest","before":["ib","ic"],"former":{"by":"user"}}"#;
    run(&["move", "ia", "Market", "--end"]).unwrap();
    run(&["move", "ib", "Market", "--end"]).unwrap();
    assert_eq!(ids(&run(&["place", "ia", back]).unwrap(), 0), ["ia", "ic"]);
    run(&["move", "ia", "Market", "--end"]).unwrap();
    run(&["idea", "delete", "ic"]).unwrap();
    assert_eq!(ids(&run(&["place", "ia", back]).unwrap(), 0), ["ia"]);
    for bad in [
        r#"{"stage":"Gone"}"#,
        r#"{"before":[]}"#,
        "[]",
        r#"{"stage":"Market","by":"x"}"#,
    ] {
        assert!(run(&["place", "ia", bad]).is_err(), "{bad}");
    }
    assert!(run(&["place", "nobody", back]).is_err());
}
