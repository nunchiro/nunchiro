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
fn road_legacy_approval_receipt_and_undo_are_frozen() {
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
    assert!(notes::undo_roadmap(home, &place, before.as_deref(), &hash).is_err());
    assert!(notes::set_roadmap(home, &place, "1. Changed").is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(notes::view(home, &place).unwrap().roadmap.is_empty());
    assert!(
        !notes::paths_line(home, &place, false)
            .unwrap()
            .contains("roadmap.md")
    );
    fs::remove_file(file(home, &place)).unwrap();
    assert!(notes::set_roadmap(home, &place, "1. Changed").is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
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
    assert!(notes::undo(home, &place).is_err());
    let next = home.join("q");
    fs::create_dir(&next).unwrap();
    run(home, &next, &["stage", "add", "Later"]).unwrap();
    notes::start(home, &next, "second").unwrap();
    assert!(!next.join(".nunchiro/notes/roadmap.md").exists());
    assert!(next.join(".nunchiro/notes/decisions.md").exists());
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
