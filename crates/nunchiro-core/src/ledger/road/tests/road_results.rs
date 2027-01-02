use super::*;
use crate::ledger::Ledger;

fn failed_locate(home: &Path, place: &Path) -> std::path::PathBuf {
    let path = file(home, place);
    let note = home
        .join(path.file_name().unwrap())
        .with_extension("road-locate");
    fs::write(&note, "Project not moved. Copy failed").unwrap();
    note
}

#[test]
fn road_locate_finished_clears_both_failed_moves() {
    let (tmp, _, _) = tracked(false);
    let home = tmp.path();
    let new = home.join("new");
    fs::create_dir(&new).unwrap();
    let old_note = failed_locate(home, home);
    let new_note = failed_locate(home, &new);
    Moving::begin(home, home, &new)
        .ready()
        .unwrap()
        .finish(true)
        .unwrap();
    assert!(!old_note.exists());
    assert!(!new_note.exists());
    assert!(run(home, &new, &["show"]).unwrap()["repair_error"].is_null());
}

#[test]
fn road_locate_warning_ends_only_after_a_successful_save() {
    let (tmp, _, path) = tracked(false);
    let home = tmp.path();
    let note = failed_locate(home, home);
    let other = failed_locate(home, &home.join("other"));
    let edit = ["stage", "add", "After"];
    store::FAIL_WRITE.set(Some(path.clone()));
    assert!(
        run(home, home, &edit)
            .unwrap_err()
            .contains("Project not moved")
    );
    assert!(shown(&path)["repair_error"].is_string());
    assert!(run(home, home, &edit).unwrap()["repair_error"].is_null());
    assert!(!note.exists());
    assert!(other.exists());
    assert!(shown(&path)["repair_error"].is_null());
}

#[test]
fn road_locate_old_warning_needs_a_folder_and_a_clean_read_to_be_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let place = home.join("project");
    let path = file(home, &place);
    save(&path, None, &parse(&sample()).unwrap()).unwrap();
    let note = failed_locate(home, &place);
    fs::File::open(&note)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    let warned = || {
        run(home, &place, &["show"]).unwrap()["repair_error"]
            .as_str()
            .is_some_and(|s| s.contains("Project not moved"))
    };
    assert!(warned());
    fs::create_dir(&place).unwrap();
    assert!(!warned());
    assert!(note.exists());
    fs::write(&path, b"bad").unwrap();
    assert!(warned());
}

#[test]
fn road_round8_locate_refuses_a_collision_and_remembers_why() {
    use crate::sessions::{Sessions, locate};
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let old = home.join("old");
    let next = tempfile::tempdir().unwrap();
    let new = next.path().canonicalize().unwrap();
    let tree = home.join("tree.toml");
    let registered = format!("version = 1\nadded = [\"{}\"]\n", old.display());
    fs::write(&tree, &registered).unwrap();
    let src = file(home, &old);
    let dst = file(home, &new);
    run(home, &old, &["stage", "add", "Mine"]).unwrap();
    run(home, &new, &["stage", "add", "Other"]).unwrap();
    let session = || std::sync::Mutex::new(Sessions::open(home).unwrap());
    let move_to = || locate::serve(&session(), old.to_str().unwrap(), new.to_str().unwrap());
    let dir = src.parent().unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    let result = move_to();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read_to_string(tree).unwrap(), registered);
    GATE.lock().unwrap().remove(&src);
    let view = run(home, &old, &["show"]).unwrap();
    assert_eq!(view["stages"][0]["name"], "Mine");
    assert!(
        view["repair_error"]
            .as_str()
            .unwrap()
            .contains(dst.to_str().unwrap())
    );
    assert_eq!(
        run(home, &new, &["show"]).unwrap()["stages"][0]["name"],
        "Other"
    );
    move_to().unwrap();
    assert_eq!(
        run(home, &new, &["show"]).unwrap()["stages"][0]["name"],
        "Mine"
    );
    assert!(run(home, &old, &["show"]).unwrap()["repair_error"].is_null());
}

#[test]
fn road_round8_parent_is_a_dated_project_task_and_never_a_wait() {
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    l.make(home, None, "Part", &[], false, 11).unwrap();
    l.change_task_with_wakes("t2", |t, _| {
        t.parent = Some("t1".into());
        Ok(true)
    })
    .unwrap();
    let view = run(home, home, &["link", "t2", "One"]).unwrap();
    let part = &view["stages"][0]["cards"][2];
    assert_eq!(part["card"]["parent"], "t1@10");
    assert_eq!(part["edges"], json!({}));
    assert!(!fs::read_to_string(path).unwrap().contains("\"parent\""));
    l.change_task_with_wakes("t1", |t, _| {
        t.place = home.join("other");
        Ok(true)
    })
    .unwrap();
    assert!(run(home, home, &["show", "t2"]).unwrap()["card"]["parent"].is_null());
}

fn evict(l: &Ledger) {
    l.change(|s| {
        for i in 2..=201 {
            let mut t = s.tasks[0].clone();
            t.id = format!("t{i}");
            s.tasks.push(t);
        }
        s.next = 202;
        Ok(((), true))
    })
    .unwrap();
    assert!(!l.list().unwrap().iter().any(|t| t.id == "t1"));
}

fn kept(path: &Path, bytes: &[u8]) -> bool {
    fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .any(|e| {
            e.file_name().to_string_lossy().ends_with(".aside")
                && fs::read(e.path()).is_ok_and(|b| b == bytes)
        })
}

#[test]
fn recheck_survives_eviction_and_damage_without_rotating_placements() {
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    run(home, home, &["stage", "rename", "One", "New"]).unwrap();
    l.change_task_with_wakes("t1", |t, _| {
        t.closed = Some(crate::ledger::Closed {
            how: "done".into(),
            at: 23,
            open_work: true,
        });
        Ok(true)
    })
    .unwrap();
    l.change_task_with_wakes("t1", |t, _| {
        t.closed.as_mut().unwrap().open_work = false;
        Ok(true)
    })
    .unwrap();
    evict(&l);
    fs::write(&path, b"{cut").unwrap();
    let view = run(home, home, &["show", "t1"]).unwrap();
    assert_eq!(view["stage"], "One");
    assert_eq!(view["state"], "done");
    assert_eq!(view["card"]["ended_at"], 23);
    assert!(kept(&path, b"{cut"));
}

#[test]
fn damaged_active_keeps_evicted_card_on_next_edit() {
    let (tmp, l, path) = tracked(false);
    l.close("t1", "merged", 33).unwrap();
    evict(&l);

    fs::write(&path, b"{cut").unwrap();
    run(tmp.path(), tmp.path(), &["stage", "add", "After"]).unwrap();
    assert_eq!(outcome(&path), (Some("merged".into()), Some(33)));
    assert!(!fs::read_to_string(path).unwrap().contains("ended_at"));
}

#[test]
fn two_bad_files_leave_a_visible_empty_plan_until_the_next_edit() {
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    fs::write(&path, b"bad active").unwrap();
    fs::write(path.with_extension("previous.json"), b"bad previous").unwrap();
    l.close("t1", "merged", 33).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"bad active");
    let view = run(home, home, &["show"]).unwrap();
    assert_eq!(view["stages"], json!([]));
    assert!(view["repair_error"].is_string());
    run(home, home, &["stage", "add", "Fresh"]).unwrap();
    assert_eq!(
        run(home, home, &["show"]).unwrap()["stages"][0]["name"],
        "Fresh"
    );
    assert!(kept(&path, b"bad active") && kept(&path, b"bad previous"));
}

#[test]
fn locate_carries_damaged_files_without_the_old_project_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let old = home.join("gone");
    let new = home.join("new");
    fs::create_dir(&new).unwrap();
    let src = file(home, &old);
    let dst = file(home, &new);
    save(&src, None, &parse(&sample()).unwrap()).unwrap();
    let names = ["json", "previous.json"];
    for ext in names {
        fs::write(src.with_extension(ext), ext).unwrap();
    }
    Moving::begin(home, &old, &new).finish(true).unwrap();
    for ext in names {
        assert_eq!(fs::read_to_string(dst.with_extension(ext)).unwrap(), ext);
    }
    assert!(run(home, &new, &["show"]).unwrap()["repair_error"].is_string());
}

#[test]
fn future_version_in_either_file_freezes_the_whole_plan() {
    for ext in ["json", "previous.json"] {
        let (tmp, l, path) = tracked(false);
        fs::write(path.with_extension(ext), br#"{"v":2,"new":"unknown"}"#).unwrap();
        let snapshot =
            || ["json", "previous.json"].map(|e| fs::read(path.with_extension(e)).unwrap());
        let before = snapshot();
        l.close("t1", "merged", 33).unwrap();
        assert!(run(tmp.path(), tmp.path(), &["stage", "add", "New"]).is_err());
        let error = run(tmp.path(), tmp.path(), &["show"]).unwrap_err();
        assert!(error.contains("version"), "{error}");
        assert_eq!(snapshot(), before);
    }
}

#[test]
fn oversized_plan_and_link_are_kept_without_following_the_link() {
    let (tmp, _l, path) = tracked(false);
    let big = vec![b' '; store::READ_MAX as usize + 1];
    fs::write(&path, &big).unwrap();
    run(tmp.path(), tmp.path(), &["show"]).unwrap();
    assert!(kept(&path, &big));
    let target = tmp.path().join("outside");
    fs::rename(&path, &target).unwrap();
    let bytes = fs::read(&target).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    run(tmp.path(), tmp.path(), &["show"]).unwrap();
    assert!(!path.is_symlink());
    assert_eq!(fs::read(target).unwrap(), bytes);
    assert!(
        fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .any(|e| e.path().is_symlink())
    );
}

#[test]
fn tasks_never_touch_either_plan_or_wait_history() {
    let (_tmp, l, path) = tracked(false);
    let prev = path.with_extension("previous.json");
    let waits = path.with_extension("waits.json");
    fs::write(&waits, br#"{"v":9}"#).unwrap();
    let bytes = || [path.clone(), prev.clone(), waits.clone()].map(|p| fs::read(p).unwrap());
    let before = bytes();
    l.change_task_with_wakes("t1", |t, _| {
        t.title = "Current".into();
        t.after = vec![store::new_id()?; 9];
        t.after.push("future:1".into());
        Ok(true)
    })
    .unwrap();
    l.close("t1", "merged", 33).unwrap();
    let view = shown(&path);
    assert_eq!(view["card"]["title"], "Current");
    assert_eq!(view["state"], "merged");
    assert_eq!(view["edges"]["future:1"]["missing"], true);
    assert_eq!(bytes(), before);
    fs::write(&prev, b"cut").unwrap();
    l.change_task_with_wakes("t1", |t, _| {
        t.closed = None;
        Ok(true)
    })
    .unwrap();
    assert_eq!(fs::read(&prev).unwrap(), b"cut");
    assert_eq!(shown(&path)["state"], "open");
    assert!(kept(&path, b"cut"));
    assert_eq!(fs::read(&path).unwrap(), before[0]);
}

#[test]
fn last_readable_dated_line_wins_and_future_version_masks_only_its_key() {
    let (tmp, l, path) = tracked(false);
    let home = tmp.path();
    let archive = home.join("task-archive.jsonl");
    let row = |title: &str, at: u64| json!({"id":"t1","created":10,"updated":at,"v":1,"title":title,"closed":{"how":"merged","at":at}});
    fs::write(&archive, format!("{}\n", row("Archive", 90))).unwrap();
    assert_eq!(shown(&path)["state"], "open");
    l.change(|s| {
        s.tasks.clear();
        Ok(((), true))
    })
    .unwrap();
    let mut long = row("Too long", 70);
    long["note"] = json!("x".repeat(4 << 20));
    let mut exact = row("Latest", 15);
    exact["note"] = json!("");
    let room = (4 << 20) - exact.to_string().len();
    exact["note"] = json!("x".repeat(room));
    fs::write(
        &archive,
        format!(
            "{}\n{long}\n{exact}\n{long}\ninvalid\n{}\n{{cut",
            row("First", 90),
            json!({"id":"t1","created":11,"v":2})
        ),
    )
    .unwrap();
    let view = shown(&path);
    assert_eq!(view["card"]["title"], "Latest");
    assert_eq!(view["card"]["ended_at"], 15);
    for unknown in [
        json!({"id":"t1","created":10,"v":2,"closed":"future"}),
        json!({"id":"t1","created":10,"v":1,"title":"Build","updated":25,"closed":null}),
    ] {
        fs::write(&archive, format!("{}\n{unknown}\n", row("Old", 90))).unwrap();
        let view = shown(&path);
        assert_eq!(view["state"], "unknown");
        assert_eq!(view["card"]["title"], "Build");
        assert!(view["card"]["ended_at"].is_null());
    }
    fs::remove_file(&archive).unwrap();
    assert_eq!(shown(&path)["state"], "unknown");
    std::os::unix::fs::symlink(&path, &archive).unwrap();
    assert!(shown(&path)["repair_error"].is_string());
}

#[test]
fn archive_snapshot_stops_at_original_length_and_releases_locks() {
    let (tmp, l, path) = tracked(true);
    let home = tmp.path();
    l.close("t1", "dropped", 8).unwrap();
    let snapshot = operate(home, home, home, &["show", "t1"]).unwrap();
    l.make(home, None, "Later", &[], false, 50).unwrap();
    run(home, home, &["stage", "add", "After"]).unwrap();
    use std::io::Write;
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(home.join("task-archive.jsonl"))
        .unwrap();
    writeln!(f, "{}", json!({"id":"t1","created":10,"v":2})).unwrap();
    assert_eq!(snapshot.show()["state"], "dropped");
    assert_eq!(shown(&path)["state"], "unknown");
    assert!(shown(&path)["repair_error"].is_null());
    writeln!(f, "not json").unwrap();
    let warning = shown(&path)["repair_error"].to_string();
    assert!(warning.contains("1 line cannot be read"), "{warning}");
}

#[test]
fn locate_keeps_conflicts_and_does_not_require_a_readable_source() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, _l, path) = tracked(false);
    let home = tmp.path();
    let other = home.join("new");
    let dst = file(home, &other);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o0)).unwrap();
    let mv = Moving::begin(home, home, &other);
    assert!(dst.exists() && path.exists());
    mv.finish(true).unwrap();
    assert!(!path.exists());
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&path, b"older").unwrap();
    Moving::begin(home, &other, home).finish(true).unwrap();
    assert!(!dst.exists() && path.is_file() && kept(&path, b"older"));
    let empty = tempfile::tempdir().unwrap();
    fs::write(empty.path().join("roads"), "damaged").unwrap();
    assert!(
        Moving::begin(empty.path(), home, &other)
            .finish(true)
            .is_err()
    );
}

#[test]
fn unreadable_plan_is_kept_and_copy_can_restore_it() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, _l, path) = tracked(false);
    fs::write(&path, b"unreadable").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o0)).unwrap();
    let view = shown(&path);
    assert_eq!(view["stage"], "One");
    let aside = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|ext| ext == "aside"))
        .unwrap();
    fs::set_permissions(&aside, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read(aside).unwrap(), b"unreadable");
}

#[test]
fn locate_conflict_never_mixes_two_projects() {
    for occupied in ["json", "previous.json"] {
        let (tmp, _l, src) = tracked(false);
        let home = tmp.path();
        let new = home.join("moved");
        let dest = file(home, &new);
        fs::write(dest.with_extension(occupied), b"unrelated").unwrap();
        let bytes = fs::read(&src).unwrap();
        Moving::begin(home, home, &new).finish(true).unwrap();
        assert!(kept(&dest, b"unrelated"));
        for ext in ["json", "previous.json"] {
            assert!(!src.with_extension(ext).exists());
            assert_eq!(fs::read(dest.with_extension(ext)).unwrap(), bytes);
        }
    }
}

#[test]
fn archive_does_not_return_partial_results_after_truncation() {
    let (tmp, l, _path) = tracked(true);
    let home = tmp.path();
    l.close("t1", "dropped", 20).unwrap();
    let file = fs::OpenOptions::new()
        .append(true)
        .open(home.join("task-archive.jsonl"))
        .unwrap();
    let len = file.metadata().unwrap().len();
    file.set_len(len + 1024).unwrap();
    let view = operate(home, home, home, &["show", "t1"]).unwrap();
    file.set_len(len).unwrap();
    let result = view.show();
    assert_eq!(result["state"], "unknown");
    assert!(result["repair_error"].is_string());
}

#[test]
fn version_zero_and_missing_active_restore_earlier_placements() {
    let (tmp, _l, path) = tracked(false);
    let home = tmp.path();
    run(home, home, &["stage", "rename", "One", "New"]).unwrap();
    fs::write(&path, br#"{"v":0}"#).unwrap();
    assert_eq!(shown(&path)["stage"], "One");
    assert!(kept(&path, br#"{"v":0}"#));
    fs::remove_file(&path).unwrap();
    assert_eq!(shown(&path)["stage"], "One");
    assert!(path.exists());
}

#[test]
fn owner_read_denied_even_when_others_have_read_access() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, _l, path) = tracked(false);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o044)).unwrap();
    let view = shown(&path);
    assert_eq!(view["stage"], "One");
    assert!(view["repair_error"].as_str().unwrap().contains(".aside"));
    assert!(fs::read(path).is_ok());
}

#[test]
fn locate_retry_replaces_both_stale_files_and_keeps_them_named() {
    let (tmp, _l, src) = tracked(false);
    let home = tmp.path();
    let new = home.join("other");
    let dst = file(home, &new);
    // The first copy landed, but the project was never moved.
    drop(Moving::begin(home, home, &new));
    run(home, home, &["stage", "rename", "One", "Two"]).unwrap();
    run(home, home, &["stage", "rename", "Two", "Three"]).unwrap();
    Moving::begin(home, home, &new).finish(true).unwrap();
    let view = run(home, &new, &["show"]).unwrap();
    assert_eq!(view["stages"][0]["name"], "Three");
    let prev = dst.with_extension("previous.json");
    assert_eq!(
        decode(&fs::read(prev).unwrap()).unwrap().stages[0].name,
        "Two"
    );
    assert!(!src.exists());
    assert_eq!(
        view["repair_error"]
            .as_str()
            .unwrap()
            .matches(".aside")
            .count(),
        2
    );
}

#[test]
fn locate_never_links_a_symlink_target_even_on_rollback() {
    use std::os::unix::fs::{MetadataExt, symlink};
    for success in [false, true] {
        let (tmp, _l, src) = tracked(false);
        let home = tmp.path();
        let new = home.join("other");
        let dst = file(home, &new);
        let target = home.join("outside");
        fs::rename(&src, &target).unwrap();
        symlink(&target, &src).unwrap();
        let mv = Moving::begin(home, home, &new);
        assert!(dst.symlink_metadata().is_err());
        assert_eq!(target.metadata().unwrap().nlink(), 1);
        let _ = mv.finish(success);
        assert!(src.is_symlink());
        assert!(dst.symlink_metadata().is_err());
        if success {
            assert_eq!(
                run(home, &new, &["show"]).unwrap()["stages"][0]["name"],
                "One"
            );
        }
        assert_eq!(target.metadata().unwrap().nlink(), 1);
    }
}

#[test]
fn locate_failure_names_source_and_destination_in_show() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, _l, src) = tracked(false);
    let home = tmp.path();
    let new = home.join("other");
    let dst = file(home, &new);
    fs::write(&dst, b"older").unwrap();
    let dir = src.parent().unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    let err = Moving::begin(home, home, &new).finish(true);
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(err.is_err());
    let view = run(home, &new, &["show"]).unwrap();
    let message = view["repair_error"].as_str().unwrap();
    for path in [&src, &dst] {
        assert!(message.contains(path.to_str().unwrap()), "{message}");
    }
}

#[test]
fn recovery_names_survive_failed_edits_until_the_file_is_removed() {
    let (tmp, _l, path) = tracked(false);
    let home = tmp.path();
    run(home, home, &["stage", "add", "Beta"]).unwrap();
    fs::write(&path, b"broken").unwrap();
    let err = run(home, home, &["idea", "add", "Task", "Beta"]).unwrap_err();
    let aside = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|s| s == "aside"))
        .unwrap();
    let name = aside.to_str().unwrap();
    assert!(err.contains("Beta") && err.contains(name), "{err}");
    assert!(
        run(home, home, &["show", "missing"])
            .unwrap_err()
            .contains(name)
    );
    assert!(
        shown(&path)["repair_error"]
            .as_str()
            .unwrap()
            .contains(name)
    );
    fs::remove_file(&aside).unwrap();
    assert!(shown(&path)["repair_error"].is_null());
}

#[test]
fn old_card_results_are_ignored_without_losing_the_plan() {
    let (tmp, _l, path) = tracked(false);
    let mut old = sample();
    for c in old["stages"][0]["cards"].as_array_mut().unwrap() {
        c["end"] = json!("done");
        c["ended_at"] = json!(23);
    }
    for ext in ["json", "previous.json"] {
        fs::write(path.with_extension(ext), old.to_string()).unwrap();
    }
    let view = shown(&path);
    assert_eq!(view["state"], "open");
    assert!(view["card"]["ended_at"].is_null() && view["card"]["end"].is_null());
    assert!(view["repair_error"].is_null());
    run(tmp.path(), tmp.path(), &["stage", "rename", "One", "New"]).unwrap();
    let mut want = sample();
    want["stages"][0]["name"] = json!("New");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap(),
        want
    );
}
