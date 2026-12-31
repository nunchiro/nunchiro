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

fn undo_rev(view: &Value, id: &str, to: &str) -> String {
    let stages = view["stages"].as_array().unwrap();
    let from = stages
        .iter()
        .find(|s| {
            s["cards"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["card"]["id"] == id)
        })
        .unwrap();
    let r = rev(view, id);
    if from["name"] == to {
        return r;
    }
    let dest = stages.iter().find(|s| s["name"] == to).unwrap();
    format!("{r}:{}", dest["order_rev"].as_str().unwrap())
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
    refused(&["--expect", &rev(&seen, "ic"), "defer", "ic", "Rain"]); // stage order changed
    let fresh = run(&["show"]).unwrap();
    let c = rev(&fresh, "ic");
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
    let undone = run(&[
        "--expect",
        &undo_rev(&moved, "ib", "Harvest"),
        "place",
        "ib",
        &back,
    ])
    .unwrap();
    assert_eq!(undone["stages"], seen["stages"]); // also who placed it, so the Lead can move it again
    // The reason of "Not now" comes back with a former entry, and stays with a plain move.
    let held = run(&["defer", "ia", "Rain"]).unwrap();
    let there = run(&["place", "ia", &market]).unwrap();
    assert_eq!(row(&there, "ia")["card"]["not_now"], "Rain");
    let up = run(&["resume", "ia"]).unwrap();
    let former = to(
        json!({"stage": "Harvest", "before": ["ib", "ic"], "former": {"by": "user", "not_now": "Rain"}}),
    );
    let again = run(&[
        "--expect",
        &undo_rev(&up, "ia", "Harvest"),
        "place",
        "ia",
        &former,
    ])
    .unwrap();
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

#[test]
fn road_place_undo_preserves_present_order_and_uses_nearest_earlier_neighbour() {
    let (tmp, place) = plan();
    let run = |words: &[&str]| super::run(tmp.path(), &place, words);
    let to = |v: Value| v.to_string();

    // (1) Defer A in [ia, ib, ic], other window moves ic before ib -> Undo with --expect refuses; without --expect preserves [ia, ic, ib].
    let deferred = run(&["defer", "ia", "Later"]).unwrap();
    run(&["move", "ic", "Harvest", "--before", "ib"]).unwrap();
    let back = to(json!({"stage": "Harvest", "before": ["ib", "ic"], "former": {"by": "user"}}));
    assert_eq!(
        run(&["--expect", &rev(&deferred, "ia"), "place", "ia", &back]).unwrap_err(),
        CHANGED
    );
    assert_eq!(
        ids(&run(&["place", "ia", &back]).unwrap(), 0),
        ["ia", "ic", "ib"]
    );

    // (2) Old neighbours crossed (later id jumped before earlier ia): goes behind nearest earlier neighbour ia.
    let (tmp, place) = plan();
    let run = |words: &[&str]| super::run(tmp.path(), &place, words);
    run(&["move", "id", "Harvest", "--end"]).unwrap(); // [ia, ib, ic, id]
    run(&["move", "ib", "Market", "--end"]).unwrap();
    run(&["move", "id", "Harvest", "--before", "ia"]).unwrap(); // [id, ia, ic]
    let back = to(json!({
        "stage": "Harvest", "after": ["ia"], "before": ["ic", "id"], "former": {"by": "lead"}
    }));
    assert_eq!(
        ids(&run(&["place", "ib", &back]).unwrap(), 0),
        ["id", "ia", "ib", "ic"]
    );

    // (3) Nearest earlier neighbour ib moved past later id -> goes behind ib without reordering [ia, id, ib].
    let (tmp, place) = plan();
    let run = |words: &[&str]| super::run(tmp.path(), &place, words);
    run(&["move", "id", "Harvest", "--end"]).unwrap(); // [ia, ib, ic, id]
    run(&["move", "ic", "Market", "--end"]).unwrap();
    run(&["move", "ib", "Harvest", "--end"]).unwrap(); // [ia, id, ib]
    let back = to(json!({
        "stage": "Harvest", "after": ["ib", "ia"], "before": ["id"], "former": {"by": "user"}
    }));
    assert_eq!(
        ids(&run(&["place", "ic", &back]).unwrap(), 0),
        ["ia", "id", "ib", "ic"]
    );

    // (4) Nearest earlier neighbour ib deleted and id moved before ia -> falls back behind ia.
    let (tmp, place) = plan();
    let run = |words: &[&str]| super::run(tmp.path(), &place, words);
    run(&["move", "id", "Harvest", "--end"]).unwrap();
    run(&["move", "ic", "Market", "--end"]).unwrap();
    run(&["idea", "delete", "ib"]).unwrap();
    run(&["move", "id", "Harvest", "--before", "ia"]).unwrap(); // [id, ia]
    assert_eq!(
        ids(&run(&["place", "ic", &back]).unwrap(), 0),
        ["id", "ia", "ic"]
    );

    // (5) Two earlier neighbours swapped without crossing later id -> stays after both and before id.
    let (tmp, place) = plan();
    let run = |words: &[&str]| super::run(tmp.path(), &place, words);
    run(&["move", "id", "Harvest", "--end"]).unwrap();
    run(&["move", "ic", "Market", "--end"]).unwrap();
    run(&["move", "ib", "Harvest", "--before", "ia"]).unwrap(); // [ib, ia, id]
    assert_eq!(
        ids(&run(&["place", "ic", &back]).unwrap(), 0),
        ["ib", "ia", "ic", "id"]
    );

    // (6) The first card goes first again, before a card that came from another stage meanwhile.
    let (tmp, place) = plan();
    let run = |words: &[&str]| super::run(tmp.path(), &place, words);
    run(&["defer", "ia", "Later"]).unwrap();
    run(&["move", "id", "Harvest", "--before", "ib"]).unwrap(); // [ia, id, ib, ic]
    let back = to(json!({
        "stage": "Harvest", "after": [], "before": ["ib", "ic"], "former": {"by": "user"}
    }));
    assert_eq!(
        ids(&run(&["place", "ia", &back]).unwrap(), 0),
        ["ia", "id", "ib", "ic"]
    );
}

#[test]
fn road_place_undo_refuses_other_moves_or_defers_in_either_stage_and_works_after_import() {
    let (tmp, place) = plan();
    let call = |home: &Path, words: &[&str]| super::run(home, &place, words);
    let to = |v: Value| v.to_string();
    call(tmp.path(), &["move", "id", "Harvest", "--end"]).unwrap(); // [ia, ib, ic, id]
    call(tmp.path(), &["idea", "add", "E", "Market"]).unwrap();

    // [A,B,C,D] -> defer C -> other window moves A before D -> Undo refuses and writes nothing.
    let deferred = call(tmp.path(), &["defer", "ic", "Later"]).unwrap();
    call(tmp.path(), &["move", "ia", "Harvest", "--before", "id"]).unwrap();
    let back_c = to(
        json!({"stage": "Harvest", "after": ["ib", "ia"], "before": ["id"], "former": {"by": "user"}}),
    );
    assert_eq!(
        call(
            tmp.path(),
            &["--expect", &rev(&deferred, "ic"), "place", "ic", &back_c]
        )
        .unwrap_err(),
        CHANGED
    );
    let after = call(tmp.path(), &["show"]).unwrap();
    assert_eq!(ids(&after, 0), ["ib", "ic", "ia", "id"]);
    assert_eq!(row(&after, "ic")["card"]["not_now"], "Later");

    // Cross-stage move: change in destination stage (order or Not now) or older single-stage rev refuses Undo.
    let moved = call(
        tmp.path(),
        &["place", "ib", r#"{"stage":"Market","before":[]}"#],
    )
    .unwrap();
    let back_b = to(
        json!({"stage": "Harvest", "after": [], "before": ["ic", "ia", "id"], "former": {"by": "lead"}}),
    );
    assert_eq!(
        call(
            tmp.path(),
            &["--expect", &rev(&moved, "ib"), "place", "ib", &back_b]
        )
        .unwrap_err(),
        CHANGED
    );
    let u = undo_rev(&moved, "ib", "Harvest");
    call(tmp.path(), &["defer", "ia", "Rain"]).unwrap();
    assert_eq!(
        call(tmp.path(), &["--expect", &u, "place", "ib", &back_b]).unwrap_err(),
        CHANGED
    );
    assert_eq!(
        ids(&call(tmp.path(), &["show"]).unwrap(), 1).last(),
        Some(&"ib")
    );

    // Export + import: Undo directly after own change works on an imported plan.
    let bundle = tmp.path().join("export.json");
    let imported = tmp.path().join("imported");
    crate::export::export(tmp.path(), &bundle).unwrap();
    crate::export::import(&imported, &bundle).unwrap();
    let m2 = call(
        &imported,
        &["place", "id", r#"{"stage":"Market","before":[]}"#],
    )
    .unwrap();
    let back_d = to(
        json!({"stage": "Harvest", "after": ["ia", "ic"], "before": [], "former": {"by": "user"}}),
    );
    let u2 = undo_rev(&m2, "id", "Harvest");
    let restored = call(&imported, &["--expect", &u2, "place", "id", &back_d]).unwrap();
    assert_eq!(ids(&restored, 0), ["ic", "ia", "id"]);
}

#[test]
fn road_place_undo_ignores_other_stages_titles_and_live_task_states() {
    let (tmp, place) = plan();
    let run = |words: &[&str]| super::run(tmp.path(), &place, words);
    let to = |v: Value| v.to_string();
    let ledger = super::super::super::Ledger::open(tmp.path());
    ledger.make(&place, None, "Build", &[], false, 10).unwrap();
    run(&["link", "t1", "Harvest"]).unwrap();
    run(&["stage", "add", "Later"]).unwrap();
    let e = run(&["idea", "add", "E", "Later"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let f = run(&["idea", "add", "F", "Later"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Cross-stage move ib Harvest -> Market; reorder/defer in Later + edit titles + close live task -> Undo still works.
    let moved = run(&["place", "ib", r#"{"stage":"Market","before":[]}"#]).unwrap();
    let u = undo_rev(&moved, "ib", "Harvest");
    run(&["move", &f, "Later", "--before", &e]).unwrap();
    run(&["defer", &e, "Someday"]).unwrap();
    run(&["idea", "edit", "ia", "Renamed A"]).unwrap();
    run(&["idea", "edit", "id", "Renamed D"]).unwrap();
    ledger.close("t1", "done", 20).unwrap();

    let back = to(
        json!({"stage": "Harvest", "after": ["ia"], "before": ["ic", "t1@10"], "former": {"by": "lead"}}),
    );
    let undone = run(&["--expect", &u, "place", "ib", &back]).unwrap();
    assert_eq!(ids(&undone, 0), ["ia", "ib", "ic", "t1@10"]);
}
