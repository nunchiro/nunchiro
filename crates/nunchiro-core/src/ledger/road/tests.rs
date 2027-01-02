use super::*;
use serde_json::{Value, json};
use std::fs;

mod lead;
mod place;
mod road_results;

fn run(home: &Path, place: &Path, words: &[&str]) -> Result<Value, String> {
    Ok(operate(home, place, place, words)?.show())
}

fn sample() -> Value {
    json!({"v":1,"future":true,"stages":[
        {"name":"One","goal":"Keep it","kind":"safety","color":2,"cards":[
            {"id":"i1","title":"Plan","by":"user","not_now":"Next month","note":"Tag\nWords",
             "needs":["t1@10"],"future":{"a":1}},
            {"id":"t1@10","title":"Build"}
        ]},
        {"name":"Someday","kind":"later","cards":[]}
    ]})
}

fn parse(v: &Value) -> Result<Road, String> {
    decode(v.to_string().as_bytes())
}

#[test]
fn road_store_bounds_and_invariants() {
    let good = sample();
    parse(&good).unwrap();
    for (pointer, bad) in [
        ("/v", json!(2)),
        ("/stages/1/name", json!("One")),
        ("/stages/0/name", json!(" ")),
        ("/stages/0/name", json!("x".repeat(65))),
        ("/stages/0/goal", json!("x".repeat(201))),
        ("/stages/0/kind", json!("later")),
        ("/stages/1/kind", json!("safety")),
        ("/stages/0/kind", json!("now")),
        ("/stages/0/cards/0/title", json!("x".repeat(201))),
        ("/stages/0/cards/0/by", json!("x".repeat(129))),
        ("/stages/0/cards/0/not_now", json!("")),
        ("/stages/0/cards/0/not_now", json!("x".repeat(401))),
        ("/stages/0/cards/0/note", json!("a\nb\nc")),
        ("/stages/0/cards/0/note", json!("글".repeat(201))),
        ("/stages/0/cards/0/needs", json!(["i1"])),
        ("/stages/0/cards/0/needs", json!(["i2"])),
        ("/stages/0/cards/0/needs", json!(["t1@10", "t1@10"])),
        ("/stages/0/cards/1/id", json!("t1")),
    ] {
        let mut v = good.clone();
        *v.pointer_mut(pointer).unwrap() = bad;
        assert!(parse(&v).is_err(), "{pointer}: {v}");
    }
    let mut v = good.clone();
    v["stages"][0]["cards"][1]["needs"] = json!(["i1"]);
    assert!(parse(&v).is_err());
    let mut v = good.clone();
    v["stages"][0]["cards"][1]["note"] = json!("not an idea");
    assert!(parse(&v).is_err());

    let mut v = good;
    v["stages"][0]["cards"][0]["note"] = json!("글".repeat(200));
    parse(&v).unwrap();
    v["stages"].as_array_mut().unwrap().reverse();
    assert!(parse(&v).is_err());
}

#[test]
fn road_store_previous_never_replaces_active() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let path = file(tmp.path(), Path::new("/p"));
    let previous = path.with_extension("previous.json");
    let mut r = parse(&sample()).unwrap();
    save(&path, None, &r).unwrap();
    let first = fs::read(&path).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read(&previous).unwrap(), first);
    r.stages[0].name = "New".into();
    save(&path, Some(&first), &r).unwrap();
    assert_eq!(fs::read(&previous).unwrap(), first);
    let mut want = sample();
    want["stages"][0]["name"] = json!("New");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        want
    );
    assert!(save(&path, Some(&first), &r).is_err());
    fs::remove_file(&path).unwrap();
    assert!(load(&path).unwrap_err().contains("recovery"));
    assert!(save(&path, None, &r).is_err());
    assert!(!path.exists());
    assert_eq!(fs::read(&previous).unwrap(), first);
}

#[test]
fn road_store_refuses_bad_files() {
    let tmp = tempfile::tempdir().unwrap();
    let path = file(tmp.path(), Path::new("/p"));
    fs::create_dir(path.parent().unwrap()).unwrap();
    for bytes in [
        b"{".to_vec(),
        br#"{"v":2,"stages":[]}"#.to_vec(),
        vec![b' '; 1_048_577],
    ] {
        fs::write(&path, &bytes).unwrap();
        assert!(load(&path).is_err());
        assert!(save(&path, Some(&bytes), &parse(&sample()).unwrap()).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(tmp.path().join("missing"), &path).unwrap();
    assert!(load(&path).is_err());
}

fn edit(r: &mut Road, words: &[&str]) -> Result<(), String> {
    r.edit(words, &[])?;
    r.validate()
}

#[test]
fn road_stage_renamed_special_and_delete() {
    let mut r = parse(&sample()).unwrap();
    edit(&mut r, &["stage", "rename", "Someday", "Future"]).unwrap();
    edit(&mut r, &["stage", "delete", "One"]).unwrap();
    assert_eq!(r.stages.len(), 1);
    assert_eq!(r.stages[0].name, "Future");
    assert_eq!(r.stages[0].cards[1].id, "t1@10");
    assert!(edit(&mut r, &["stage", "delete", "Future"]).is_err());
    edit(&mut r, &["stage", "add", "Guard", "--kind", "safety"]).unwrap();
    edit(&mut r, &["stage", "goal", "Guard", "Ship"]).unwrap();
    edit(&mut r, &["stage", "add", "Next"]).unwrap();
    edit(&mut r, &["stage", "move", "Next", "--before", "Guard"]).unwrap();
    assert_eq!(r.stages[1].goal.as_deref(), Some("Ship"));
    assert_eq!(r.stages[1].kind.as_deref(), Some("safety"));
    assert!(edit(&mut r, &["stage", "move", "Future", "--before", "Next"]).is_err());
}

#[test]
fn road_stage_free_name_limits_and_stale_anchor() {
    let mut r = parse(&sample()).unwrap();
    edit(&mut r, &["stage", "delete", "Someday"]).unwrap();
    edit(&mut r, &["stage", "add", "Later"]).unwrap();
    assert!(edit(&mut r, &["stage", "move", "One", "--before", "Gone"]).is_err());
    edit(&mut r, &["stage", "delete", "One"]).unwrap();
    assert!(r.stages[0].cards.is_empty());
    assert_eq!(r.stages[1].name, "Later 2");
    for i in 0..18 {
        edit(&mut r, &["stage", "add", &i.to_string()]).unwrap();
    }
    assert!(edit(&mut r, &["stage", "add", "Over"]).is_err());
}

#[test]
fn road_card_placement_and_references() {
    let mut r = parse(&sample()).unwrap();
    edit(&mut r, &["idea", "add", "New"]).unwrap();
    let id = r.stages[1].cards[0].id.clone();
    assert!(r.stages[1].cards[0].by.is_none());
    edit(&mut r, &["move", &id, "One", "--before", "i1"]).unwrap();
    edit(&mut r, &["idea", "edit", &id, "New title"]).unwrap();
    edit(&mut r, &["idea", "note", &id, "Tag\nWords"]).unwrap();
    edit(&mut r, &["defer", &id, "Next week"]).unwrap();
    edit(&mut r, &["resume", &id]).unwrap();
    let c = &r.stages[0].cards[0];
    assert_eq!(c.by.as_deref(), Some("user"));
    assert!(c.not_now.is_none());
    assert_eq!(c.note.as_deref(), Some("Tag\nWords"));
    assert!(edit(&mut r, &["move", &id, "Someday", "--before", "i1"]).is_err());
    assert!(edit(&mut r, &["unlink", "t1"]).is_err());
    edit(&mut r, &["needs", "i1", &id]).unwrap();
    assert!(edit(&mut r, &["idea", "delete", &id]).is_err());
    edit(&mut r, &["needs", "i1", "--none"]).unwrap();
    edit(&mut r, &["idea", "delete", &id]).unwrap();
    edit(&mut r, &["unlink", "t1"]).unwrap();
    assert_eq!(r.cards().count(), 1);
}

#[test]
fn road_card_dated_link_and_combined_cycle() {
    let tmp = tempfile::tempdir().unwrap();
    let l = super::super::Ledger::open(tmp.path());
    let task = |name, at| l.make(tmp.path(), None, name, &[], false, at).unwrap().0;
    let a = task("A", 90);
    let mut b = task("B", 91);
    let mut c = task("C", 92);
    b.after = vec![a.id.clone()];
    c.after = vec![b.id.clone()];
    let tasks = [&a, &b, &c];
    let mut r = parse(&sample()).unwrap();
    r.edit(&["link", "t1", "One"], &tasks).unwrap();
    r.edit(&["link", "t3"], &tasks).unwrap();
    assert_eq!(r.stages[0].cards[2].id, "t1@90");
    assert!(r.edit(&["defer", "t1", "Later"], &tasks).is_err());
    assert!(r.edit(&["needs", "t1@90", "t3"], &tasks).is_err());
    assert_eq!(c.after, vec![b.id.clone()]);
}

#[test]
fn road_card_limits() {
    let mut r = parse(&sample()).unwrap();
    for i in 0..98 {
        edit(&mut r, &["idea", "add", &i.to_string()]).unwrap();
    }
    let ids: Vec<_> = r.cards().skip(2).take(9).map(|c| c.id.clone()).collect();
    let mut args = vec!["needs", "i1"];
    args.extend(ids.iter().map(String::as_str));
    assert!(edit(&mut r, &args).is_err());
    assert!(edit(&mut r, &["idea", "add", "Over"]).is_err());
}

fn tracked(auto: bool) -> (tempfile::TempDir, super::super::Ledger, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let l = super::super::Ledger::open(tmp.path());
    l.make(tmp.path(), None, "Build", &[], auto, 10).unwrap();
    let path = file(tmp.path(), tmp.path());
    let r = parse(&sample()).unwrap();
    save(&path, None, &r).unwrap();
    (tmp, l, path)
}

fn shown(path: &Path) -> Value {
    let home = path.parent().unwrap().parent().unwrap();
    run(home, home, &["show", "t1"]).unwrap()
}
fn outcome(path: &Path) -> (Option<String>, Option<u64>) {
    let row = shown(path);
    (
        row["card"]["end"].as_str().map(str::to_owned),
        row["card"]["ended_at"].as_u64(),
    )
}

#[test]
fn road_end_retry_and_reopen() {
    let (_tmp, l, path) = tracked(false);
    l.change_task_with_wakes("t1", |t, _| {
        t.closed = Some(super::super::Closed {
            how: "done".into(),
            at: 23,
            open_work: true,
        });
        Ok(true)
    })
    .unwrap();
    assert_eq!(outcome(&path), (Some("outstanding".into()), Some(23)));
    l.change_task_with_wakes("t1", |t, _| {
        t.closed.as_mut().unwrap().open_work = false;
        t.updated = 29;
        t.title = "Updated".into();
        Ok(true)
    })
    .unwrap();
    assert_eq!(outcome(&path), (Some("done".into()), Some(23)));
    assert_eq!(shown(&path)["card"]["title"], "Updated");
    l.change_task_with_wakes("t1", |t, _| {
        t.closed = None;
        Ok(true)
    })
    .unwrap();
    assert_eq!(outcome(&path), (None, None));
}

#[test]
fn road_follow_only_new_conflicts_block_edits() {
    let (tmp, l, _) = tracked(false);
    let home = tmp.path();
    let edit = |args: &[&str]| run(home, home, args);
    for id in ["t2", "t3", "t4", "t5"] {
        l.make(home, None, id, &[], false, 11).unwrap();
        edit(&["link", id]).unwrap();
    }
    edit(&["needs", "t2", "t1"]).unwrap();
    edit(&["needs", "t4", "t3"]).unwrap();
    l.set_after("t1", &["t2".into()], "user", 20).unwrap();
    l.set_after("t3", &["t4".into()], "user", 21).unwrap();
    l.set_after("t5", &["t4".into()], "user", 22).unwrap();
    assert!(edit(&["stage", "rename", "One", "First"]).unwrap()["conflict"].is_string());
    edit(&["needs", "t4", "t3", "t1"]).unwrap();
    assert!(edit(&["needs", "t4", "t5"]).is_err());
    assert!(edit(&["needs", "t2", "--none"]).unwrap()["conflict"].is_string());
    assert!(edit(&["needs", "t4", "--none"]).unwrap()["conflict"].is_null());
}

#[test]
fn road_follow_export_names_damaged_plan_and_orphaned_copies() {
    let (tmp, _l, path) = tracked(false);
    let home = tmp.path();
    let other = file(home, &home.join("other"));
    save(&other, None, &parse(&sample()).unwrap()).unwrap();
    fs::write(&path, b"{").unwrap();
    fs::write(path.with_extension("waits.json"), b"{}").unwrap();
    fs::write(other.with_extension("previous.json"), b"{}").unwrap();
    let out = home.join("out.json");
    crate::export::export(home, &out).unwrap();
    let bundle: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    for p in [
        &path,
        &path.with_extension("previous.json"),
        &path.with_extension("waits.json"),
        &other.with_extension("previous.json"),
    ] {
        let rel = p.strip_prefix(home).unwrap().to_str().unwrap();
        assert!(bundle["files"][rel].is_null());
        assert!(
            bundle["left_out"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["path"] == rel)
        );
    }
    let dest = home.join("fresh");
    crate::export::import(&dest, &out).unwrap();
    assert!(load(&file(&dest, &home.join("other"))).unwrap().is_some());
}

#[test]
fn road_end_same_write_trim_without_wait_history() {
    let (_tmp, l, path) = tracked(false);
    l.change(|s| {
        s.tasks[0].closed = Some(super::super::Closed {
            how: "merged".into(),
            at: 44,
            open_work: false,
        });
        s.tasks[0].after = vec!["t2".into()];
        for i in 2..=201 {
            let mut t = s.tasks[0].clone();
            t.id = format!("t{i}");
            t.after.clear();
            s.tasks.push(t);
        }
        s.next = 202;
        Ok(((), true))
    })
    .unwrap();
    assert!(!l.list().unwrap().iter().any(|t| t.id == "t1"));
    assert_eq!(outcome(&path), (Some("merged".into()), Some(44)));
    assert_eq!(shown(&path)["edges"], json!({}));
    assert!(!path.with_extension("waits.json").exists());
}

#[test]
fn road_end_immediate_auto_drop() {
    let (_tmp, l, path) = tracked(true);
    l.close("t1", "dropped", 55).unwrap();
    assert!(l.list().unwrap().is_empty());
    assert_eq!(outcome(&path), (Some("dropped".into()), Some(55)));
}

#[test]
fn road_read_keeps_advice_and_missing_wait_distinct() {
    let (tmp, l, _) = tracked(false);
    l.make(tmp.path(), None, "Second", &[], false, 11).unwrap();
    let show = |args: &[&str]| run(tmp.path(), tmp.path(), args).unwrap();
    show(&["link", "t2", "One"]);
    show(&["needs", "t2", "t1"]);
    l.change(|s| {
        s.tasks[1].after = vec!["t1".into()];
        Ok(((), true))
    })
    .unwrap();
    let view = show(&["show", "t2"]);
    assert_eq!(view["edges"]["t1@10"], json!({"needs":true,"after":true}));
    l.change(|s| {
        s.tasks[0].created = 99;
        Ok(((), true))
    })
    .unwrap();
    let view = show(&["show", "t2"]);
    assert_eq!(view["edges"]["t1@99"]["after"], true);
    assert_eq!(view["edges"]["t1@10"]["needs"], true);
    assert_eq!(view["counts"]["unknown"], 1);
    l.change(|s| {
        s.tasks.remove(0);
        Ok(((), true))
    })
    .unwrap();
    assert_eq!(show(&["show", "t2"])["edges"]["t1"]["missing"], true);
}

#[test]
fn road_read_later_wait_conflict_can_be_cleared() {
    let (tmp, l, _) = tracked(false);
    l.make(tmp.path(), None, "Second", &[], false, 11).unwrap();
    let show = |args: &[&str]| run(tmp.path(), tmp.path(), args).unwrap();
    show(&["link", "t2"]);
    show(&["needs", "t2", "t1"]);
    l.change(|s| {
        s.tasks[0].after = vec!["t2".into()];
        Ok(((), true))
    })
    .unwrap();
    assert!(show(&["show"])["conflict"].is_string());
    assert!(show(&["needs", "t2", "--none"])["conflict"].is_null());
}

#[test]
fn road_locate_copy_retry_conflict_and_rollback() {
    let (tmp, _l, src) = tracked(false);
    let home = tmp.path();
    let new = home.join("other");
    let dst = file(home, &new);
    let begin = || Moving::begin(home, home, &new);
    let bytes = fs::read(&src).unwrap();
    let moving = begin();
    assert_eq!(fs::read(&dst).unwrap(), bytes);
    assert!(src.exists());
    moving.finish(false).unwrap();
    assert!(!dst.exists());
    fs::copy(&src, &dst).unwrap();
    begin().finish(false).unwrap();
    assert!(dst.exists());
    fs::write(&dst, b"another plan").unwrap();
    let mv = begin();
    assert_eq!(fs::read(&dst).unwrap(), bytes);
    mv.finish(false).unwrap();
    assert_eq!(fs::read(&dst).unwrap(), b"another plan");
    assert_eq!(fs::read(&src).unwrap(), bytes);
    begin().finish(true).unwrap();
    assert!(!src.exists());
    assert_eq!(fs::read(&dst).unwrap(), bytes);
    Moving::begin(home, &new, home).finish(true).unwrap();
    fs::remove_file(&src).unwrap();
    begin().finish(true).unwrap();
    assert!(dst.with_extension("previous.json").exists());
    assert_eq!(run(home, &new, &["show"]).unwrap()["counts"]["idea"], 1);
}

#[test]
fn road_locate_close_needs_no_buffer() {
    let (tmp, l, src) = tracked(false);
    let home = tmp.path();
    let new = home.join("next");
    let moving = Moving::begin(home, home, &new);
    l.close("t1", "merged", 24).unwrap();
    assert!(src.exists());
    l.locate(home, &new).unwrap();
    moving.finish(true).unwrap();
    assert_eq!(run(home, &new, &["show", "t1"]).unwrap()["state"], "merged");
}

#[test]
fn road_transfer_export_mask_import_and_validate() {
    let (tmp, _l, path) = tracked(false);
    let tmp2 = tempfile::tempdir().unwrap();
    let dest = tmp2.path().join("fresh");
    let out = tmp2.path().join("out.json");
    let previous = path.with_extension("previous.json");
    let mut v = sample();
    v["stages"][0]["goal"] = json!("password=correct-horse-battery-staple");
    fs::write(&previous, v.to_string()).unwrap();
    let finished = path.with_file_name(format!("finished-{}.json", store::new_id().unwrap()));
    let mut stage = sample();
    stage["stages"].as_array_mut().unwrap().pop();
    fs::write(&finished, stage.to_string()).unwrap();
    crate::export::export(tmp.path(), &out).unwrap();
    let mut envelope: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    let name = format!("roads/{}", path.file_name().unwrap().to_str().unwrap());
    assert!(envelope["files"][&name].is_string());
    assert!(!envelope.to_string().contains("correct-horse"));
    crate::export::import(&dest, &out).unwrap();
    assert!(load(&dest.join(&name)).unwrap().is_some());
    assert!(
        dest.join("roads")
            .join(finished.file_name().unwrap())
            .is_file()
    );

    let mut bad = sample();
    bad["stages"][0]["cards"][0]["id"] = json!("t1@10");
    for (key, value) in [
        ("roads/other.json", sample()),
        ("roads/sub/plan.json", sample()),
        (name.as_str(), json!({"v":9,"stages":[]})),
        (name.as_str(), bad),
    ] {
        let mut copy = envelope.clone();
        copy["files"][key] = json!(value.to_string());
        fs::write(&out, copy.to_string()).unwrap();
        assert!(crate::export::import(&tmp2.path().join("bad"), &out).is_err());
    }
    envelope["files"].as_object_mut().unwrap().remove(&name);
    fs::write(&out, envelope.to_string()).unwrap();
    assert!(crate::export::import(&tmp2.path().join("lost"), &out).is_err());
}

#[test]
fn road_refuses_legacy_writes_but_keeps_verified_receipt_undo() {
    use crate::project_notes as notes;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let place = home.join("project");
    fs::create_dir(&place).unwrap();
    assert!(notes::start(home, &place, "first").unwrap());
    let (before, hash) = notes::apply_roadmap_receipt(home, &place, "1. Old · done").unwrap();
    let path = place.join(".nunchiro/notes/roadmap.md");
    let bytes = fs::read(&path).unwrap();
    run(home, &place, &["stage", "add", "Plan"]).unwrap();
    assert!(notes::set_roadmap(home, &place, "1. Changed").is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let view = notes::view(home, &place).unwrap();
    assert!(view.has_road && view.roadmap.is_empty());
    assert!(
        !notes::paths_line(home, &place, false)
            .unwrap()
            .contains("roadmap.md")
    );
    // An existing 24h roadmap receipt Undo still works after a road is added; new writes stay refused.
    notes::undo_roadmap(home, &place, before.as_deref(), &hash).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        before.as_deref().unwrap()
    );
    assert!(notes::undo_roadmap(home, &place, before.as_deref(), &hash).is_err());
    fs::remove_file(file(home, &place)).unwrap();
    assert!(notes::set_roadmap(home, &place, "1. Changed").is_err());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        before.as_deref().unwrap()
    );
}

#[test]
fn road_legacy_seed_and_opening_undo() {
    use crate::project_notes as notes;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let place = home.join("p");
    fs::create_dir(&place).unwrap();
    notes::start(home, &place, "first").unwrap();
    run(home, &place, &["stage", "add", "Now"]).unwrap();
    notes::undo(home, &place).unwrap();
    assert!(!place.join(".nunchiro/notes/decisions.md").exists());

    // A leftover roadmap.md in a project with a road neither blocks start nor is deleted by opening Undo.
    let next = home.join("q");
    let leftover = next.join(".nunchiro/notes/roadmap.md");
    fs::create_dir_all(leftover.parent().unwrap()).unwrap();
    fs::write(&leftover, "1. Keep me · open\n").unwrap();
    run(home, &next, &["stage", "add", "Later"]).unwrap();
    assert!(notes::will_start(home, &next));
    assert!(notes::start(home, &next, "second").unwrap());
    assert!(next.join(".nunchiro/notes/decisions.md").exists());
    assert_eq!(
        fs::read_to_string(&leftover).unwrap(),
        "1. Keep me · open\n"
    );
    notes::undo(home, &next).unwrap();
    assert!(!next.join(".nunchiro/notes/decisions.md").exists());
    assert_eq!(
        fs::read_to_string(&leftover).unwrap(),
        "1. Keep me · open\n"
    );
}

#[test]
fn road_command_only_user_registered_root_and_worktrees() {
    use crate::api::{Reply, Request};
    use crate::ledger::{dispatch, item_ops_tests::task_req};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let dir = home.join("root");
    fs::create_dir(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    let work = home.join("work");
    fs::create_dir(&work).unwrap();
    let work = work.canonicalize().unwrap();
    let mut tree = crate::tree::Tree::default();
    tree.added.push(root.to_str().unwrap().into());
    tree.save(home).unwrap();
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(home).unwrap());
    let record = json!({"path":work,"project":root,"label":"branch","branch":"b"});
    let write = |rows: Value| {
        fs::write(
            home.join("worktrees.json"),
            json!({"version":1,"worktrees":rows}).to_string(),
        )
        .unwrap()
    };
    write(json!([record]));
    let request = |place: &Path, args: &[&str]| {
        let mut req = task_req("road", None, "", place, None);
        if let Request::Task { accept, .. } = &mut req {
            *accept = args.iter().map(|s| (*s).into()).collect();
        }
        req
    };
    let add = || request(&work, &["stage", "add", "First stage"]);
    let caller = crate::grants::Caller {
        id: "worker".into(),
        project: root.clone(),
    };
    assert!(dispatch(&registry, Some(&caller), add()).is_err());
    assert!(dispatch(&registry, None, request(home, &["show"])).is_err());
    dispatch(&registry, None, add()).unwrap();
    let Reply::Text { text } = dispatch(&registry, None, request(&root, &["show"])).unwrap() else {
        panic!("expected the plan")
    };
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["stages"][0]["name"],
        "First stage"
    );
    assert!(!file(home, &work).exists());
    assert!(crate::project_notes::set_roadmap(home, &work, "1. Old").is_err());
    write(json!([record, record]));
    assert!(dispatch(&registry, None, request(&work, &["show"])).is_err());
}

#[test]
fn road_transfer_history_only_allows_external_endpoints() {
    let mut stage = sample();
    stage["stages"].as_array_mut().unwrap().pop();
    stage["stages"][0]["cards"][0]["needs"] = json!(["t22@42"]);
    let name = format!("roads/finished-{}.json", store::new_id().unwrap());
    assert!(parse(&stage).is_err());
    check_entry(&name, stage.to_string().as_bytes()).unwrap();
    stage["stages"][0]["cards"][0]["needs"] = json!(["t22"]);
    assert!(check_entry(&name, stage.to_string().as_bytes()).is_err());
}

#[test]
fn road_retry_first_save() {
    let tmp = tempfile::tempdir().unwrap();
    let path = file(tmp.path(), tmp.path());
    let road = parse(&sample()).unwrap();
    store::FAIL_WRITE.set(Some(path.clone()));
    assert_eq!(save(&path, None, &road).unwrap_err(), "test write refused");
    assert!(!path.with_extension("previous.json").exists());
    save(&path, None, &road).unwrap();
}

#[test]
fn road_retry_refused_reopen_keeps_both_copies() {
    let (tmp, l, path) = tracked(false);
    l.close("t1", "merged", 24).unwrap();
    let copies = || [&path, &path.with_extension("previous.json")].map(|p| fs::read(p).unwrap());
    let before = copies();
    store::FAIL_WRITE.set(Some(tmp.path().join("ledger.json")));
    let result = l.change_task_with_wakes("t1", |t, _| {
        t.closed = None;
        Ok(true)
    });
    assert_eq!(result.err().as_deref(), Some("test write refused"));
    assert!(l.list().unwrap()[0].closed.is_some());
    assert_eq!(copies(), before);
}

#[test]
fn road_retry_locate_reports_cleanup_failure() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, _l, src) = tracked(false);
    let home = tmp.path();
    let moving = Moving::begin(home, home, &home.join("new"));
    let dir = src.parent().unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    let reply = format!("{:?}", moving.finish(true));
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(reply.contains("moved") && reply.contains("kept"), "{reply}");
    assert!(src.exists());
}

#[test]
fn road_retry_locate_changed_copy_keeps_outcome() {
    let (tmp, l, src) = tracked(false);
    let home = tmp.path();
    let new = home.join("next");
    let dst = file(home, &new);
    let moving = Moving::begin(home, home, &new);
    l.close("t1", "merged", 24).unwrap();
    l.locate(home, &new).unwrap();
    let edited = format!("{} ", sample());
    fs::write(&src, &edited).unwrap();
    let reply = format!("{:?}", moving.finish(true));
    assert_eq!(run(home, &new, &["show", "t1"]).unwrap()["state"], "merged");
    assert!(reply.contains("changed"), "{reply}");
    assert_eq!(fs::read_to_string(&src).unwrap(), edited);
    let warnings = run(home, &new, &["show"]).unwrap();
    let message = warnings["repair_error"].as_str().unwrap();
    assert!(message.contains(src.to_str().unwrap()) && message.contains(dst.to_str().unwrap()));
    Moving::begin(home, home, &new).finish(true).unwrap();
    assert_eq!(fs::read_to_string(dst).unwrap(), edited);
}

#[test]
fn road_retry_export_names_unreadable_folder() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, _l, path) = tracked(false);
    let dir = path.parent().unwrap();
    let out = tmp.path().join("out.json");
    fs::set_permissions(dir, fs::Permissions::from_mode(0o0)).unwrap();
    let result = crate::export::export(tmp.path(), &out);
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    result.unwrap();
    let export: Value = serde_json::from_slice(&fs::read(out).unwrap()).unwrap();
    assert!(
        export["left_out"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["path"] == "roads")
    );
}

#[test]
fn road_retry_export_bounds_masked_words() {
    let (tmp, _l, path) = tracked(false);
    let out = tmp.path().join("out.json");
    let mut v = sample();
    for (field, max) in [("name", 64), ("goal", 200)] {
        v["stages"][0][field] = json!(format!("{} API_KEY=x", "글".repeat(max - 10)));
    }
    parse(&v).unwrap();
    fs::write(&path, v.to_string()).unwrap();
    crate::export::export(tmp.path(), &out).unwrap();
    let dest = tmp.path().join("fresh");
    crate::export::import(&dest, &out).unwrap();
    let (_, r) = load(&file(&dest, tmp.path())).unwrap().unwrap();
    let s = &r.stages[0];
    assert_eq!(s.name.chars().count(), 64);
    assert_eq!(s.goal.as_ref().unwrap().chars().count(), 200);
    assert!(!s.name.contains("API_KEY=x"));
}

#[test]
fn road_cleanup_reports_all_changed_files_and_removes_the_rest() {
    let (tmp, _l, src) = tracked(false);
    let home = tmp.path();
    let active = src.clone();
    let previous = src.with_extension("previous.json");

    let moving = Moving::begin(home, home, &home.join("next"));
    for path in [&active, &previous] {
        fs::write(path, b"changed").unwrap();
    }
    let err = moving.finish(true).unwrap_err();
    for path in [&active, &previous] {
        assert!(err.contains(path.to_str().unwrap()), "{err}");
        assert_eq!(fs::read(path).unwrap(), b"changed");
    }
    assert!(src.exists());
}

#[test]
fn road_cleanup_export_preserves_unmasked_stage_names() {
    let (tmp, _l, path) = tracked(false);
    let mut v = sample();
    v["stages"] = json!([
        {"name":"http://a:b@c","cards":[]},
        {"name":"http://d:e@f","cards":[]},
        {"name":"#1","cards":[]},
        {"name":"[redacted:url]","cards":[]}
    ]);
    fs::write(path, v.to_string()).unwrap();
    let out = tmp.path().join("out.json");
    crate::export::export(tmp.path(), &out).unwrap();
    let dest = tmp.path().join("fresh");
    crate::export::import(&dest, &out).unwrap();
    let (_, r) = load(&file(&dest, tmp.path())).unwrap().unwrap();
    assert_eq!(r.stages[2].name, "#1");
    assert_eq!(r.stages[3].name, "[redacted:url]");
    assert!(r.stages[..2].iter().all(|s| !s.name.contains('@')));
}

#[test]
fn road_idea_add_returns_its_id_and_convert_moves_note_order_and_needs() {
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    let added = run(home, home, &["idea", "add", "Follow-up", "One"]).unwrap();
    let follow_id = added["id"]
        .as_str()
        .expect("idea add returns new id")
        .to_string();
    assert!(idea_key(&follow_id), "{follow_id}");
    assert_eq!(added["stages"][0]["cards"][2]["card"]["id"], follow_id);
    run(home, home, &["needs", &follow_id, "i1"]).unwrap();

    let before = run(home, home, &["show"]).unwrap();
    let rev = before["stages"][0]["cards"][0]["rev"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        run(
            home,
            home,
            &["--expect", "0000000000000000", "idea", "convert", "i1"]
        )
        .is_err()
    );
    assert_eq!(l.list().unwrap().len(), 1);

    let converted = run(home, home, &["--expect", &rev, "idea", "convert", "i1"]).unwrap();
    let key_id = converted["id"].as_str().unwrap().to_string();
    let task_id = converted["task"].as_str().unwrap().to_string();
    assert!(task_key(&key_id), "{key_id}");
    assert_eq!(task_id, "t2");
    assert_eq!(converted["stages"][0]["cards"][0]["card"]["id"], key_id);
    assert_eq!(converted["stages"][0]["cards"][0]["card"]["title"], "Plan");
    assert_eq!(converted["stages"][0]["cards"][0]["card"]["by"], "user");
    assert_eq!(
        converted["stages"][0]["cards"][0]["card"]["not_now"],
        "Next month"
    );
    assert_eq!(
        converted["stages"][0]["cards"][0]["card"]["needs"],
        json!(["t1@10"])
    );
    assert!(converted["stages"][0]["cards"][0]["card"]["note"].is_null());
    assert_eq!(converted["stages"][0]["cards"][0]["state"], "open");
    assert_eq!(
        converted["stages"][0]["cards"][2]["card"]["needs"],
        json!([key_id])
    );

    let detail = run(home, home, &["show", &key_id]).unwrap();
    assert_eq!(detail["detail"]["notes"][0]["text"], "Tag Words");
    let raw = fs::read(&path).unwrap();
    assert!(decode(&raw).is_ok());

    // Second press (with or without old --expect) never creates a second task.
    let again = run(home, home, &["idea", "convert", "i1"]).unwrap();
    assert_eq!(again["id"], key_id);
    assert_eq!(again["task"], task_id);
    let again_rev = run(home, home, &["--expect", &rev, "idea", "convert", "i1"]).unwrap();
    assert_eq!(again_rev["id"], key_id);
    let stale = ["--expect", "0000000000000000", "idea", "convert", "i1"];
    assert_eq!(
        run(home, home, &stale).unwrap_err(),
        "Somebody changed this card. Look again."
    );
    l.close(&task_id, "done", crate::queue::now_ms()).unwrap();
    assert!(run(home, home, &["idea", "convert", "i1"]).is_err());
    assert_eq!(l.list().unwrap().len(), 2);
    assert!(run(home, home, &["idea", "convert", &key_id]).is_err());
}

#[test]
fn road_idea_convert_rolls_back_on_write_failure_and_recovers_after_crash() {
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    store::FAIL_WRITE.set(Some(path.clone()));
    assert!(run(home, home, &["idea", "convert", "i1"]).is_err());
    assert_eq!(l.list().unwrap().len(), 1);
    assert_eq!(
        run(home, home, &["show"]).unwrap()["stages"][0]["cards"][0]["card"]["id"],
        "i1"
    );

    // Simulate a crash after ledger.json wrote the task and before road.json updated.
    let (pre, _) = l
        .hold_locked(|lock| {
            lock.make_from_idea(home, None, "i1", "Plan", Some("Tag\nWords"), None, 20)
        })
        .unwrap();
    assert_eq!(l.list().unwrap().len(), 2);
    let recovered = run(home, home, &["idea", "convert", "i1"]).unwrap();
    assert_eq!(recovered["id"], format!("{}@20", pre.id));
    assert_eq!(recovered["task"], pre.id);
    assert_eq!(l.list().unwrap().len(), 2);
}

#[test]
fn road_idea_convert_rollback_never_reuses_task_number() {
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    store::FAIL_WRITE.set(Some(path.clone()));
    assert!(run(home, home, &["idea", "convert", "i1"]).is_err());
    assert_eq!(l.list().unwrap().len(), 1);
    let (other, _) = l.make(home, None, "Unrelated", &[], false, 20).unwrap();
    assert_eq!(other.id, "t3");
    let converted = run(home, home, &["idea", "convert", "i1"]).unwrap();
    assert_eq!(converted["task"], "t4");
}

#[test]
fn road_idea_convert_never_takes_over_user_request_id_and_keeps_the_known_id_form() {
    let (tmp, l, _) = tracked(false);
    let home = tmp.path();
    let user_req = |rid| {
        l.make_item(
            home,
            None,
            "Ordinary task",
            &[],
            false,
            Some(super::super::NewItem {
                parent: None,
                ref_link: None,
                request_id: Some(rid),
                after: &[],
                orderer: "the user",
                work: Default::default(),
                words: None,
            }),
            20,
        )
        .unwrap()
        .0
    };
    let legacy = user_req("road-idea:i1");
    let spaced = user_req(" road-idea:i1");
    assert_eq!(spaced.id, legacy.id);

    let converted = run(home, home, &["idea", "convert", "i1"]).unwrap();
    assert_ne!(converted["task"], legacy.id);
    let kept = l
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == legacy.id)
        .unwrap();
    assert_eq!(kept.title, "Ordinary task");

    let added = run(home, home, &["idea", "add", "Dated idea", "One"]).unwrap();
    let idea_id = added["id"].as_str().unwrap().to_string();
    // An older core sets the whole plan aside when it finds an id of another form.
    assert!(
        idea_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "{idea_id}"
    );

    let spoof = user_req(&format!("road-idea:{idea_id}"));
    let (crashed, _) = l
        .hold_locked(|lock| lock.make_from_idea(home, None, &idea_id, "Dated idea", None, None, 30))
        .unwrap();
    assert_ne!(crashed.id, spoof.id);
    assert_eq!(
        crashed.request_id.as_deref(),
        Some(format!(" road-idea:{idea_id}").as_str())
    );
    let recovered = run(home, home, &["idea", "convert", &idea_id]).unwrap();
    assert_eq!(recovered["task"], crashed.id);
    let spoof_after = l
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == spoof.id)
        .unwrap();
    assert_eq!(spoof_after.title, "Ordinary task");
}

#[test]
fn road_idea_convert_retry_updates_open_task_ignores_closed_and_blocks_cycle() {
    let (tmp, l, _path) = tracked(false);
    let home = tmp.path();

    // (a) Crash-recovery retry brings current idea title, note, and child parent into the open task.
    let (pre, _) = l
        .hold_locked(|lock| {
            lock.make_from_idea(home, None, "i1", "Stale", Some("Old note"), None, 20)
        })
        .unwrap();
    let (child, _) = l.make(home, None, "Sub", &[], false, 21).unwrap();
    // The ledger succeeded again, but the road still holds the idea.
    l.hold_locked(|lock| {
        lock.make_from_idea(home, None, "i1", "Interim", Some("Interim note"), None, 22)
    })
    .unwrap();
    l.change(|s| {
        s.tasks
            .iter_mut()
            .find(|t| t.id == child.id)
            .unwrap()
            .parent = Some("i1".into());
        Ok(((), true))
    })
    .unwrap();
    run(home, home, &["idea", "edit", "i1", "Updated plan"]).unwrap();
    run(home, home, &["idea", "note", "i1", "Fresh note"]).unwrap();
    let recovered = run(home, home, &["idea", "convert", "i1"]).unwrap();
    assert_eq!(recovered["task"], pre.id);
    let tasks = l.list().unwrap();
    let reused = tasks.iter().find(|t| t.id == pre.id).unwrap();
    assert_eq!(reused.title, "Updated plan");
    assert_eq!(reused.notes.len(), 1);
    assert_eq!(reused.notes[0].text, "Fresh note");
    let child_after = tasks.iter().find(|t| t.id == child.id).unwrap();
    assert_eq!(child_after.parent.as_deref(), Some(pre.id.as_str()));

    // (b) A closed earlier task is not reused; conversion creates a fresh open task.
    let i2 = run(home, home, &["idea", "add", "Second", "One"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (closed_pre, _) = l
        .hold_locked(|lock| lock.make_from_idea(home, None, &i2, "Old", None, None, 30))
        .unwrap();
    l.close(&closed_pre.id, "done", 31).unwrap();
    let fresh = run(home, home, &["idea", "convert", &i2]).unwrap();
    assert_ne!(fresh["task"], closed_pre.id);
    let again = run(home, home, &["idea", "convert", &i2]).unwrap();
    assert_eq!(again["task"], fresh["task"]);

    // (c) Conversion runs the same order check against ledger `after` waits and refuses a cycle.
    let i3 = run(home, home, &["idea", "add", "Cycle idea", "One"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    run(home, home, &["needs", "t1@10", &i3]).unwrap();
    let (pre3, _) = l
        .hold_locked(|lock| lock.make_from_idea(home, None, &i3, "Cycle idea", None, None, 40))
        .unwrap();
    l.set_after(&pre3.id, &["t1".into()], "user", 41).unwrap();
    let err = run(home, home, &["idea", "convert", &i3]).unwrap_err();
    assert!(err.contains("cycle"), "{err}");
    assert!(run(home, home, &["show", &i3]).is_ok());
}

#[test]
fn road_idea_convert_retry_preserves_touched_task_and_ignores_unrelated_conflict() {
    let (tmp, l, _path) = tracked(false);
    let home = tmp.path();

    // (1a) Touched task (title edited + decision note added) keeps its stored words on retry.
    let (pre, _) = l
        .hold_locked(|lock| {
            lock.make_from_idea(home, None, "i1", "Plan", Some("Old note"), None, 20)
        })
        .unwrap();
    l.change_task_with_wakes(&pre.id, |t, _| {
        t.title = "Edited task".into();
        t.updated = 25;
        t.bump_seq();
        t.notes.push(super::super::card::CardText {
            text: "Decision note".into(),
            by: "user".into(),
            name: "user".into(),
            role: "owner".into(),
            at: 25,
            outside: None,
        });
        Ok(true)
    })
    .unwrap();
    run(home, home, &["idea", "edit", "i1", "Stale idea title"]).unwrap();
    run(home, home, &["idea", "note", "i1", "Stale idea note"]).unwrap();
    let recovered = run(home, home, &["idea", "convert", "i1"]).unwrap();
    assert_eq!(recovered["task"], pre.id);
    assert!(run(home, home, &["show", "i1"]).is_err());
    let kept = l
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == pre.id)
        .unwrap();
    assert_eq!(kept.title, "Edited task");
    let texts: Vec<&str> = kept.notes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Old note",
            "Decision note",
            "Stale idea title",
            "Stale idea note"
        ]
    );

    // The longest note of an idea comes over whole, also in letters of three bytes.
    let long = format!("{}{}", "\"".repeat(4), "가".repeat(196));
    let i_long = run(home, home, &["idea", "add", "Long note", "One"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    run(home, home, &["idea", "note", &i_long, &long]).unwrap();
    let made = run(home, home, &["idea", "convert", &i_long]).unwrap();
    let made = l.list().unwrap().into_iter().find(|t| made["task"] == t.id);
    let parts: String = made
        .unwrap()
        .notes
        .iter()
        .map(|n| n.text.as_str())
        .collect();
    assert_eq!(parts, long);

    // (1b) Even a same-millisecond `task note` (seq bumped, updated == created) counts as touched.
    let i_same = run(home, home, &["idea", "add", "Same ms", "One"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (pre_same, _) = l
        .hold_locked(|lock| lock.make_from_idea(home, None, &i_same, "Same ms", None, None, 30))
        .unwrap();
    l.change_task_with_wakes(&pre_same.id, |t, _| {
        t.bump_seq();
        t.notes.push(super::super::card::CardText {
            text: "Same ms note".into(),
            by: "user".into(),
            name: "user".into(),
            role: "owner".into(),
            at: 30,
            outside: None,
        });
        Ok(true)
    })
    .unwrap();
    run(home, home, &["idea", "edit", &i_same, "Different title"]).unwrap();
    run(home, home, &["idea", "note", &i_same, "Different note"]).unwrap();
    let rec_same = run(home, home, &["idea", "convert", &i_same]).unwrap();
    assert_eq!(rec_same["task"], pre_same.id);
    let kept_same = l
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == pre_same.id)
        .unwrap();
    assert_eq!(kept_same.title, "Same ms");
    let same: Vec<&str> = kept_same.notes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(same, ["Same ms note", "Different title", "Different note"]);

    // (4) Pre-existing unrelated conflict (`t1 <-> t2`) does not block converting unrelated idea `i4`.
    let i2 = run(home, home, &["idea", "add", "Second", "One"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let conv2 = run(home, home, &["idea", "convert", &i2]).unwrap();
    let t2_key = conv2["id"].as_str().unwrap().to_string();
    let t2_id = conv2["task"].as_str().unwrap().to_string();
    run(home, home, &["needs", &t2_key, "t1@10"]).unwrap();
    l.set_after("t1", &[t2_id], "user", 50).unwrap();

    let i4 = run(home, home, &["idea", "add", "Unrelated", "One"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let conv4 = run(home, home, &["idea", "convert", &i4]).unwrap();
    assert!(conv4["task"].as_str().is_some());
    assert!(run(home, home, &["show", &i4]).is_err());
}

#[test]
fn road_idea_convert_retry_keeps_repeated_emoji_note_pieces() {
    let (tmp, l, _path) = tracked(false);
    let home = tmp.path();
    let half = "😀".repeat(100);
    let full = "😀".repeat(200);
    let id = run(home, home, &["idea", "add", "Emoji idea", "One"]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    run(home, home, &["idea", "note", &id, &half]).unwrap();

    // Stop after the task is written, before road.json replaces the idea.
    let (pre, _) = l
        .hold_locked(|lock| {
            lock.make_from_idea(home, None, &id, "Emoji idea", Some(&half), None, 20)
        })
        .unwrap();
    l.change_task_with_wakes(&pre.id, |t, _| {
        t.updated = 25;
        t.bump_seq();
        t.notes.push(super::super::card::CardText {
            text: "Decision note".into(),
            by: "user".into(),
            name: "user".into(),
            role: "owner".into(),
            at: 25,
            outside: None,
        });
        Ok(true)
    })
    .unwrap();

    run(home, home, &["idea", "note", &id, &full]).unwrap();
    let recovered = run(home, home, &["idea", "convert", &id]).unwrap();
    assert_eq!(recovered["task"], pre.id);

    let after = l
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == pre.id)
        .unwrap();
    let emoji: Vec<&str> = after
        .notes
        .iter()
        .map(|n| n.text.as_str())
        .filter(|t| *t != "Decision note")
        .collect();
    assert_eq!(emoji, [half.as_str(), half.as_str()]);
    assert_eq!(emoji.concat(), full);

    let again = run(home, home, &["idea", "convert", &id]).unwrap();
    assert_eq!(again["task"], pre.id);
    l.hold_locked(|lock| lock.make_from_idea(home, None, &id, "Emoji idea", Some(&full), None, 30))
        .unwrap();
    let after_again = l
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == pre.id)
        .unwrap();
    let texts: Vec<&str> = after_again.notes.iter().map(|n| n.text.as_str()).collect();
    assert_eq!(texts, [half.as_str(), "Decision note", half.as_str()]);
}

#[test]
fn road_idea_convert_retains_a_space_on_either_side_of_the_split() {
    for prefix in ["😀".repeat(100), "界".repeat(133)] {
        let (tmp, ledger, _) = tracked(false);
        let home = tmp.path();
        let text = format!("{prefix} again");
        run(home, home, &["idea", "note", "i1", &text]).unwrap();
        let task = run(home, home, &["idea", "convert", "i1"]).unwrap();
        let tasks = ledger.list().unwrap();
        let saved = tasks.iter().find(|t| t.id == task["task"]).unwrap();
        let joined: String = saved.notes.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(joined, text);
    }
}

#[test]
fn road_idea_convert_refuses_a_retry_that_would_overfill_the_task() {
    let (tmp, ledger, _) = tracked(false);
    let home = tmp.path();
    let (task, _) = ledger
        .hold_locked(|lock| lock.make_from_idea(home, None, "i1", "Plan", None, None, 20))
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.bump_seq();
            for i in 1..=9 {
                t.notes.push(super::super::card::CardText {
                    text: format!("Decision {i}"),
                    by: "user".into(),
                    name: "user".into(),
                    role: "owner".into(),
                    at: 25,
                    outside: None,
                });
            }
            Ok(true)
        })
        .unwrap();
    let text = "😀".repeat(200);
    run(home, home, &["idea", "note", "i1", &text]).unwrap();
    let err = run(home, home, &["idea", "convert", "i1"]).unwrap_err();
    assert!(err.contains("notes"), "{err}");
    let saved = run(home, home, &["show"]).unwrap();
    assert_eq!(saved["stages"][0]["cards"][0]["card"]["note"], text);
    let tasks = ledger.list().unwrap();
    assert_eq!(
        tasks.iter().find(|t| t.id == task.id).unwrap().notes.len(),
        9
    );
}

#[test]
fn road_retires_old_roadmap_reads_writes_and_keeps_roadless_unchanged() {
    use crate::project_notes as notes;
    use std::time::{Duration, SystemTime};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();

    // Project without a road: everything works as before and `has_road` is omitted on wire.
    let plain = home.join("plain");
    fs::create_dir(&plain).unwrap();
    assert!(!has_road(home, &plain).unwrap());
    assert!(notes::start(home, &plain, "plain").unwrap());
    notes::set_roadmap(home, &plain, "1. Ship · open").unwrap();
    let pv = notes::view(home, &plain).unwrap();
    assert!(!pv.has_road);
    assert_eq!(pv.roadmap.len(), 1);
    assert_eq!(pv.roadmap[0].title, "Ship");
    assert!(serde_json::to_value(&pv).unwrap().get("has_road").is_none());
    assert!(
        notes::paths_line(home, &plain, false)
            .unwrap()
            .contains("roadmap.md")
    );

    // Project with a road: view ignores roadmap.md mtime and content; has_road is true.
    let with = home.join("with-road");
    fs::create_dir(&with).unwrap();
    assert!(notes::start(home, &with, "before-road").unwrap());
    notes::set_roadmap(home, &with, "1. Old · open").unwrap();
    run(home, &with, &["stage", "add", "Stage 1"]).unwrap();
    assert!(has_road(home, &with).unwrap());
    let before_updated = notes::view(home, &with).unwrap().updated;
    let rm = with.join(".nunchiro/notes/roadmap.md");
    fs::OpenOptions::new()
        .write(true)
        .open(&rm)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(3600))
        .unwrap();
    let wv = notes::view(home, &with).unwrap();
    assert!(wv.has_road && wv.roadmap.is_empty());
    assert_eq!(wv.updated, before_updated);
    assert_eq!(serde_json::to_value(&wv).unwrap()["has_road"], json!(true));

    // Unreadable/symlinked road file counts as having a road for reads and refuses writes.
    let broken = home.join("broken-road");
    fs::create_dir(&broken).unwrap();
    assert!(notes::start(home, &broken, "broken").unwrap());
    notes::set_roadmap(home, &broken, "1. Legacy · open").unwrap();
    let bad_road = file(home, &broken);
    std::os::unix::fs::symlink(home.join("missing-target"), &bad_road).unwrap();
    assert!(has_road(home, &broken).is_err());
    assert!(notes::set_roadmap(home, &broken, "1. Blocked").is_err());
    let bv = notes::view(home, &broken).unwrap();
    assert!(bv.has_road && bv.roadmap.is_empty());
    assert!(
        !notes::paths_line(home, &broken, false)
            .unwrap()
            .contains("roadmap.md")
    );
}

#[test]
fn each_save_and_repair_is_read_again_for_a_linked_mac() {
    use crate::machines::roads::{Own, own};
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    let store = std::sync::Mutex::new(Own::default());
    let words = || {
        let roads = own(
            &store,
            home,
            Some(BTreeSet::from([home.to_str().unwrap().into()])),
        );
        json!(roads).to_string()
    };
    let first = words();
    assert!(first.contains(r#""state":"open""#), "{first}");
    // A save of the ledger that tells no reader, as a move of a manual card does.
    l.change(|s| {
        s.tasks[0].title = "Renamed".into();
        Ok(((), true))
    })
    .unwrap();
    assert!(words().contains("Renamed"));
    // A save can report an error after it replaced the file.
    let ledger = home.join("ledger.json");
    let text = fs::read_to_string(&ledger).unwrap();
    fs::write(&ledger, text.replace("Renamed", "Replaced")).unwrap();
    store::FAIL_WRITE.set(Some(ledger));
    l.change(|s| {
        s.tasks[0].title = "Refused".into();
        Ok(((), true))
    })
    .unwrap_err();
    assert!(words().contains("Replaced"));
    let (bytes, mut road) = load(&path).unwrap().unwrap();
    road.stages[0].name = "Later name".into();
    save(&path, Some(&bytes), &road).unwrap();
    assert!(words().contains("Later name"));
    fs::remove_file(&path).unwrap();
    run(home, home, &["show"]).unwrap();
    assert!(!words().contains("Later name"));
}
