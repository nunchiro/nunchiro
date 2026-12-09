use super::super::routine::{
    Action, AlongsideConfig, AlongsideStore, FILE_MAX, InputSource, KeyedItem, RoutineMode,
    RoutineState, SIDECAR_DIR, STATE_DIR, load_state, save_state, sidecar_path,
};
use super::super::{FILE, Schedules};
use super::{known, make_run, sample_cfg, temp_home};
use crate::api::Request;
use crate::sessions::Sessions;
use serde_json::json;

#[test]
fn hmac_sidecar_roundtrip_and_tamper_fail_closed() {
    let dir = temp_home("hmac-tamper");
    let mut store = AlongsideStore::load(&dir).unwrap();
    assert!(store.list().is_empty());

    let saved = store
        .upsert(sample_cfg(
            "abcd1234",
            vec![InputSource::Loops, InputSource::Digest, InputSource::Loops],
        ))
        .unwrap();
    assert_eq!(saved.inputs, vec![InputSource::Digest, InputSource::Loops]);
    assert!(!saved.seal.is_empty());

    let reloaded = AlongsideStore::load(&dir).unwrap();
    assert_eq!(reloaded.list(), std::slice::from_ref(&saved));

    let path = sidecar_path(&dir);
    let original = std::fs::read(&path).unwrap();

    // 1. Tampered field byte (page id) -> fail closed.
    let tampered = String::from_utf8(original.clone())
        .unwrap()
        .replace("daily_brief", "tampered_pg");
    std::fs::write(&path, tampered).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());

    // 2. Missing/cleared entry seal -> fail closed.
    let stripped = String::from_utf8(original.clone())
        .unwrap()
        .replace(&saved.seal, "");
    std::fs::write(&path, stripped).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());

    // 3. Tampered whole-file seal -> fail closed.
    let mut doc: serde_json::Value = serde_json::from_slice(&original).unwrap();
    doc["file_seal"] = json!("00".repeat(32));
    std::fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());

    // 4. Unknown version -> fail closed.
    let mut doc: serde_json::Value = serde_json::from_slice(&original).unwrap();
    doc["version"] = json!(2);
    std::fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());

    // 5. Unknown field -> fail closed (`deny_unknown_fields`).
    let mut doc: serde_json::Value = serde_json::from_slice(&original).unwrap();
    doc["extra"] = json!(true);
    std::fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());

    // 6. Oversize file (> 1 MiB) -> fail closed.
    std::fs::write(&path, vec![b' '; (FILE_MAX + 16) as usize]).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());

    // Restore valid sidecar and confirm recovery.
    std::fs::write(&path, &original).unwrap();
    assert_eq!(AlongsideStore::load(&dir).unwrap().list().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sidecar_refuses_symlinked_file_and_directory() {
    let dir = temp_home("symlinks");
    let decoy = dir.join("decoy.json");
    std::fs::write(&decoy, b"{}").unwrap();

    // Symlinked sidecar file.
    let sched_dir = dir.join(SIDECAR_DIR);
    std::fs::create_dir_all(&sched_dir).unwrap();
    std::os::unix::fs::symlink(&decoy, sidecar_path(&dir)).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());
    std::fs::remove_dir_all(&sched_dir).unwrap();

    // Symlinked schedule directory.
    let real_dir = dir.join("real-sched");
    std::fs::create_dir_all(&real_dir).unwrap();
    std::os::unix::fs::symlink(&real_dir, &sched_dir).unwrap();
    assert!(AlongsideStore::load(&dir).is_err());

    let mut store = AlongsideStore::load(&real_dir).unwrap();
    let err = store.upsert(AlongsideConfig {
        entry_id: "../escape".into(),
        mode: RoutineMode::Alongside,
        inputs: vec![InputSource::Digest],
        page: None,
        min_force_hours: None,
        seal: String::new(),
    });
    assert!(err.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runtime_state_updates_never_rewrite_sealed_sidecar_or_legacy_schedules() {
    let utc = |_: i64| 0;
    let dir = temp_home("rollback-safe");
    let mut schedules = Schedules::load(&dir);
    let entry = schedules
        .add(
            make_run(&dir),
            "08:30".into(),
            true,
            None,
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();
    let legacy_before = std::fs::read(dir.join(FILE)).unwrap();

    let mut store = AlongsideStore::load(&dir).unwrap();
    store
        .upsert(sample_cfg(&entry.id, vec![InputSource::Digest]))
        .unwrap();
    let sidecar_before = std::fs::read(sidecar_path(&dir)).unwrap();

    // Legacy schedules.json is byte-for-byte unchanged after configuring alongside sidecar.
    assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), legacy_before);

    // Writing runtime state touches only alongside-state/<id>.json, never alongside.json.
    let mut state = RoutineState::empty(&entry.id);
    state.last_checked_at = Some(123_456);
    state.skipped_runs = 7;
    state.items.push(KeyedItem {
        id: "k1".into(),
        source: InputSource::Digest,
        payload: json!({"v": 1}),
    });
    save_state(&dir, &state).unwrap();

    assert_eq!(std::fs::read(sidecar_path(&dir)).unwrap(), sidecar_before);
    assert_eq!(load_state(&dir, &entry.id).unwrap(), state);

    // Editing a schedule rebinds the alongside sidecar & state to the new id.
    let edited = schedules
        .add(
            make_run(&dir),
            "09:00".into(),
            true,
            Some(&entry.id),
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();
    let rebound = AlongsideStore::load(&dir).unwrap();
    assert!(rebound.get(&entry.id).is_none());
    assert!(rebound.get(&edited.id).is_some());
    assert_eq!(load_state(&dir, &edited.id).unwrap().skipped_runs, 7);

    // Removing the schedule cleans up its alongside config too.
    schedules.remove(&edited.id).unwrap();
    assert!(AlongsideStore::load(&dir).unwrap().list().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn routine_set_clears_state_when_inputs_or_mode_change() {
    let utc = |_: i64| 0;
    let dir = temp_home("set-clears-state");
    let mut core = Sessions::open(&dir).unwrap();
    let entry = core
        .schedules
        .add(
            make_run(&dir),
            "08:30".into(),
            true,
            None,
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();

    core.handle(Request::Routine {
        action: Action::Set {
            entry_id: entry.id.clone(),
            mode: RoutineMode::Alongside,
            inputs: vec![InputSource::Digest, InputSource::CalendarToday],
            page: Some("brief".into()),
            min_force_hours: Some(24),
        },
    })
    .unwrap();

    let mut state = RoutineState::empty(&entry.id);
    state.last_completed_at = Some(1000);
    state.items.push(KeyedItem {
        id: "ev1".into(),
        source: InputSource::CalendarToday,
        payload: json!({"title": "Standup"}),
    });
    save_state(&dir, &state).unwrap();

    // Updating only page with same inputs and mode preserves state.
    core.handle(Request::Routine {
        action: Action::Set {
            entry_id: entry.id.clone(),
            mode: RoutineMode::Alongside,
            inputs: vec![InputSource::CalendarToday, InputSource::Digest],
            page: Some("brief_v2".into()),
            min_force_hours: Some(24),
        },
    })
    .unwrap();
    assert_eq!(load_state(&dir, &entry.id).unwrap().items.len(), 1);

    // Dropping an input clears stored state so no false removals occur.
    core.handle(Request::Routine {
        action: Action::Set {
            entry_id: entry.id.clone(),
            mode: RoutineMode::Alongside,
            inputs: vec![InputSource::Digest],
            page: Some("brief_v2".into()),
            min_force_hours: Some(24),
        },
    })
    .unwrap();
    let after_drop = load_state(&dir, &entry.id).unwrap();
    assert!(
        after_drop.items.is_empty(),
        "changing inputs must clear cached state"
    );

    // Changing mode also clears stored state.
    save_state(&dir, &state).unwrap();
    core.handle(Request::Routine {
        action: Action::Set {
            entry_id: entry.id.clone(),
            mode: RoutineMode::Standard,
            inputs: vec![InputSource::Digest],
            page: None,
            min_force_hours: None,
        },
    })
    .unwrap();
    assert!(
        load_state(&dir, &entry.id).unwrap().items.is_empty(),
        "changing mode must clear cached state"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn routine_set_preserves_old_config_when_state_clear_fails() {
    let utc = |_: i64| 0;
    let dir = temp_home("set-clear-before-save");
    let mut core = Sessions::open(&dir).unwrap();
    let entry = core
        .schedules
        .add(
            make_run(&dir),
            "08:30".into(),
            true,
            None,
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();

    core.handle(Request::Routine {
        action: Action::Set {
            entry_id: entry.id.clone(),
            mode: RoutineMode::Alongside,
            inputs: vec![InputSource::Digest, InputSource::CalendarToday],
            page: Some("brief".into()),
            min_force_hours: Some(24),
        },
    })
    .unwrap();

    let real_state = dir.join("real-state");
    std::fs::create_dir_all(&real_state).unwrap();
    let state_dir = dir.join(SIDECAR_DIR).join(STATE_DIR);
    std::os::unix::fs::symlink(&real_state, &state_dir).unwrap();

    let res = core.handle(Request::Routine {
        action: Action::Set {
            entry_id: entry.id.clone(),
            mode: RoutineMode::Alongside,
            inputs: vec![InputSource::Digest],
            page: Some("brief".into()),
            min_force_hours: Some(24),
        },
    });
    assert!(res.is_err(), "Set must fail when state dir is a symlink");

    let stored = AlongsideStore::load(&dir).unwrap();
    let cfg = stored.get(&entry.id).unwrap();
    assert_eq!(
        cfg.inputs,
        vec![InputSource::Digest, InputSource::CalendarToday],
        "failed state clear must leave previous sidecar config intact"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rebind_validates_new_id_and_replace_remove_report_corrupt_sidecar() {
    let utc = |_: i64| 0;
    let dir = temp_home("rebind-and-hooks");
    let mut schedules = Schedules::load(&dir);
    let entry = schedules
        .add(
            make_run(&dir),
            "08:30".into(),
            true,
            None,
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();
    let mut store = AlongsideStore::load(&dir).unwrap();
    store
        .upsert(sample_cfg(&entry.id, vec![InputSource::Digest]))
        .unwrap();

    // rebind must reject invalid new_id.
    assert!(
        store.rebind(&entry.id, "../escape").is_err(),
        "rebind must validate new_id"
    );

    // Corrupt sidecar: schedule replace and remove must refuse BEFORE changing schedules.json.
    std::fs::write(sidecar_path(&dir), b"{corrupt").unwrap();
    assert!(
        schedules
            .add(
                make_run(&dir),
                "09:00".into(),
                true,
                Some(&entry.id),
                &known(&dir),
                0,
                &utc,
            )
            .is_err(),
        "schedule replace must not silently swallow corrupt sidecar"
    );
    let after_replace = Schedules::load(&dir).list().unwrap();
    assert_eq!(after_replace.len(), 1);
    assert_eq!(after_replace[0].id, entry.id);
    assert_eq!(after_replace[0].at, "08:30");

    assert!(
        schedules.remove(&entry.id).is_err(),
        "schedule remove must not silently swallow corrupt sidecar"
    );
    let after_remove = Schedules::load(&dir).list().unwrap();
    assert_eq!(
        after_remove.len(),
        1,
        "failed schedule remove must leave schedules.json untouched"
    );
    assert_eq!(after_remove[0].id, entry.id);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_and_replace_refuse_symlinked_state_dir_before_editing_schedules() {
    let utc = |_: i64| 0;
    let dir = temp_home("symlink-state-preflight");
    let mut schedules = Schedules::load(&dir);
    let entry = schedules
        .add(
            make_run(&dir),
            "08:30".into(),
            true,
            None,
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();
    let sched_dir = dir.join(SIDECAR_DIR);
    std::fs::create_dir_all(&sched_dir).unwrap();
    let real_state = dir.join("real-state");
    std::fs::create_dir_all(&real_state).unwrap();
    let target = real_state.join(format!("{}.json", entry.id));
    std::fs::write(&target, b"{}").unwrap();
    std::os::unix::fs::symlink(&real_state, sched_dir.join(STATE_DIR)).unwrap();

    assert!(
        schedules
            .add(
                make_run(&dir),
                "09:00".into(),
                true,
                Some(&entry.id),
                &known(&dir),
                0,
                &utc,
            )
            .is_err(),
        "replace must refuse symlinked state dir before editing schedules.json"
    );
    assert_eq!(Schedules::load(&dir).list().unwrap()[0].id, entry.id);

    assert!(
        schedules.remove(&entry.id).is_err(),
        "remove must refuse symlinked state dir before editing schedules.json"
    );
    let remaining = Schedules::load(&dir).list().unwrap();
    assert_eq!(
        remaining.len(),
        1,
        "failed remove on symlinked state dir must keep entry in schedules.json"
    );
    assert_eq!(remaining[0].id, entry.id);
    assert!(
        target.exists(),
        "target file inside symlinked state dir must not be deleted"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_state_refuses_symlinked_state_dir() {
    let dir = temp_home("remove-state-symlink");
    let mut store = AlongsideStore::load(&dir).unwrap();
    store
        .upsert(sample_cfg("abcd1234", vec![InputSource::Digest]))
        .unwrap();
    let real_state = dir.join("real-state");
    std::fs::create_dir_all(&real_state).unwrap();
    let target = real_state.join("abcd1234.json");
    std::fs::write(&target, b"{}").unwrap();
    let state_dir = dir.join(SIDECAR_DIR).join(STATE_DIR);
    std::os::unix::fs::symlink(&real_state, &state_dir).unwrap();

    assert!(
        store.remove("abcd1234").is_err(),
        "remove must refuse symlinked state dir"
    );
    assert!(
        target.exists(),
        "target file inside symlinked state dir must not be deleted"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
