//! SET-PARITY-01: the two `S5` values are stored in core and checked on write.
use crate::api::{KNOWN_FEATURES, LifetimePatch, Request};
use crate::sessions::Sessions;
use serde_json::{Value, json};

fn save(core: &mut Sessions, key: &str, value: Value) -> Result<(), String> {
    let patch = LifetimePatch {
        features: Some([(key.to_string(), value)].into()),
        ..Default::default()
    };
    core.handle(Request::QuitSettings { patch }).map(|_| ())
}

#[test]
fn quit_settings_round_trips_the_s5_values_and_refuses_malformed_ones() {
    let home =
        std::env::temp_dir().join(format!("nunchiro-s5-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let stored = |key: &str| {
        let text = std::fs::read_to_string(home.join("settings.json")).unwrap_or_default();
        let file: Value = serde_json::from_str(&text).unwrap_or_default();
        file["features"].get(key).cloned()
    };
    let cases = [
        (
            "git.auto_enqueue_guard",
            vec![json!(false), json!(true)],
            vec![json!("off"), json!(0), json!({}), json!([])],
        ),
        (
            "git.stale_worktree_retention",
            vec![json!(3), json!(14), json!(7)],
            vec![
                json!(0),
                json!(30),
                json!(-7),
                json!(7.5),
                json!("7"),
                json!(true),
            ],
        ),
    ];
    for (key, good, bad) in cases {
        assert!(KNOWN_FEATURES.contains(&key), "{key} is a known feature");
        for value in bad {
            let refused = save(&mut core, key, value.clone());
            assert!(
                refused.as_ref().is_err_and(|e| e.contains(key)),
                "{key} took {value}: {refused:?}"
            );
            assert_eq!(stored(key), None, "{key} {value} was written");
        }
        for value in good {
            save(&mut core, key, value.clone()).unwrap();
            assert_eq!(stored(key), Some(value));
        }
        save(&mut core, key, Value::Null).unwrap();
        assert_eq!(stored(key), None, "null removes {key}");
    }
    drop(core);
    let _ = std::fs::remove_dir_all(&home);
}

/// Settings shows no control for the two values: a file that holds them loads, and another save keeps them.
#[test]
fn a_file_with_the_s5_values_loads_and_another_save_keeps_them() {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-s5-old-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(home).unwrap();
    let path = home.join("settings.json");
    let old = json!({ "git.auto_enqueue_guard": false, "git.stale_worktree_retention": 14 });
    std::fs::write(&path, json!({ "features": old }).to_string()).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    save(&mut core, "git.branch_prefix", json!("feat/")).unwrap();
    let file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for (key, value) in old.as_object().unwrap() {
        assert_eq!(&file["features"][key], value, "{key}");
    }
    assert_eq!(file["features"]["git.branch_prefix"], "feat/");
    drop(core);
    let _ = std::fs::remove_dir_all(&home);
}
