// A writer sends back the tag of what it read; a save on an older value changes nothing.
use super::*;
use serde_json::{Value, json};

/// The request as a window sends it, and the settings of the reply.
fn ask(core: &mut Sessions, patch: Value) -> Result<Value, String> {
    let request = json!({"op": "quit_settings", "patch": patch});
    let request = serde_json::from_value::<Request>(request).map_err(|e| e.to_string())?;
    let reply = core.handle(request)?;
    Ok(serde_json::to_value(reply).unwrap()["settings"].clone())
}
fn tag(core: &mut Sessions, key: &str) -> Value {
    ask(core, json!({})).unwrap()["feature_tags"][key].clone()
}
fn file(home: &Path) -> Vec<u8> {
    fs::read(home.join("settings.json")).unwrap()
}
fn opened(name: &str, features: Value) -> (ScratchDir, Sessions) {
    let home = scratch(name);
    let text = json!({"features": features}).to_string();
    fs::write(home.join("settings.json"), text).unwrap();
    let core = Sessions::open(&home).unwrap();
    (home, core)
}

#[test]
fn a_save_on_an_older_value_is_refused_and_writes_nothing() {
    let (home, mut core) = opened(
        "stale-old",
        json!({"team.a": {"enabled": true}, "team.b": 1}),
    );
    let seen = tag(&mut core, "team.a");
    assert_eq!(
        seen.as_str().map(str::len),
        Some(64),
        "one tag per key: {seen}"
    );
    ask(
        &mut core,
        json!({"features": {"team.a": {"enabled": false}}, "expected": {"team.a": seen}}),
    )
    .unwrap();
    let before = file(&home);
    let stale =
        json!({"features": {"team.a": {"enabled": true, "x": 1}}, "expected": {"team.a": seen}});
    assert_eq!(ask(&mut core, stale).unwrap_err(), "setting_changed");
    // Two keys, one of them old: neither is saved.
    let b = tag(&mut core, "team.b");
    let two = json!({"features": {"team.a": 1, "team.b": 2}, "keep_awake": true, "expected": {"team.a": seen, "team.b": b}});
    assert_eq!(ask(&mut core, two).unwrap_err(), "setting_changed");
    assert_eq!(file(&home), before, "byte for byte the same");
    let now = ask(&mut core, json!({})).unwrap();
    assert_eq!(
        now["features"],
        json!({"team.a": {"enabled": false}, "team.b": 1})
    );
    assert_eq!(now["keep_awake"], false);
    // The tag of the reply is the one the next save needs, and a save without tags works as before.
    let fresh = now["feature_tags"]["team.a"].clone();
    ask(
        &mut core,
        json!({"features": {"team.a": 5}, "expected": {"team.a": fresh}}),
    )
    .unwrap();
    let plain = ask(&mut core, json!({"features": {"team.a": 6}})).unwrap();
    assert_eq!(plain["features"]["team.a"], 6);
    drop(core);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_refused_save_makes_no_folder_and_stamps_no_record() {
    let (home, mut core) = opened("stale-side", json!({"team.a": 1}));
    let before = file(&home);
    let others = [
        json!({"worktrees_dir": home.join("elsewhere")}),
        json!({"orchestration": {"create_override": true}}),
        // A bad key is a refusal of its own: the comparison comes first.
        json!({"features": {"nodot": 1}}),
    ];
    for mut patch in others {
        patch["expected"] = json!({"team.a": "0".repeat(64)});
        assert_eq!(
            ask(&mut core, patch.clone()).unwrap_err(),
            "setting_changed",
            "{patch}"
        );
        assert_eq!(file(&home), before, "{patch}");
    }
    assert!(!home.join("skills/orchestration").exists());
    assert!(!home.join("elsewhere").exists());
    drop(core);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_save_can_depend_on_a_setting_that_it_only_read() {
    let (home, mut core) = opened("stale-read", json!({"team.a": 1, "team.b": 1}));
    let (a, b) = (tag(&mut core, "team.a"), tag(&mut core, "team.b"));
    ask(&mut core, json!({"features": {"team.b": 2}})).unwrap();
    let before = file(&home);
    let patch = json!({"features": {"team.a": 2}, "expected": {"team.a": a, "team.b": b}});
    assert_eq!(ask(&mut core, patch).unwrap_err(), "setting_changed");
    // `expected` alone compares and writes nothing.
    assert_eq!(
        ask(&mut core, json!({"expected": {"team.b": b}})).unwrap_err(),
        "setting_changed"
    );
    ask(&mut core, json!({"expected": {"team.a": a}})).unwrap();
    assert_eq!(file(&home), before);
    drop(core);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_absent_key_is_expected_as_null() {
    let (home, mut core) = opened("stale-absent", json!({"team.none": null, "team.here": 1}));
    let read = ask(&mut core, json!({})).unwrap();
    assert_eq!(
        read["feature_tags"].get("team.none"),
        None,
        "a stored null is absent"
    );
    // Absent as expected, a stored null too.
    ask(
        &mut core,
        json!({"features": {"team.new": 1}, "expected": {"team.new": null}}),
    )
    .unwrap();
    ask(
        &mut core,
        json!({"features": {"team.none": 1}, "expected": {"team.none": null}}),
    )
    .unwrap();
    // Expected absent, but it is there; expected there, but it was removed.
    let there = json!({"features": {"team.new": 2}, "expected": {"team.new": null}});
    assert_eq!(ask(&mut core, there).unwrap_err(), "setting_changed");
    let seen = read["feature_tags"]["team.here"].clone();
    ask(
        &mut core,
        json!({"features": {"team.here": null}, "expected": {"team.here": seen}}),
    )
    .unwrap();
    let removed = json!({"features": {"team.here": 2}, "expected": {"team.here": seen}});
    assert_eq!(ask(&mut core, removed).unwrap_err(), "setting_changed");
    drop(core);
    fs::remove_dir_all(home).unwrap();
}

/// An older core refuses a field that it does not know, so a patch without `expected` must not name it.
#[test]
fn an_unused_expected_is_not_on_the_wire() {
    let wire = serde_json::to_value(LifetimePatch::default()).unwrap();
    assert!(wire.get("expected").is_none(), "{wire}");
    let used = json!({"expected": {"a.b": null}});
    let used: LifetimePatch = serde_json::from_value(used).unwrap();
    assert_eq!(
        serde_json::to_value(used).unwrap()["expected"],
        json!({"a.b": null})
    );
}

/// Names have no length limit, so a valid file can hold more names than a reply has room for twice.
#[test]
fn too_many_long_names_leave_out_every_tag() {
    let named = |n: usize, len: usize| -> Value {
        let name = |i: usize| format!("a.{i:03}{}", "x".repeat(len - 5));
        (0..n)
            .map(|i| (name(i), json!(i)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    let (home, mut core) = opened("stale-long", named(256, 16_000));
    let read = ask(&mut core, json!({})).unwrap();
    assert_eq!(read["features"].as_object().unwrap().len(), 256);
    assert_eq!(read.get("feature_tags"), None);
    assert!(read.to_string().len() < 5 * 1024 * 1024);
    let key = read["features"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    let saved = ask(&mut core, json!({"features": {&key: "new"}})).unwrap();
    assert_eq!(saved["features"][&key], "new");
    assert_eq!(saved.get("feature_tags"), None);
    drop(core);
    fs::remove_dir_all(home).unwrap();
    // Names plus tags: exactly 64 KB is complete, one letter more is left out whole.
    for (len, complete) in [(16_384 - 64, true), (16_385 - 64, false)] {
        let (home, mut core) = opened("stale-edge", named(4, len));
        let read = ask(&mut core, json!({})).unwrap();
        let tags = read
            .get("feature_tags")
            .and_then(Value::as_object)
            .map(|m| m.len());
        assert_eq!(tags, complete.then_some(4), "{len}");
        drop(core);
        fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn a_remote_patch_expects_only_the_keys_it_may_write() {
    let check = |patch: Value| {
        let patch = serde_json::from_value::<LifetimePatch>(patch).map_err(|e| e.to_string())?;
        crate::machines::settings::check_quit_patch(&patch)
    };
    let allowed = json!({"features": {"git.auto_pull": true}, "expected": {"git.auto_pull": null, "accounts.default.claude": "x"}});
    assert_eq!(check(allowed), Ok(true));
    assert_eq!(
        check(json!({"expected": {"git.auto_pull": null}})),
        Ok(false),
        "alone it is a read"
    );
    let refused =
        check(json!({"features": {"git.auto_pull": true}, "expected": {"editor.app": null}}));
    assert!(
        refused
            .unwrap_err()
            .contains("\"editor.app\" is local-only")
    );
}

/// Sends `features` with the tags of `keys` as they are now.
fn save(core: &mut Sessions, features: Value, keys: &[&str]) -> Result<Value, String> {
    let expected: serde_json::Map<_, _> =
        keys.iter().map(|k| (k.to_string(), tag(core, k))).collect();
    ask(core, json!({"features": features, "expected": expected}))
}

#[test]
fn the_auto_list_is_not_saved_while_the_account_registry_is_incomplete() {
    let list = json!({"accounts.auto": ["claude:own"]});
    // Another version of the file: the core sets it aside and starts with an empty list.
    let (home, mut core) = opened("auto-aside", json!({"accounts.default.codex": "abc"}));
    let registry = home.join("accounts.toml");
    fs::write(&registry, "version = 9\n").unwrap();
    let before = file(&home);
    for value in [list.clone(), json!({"accounts.auto": null})] {
        let refused = save(&mut core, value, &["accounts.auto"]).unwrap_err();
        assert_eq!(refused, "account_list_incomplete");
    }
    assert!(!registry.exists(), "it was set aside");
    assert_eq!(file(&home), before, "byte for byte the same");
    save(&mut core, json!({"team.style": "save"}), &[]).unwrap();
    // A good registry beside the old set-aside file.
    let good = "version = 1\n[[accounts]]\nagent = \"codex\"\nid = \"abc\"\nlabel = \"two\"\n";
    fs::write(&registry, good).unwrap();
    save(&mut core, list.clone(), &["accounts.auto"]).unwrap();
    // A file that cannot be read.
    fs::write(&registry, "version = ").unwrap();
    let refused = save(&mut core, json!({"accounts.auto": []}), &[]).unwrap_err();
    assert_eq!(refused, "account_list_incomplete");
    assert_eq!(
        core.settings.features["accounts.auto"],
        list["accounts.auto"]
    );
}

#[test]
fn the_first_auto_list_is_refused_when_a_default_account_changed() {
    let (_home, mut core) = opened("auto-default", json!({"accounts.default.codex": "abc"}));
    let keys = [
        "accounts.auto",
        "accounts.default.claude",
        "accounts.default.codex",
    ];
    let expected: serde_json::Map<_, _> = keys
        .iter()
        .map(|k| (k.to_string(), tag(&mut core, k)))
        .collect();
    save(&mut core, json!({"accounts.default.codex": "xyz"}), &[]).unwrap();
    let first = json!({"features": {"accounts.auto": ["codex:abc"]}, "expected": expected});
    assert_eq!(ask(&mut core, first).unwrap_err(), "setting_changed");
}

#[test]
fn a_list_of_more_accounts_than_the_limit_is_refused_in_plain_words() {
    let (home, mut core) = opened("auto-many", json!({"accounts.auto": ["claude:own"]}));
    let before = file(&home);
    let many: Vec<_> = (0..65).map(|i| format!("codex:a{i}")).collect();
    let refused = save(
        &mut core,
        json!({"accounts.auto": many}),
        &["accounts.auto"],
    )
    .unwrap_err();
    assert_eq!(refused, "Auto can use at most 64 accounts.");
    assert_eq!(file(&home), before);
}

/// Paid use with both limits, as the file holds it.
fn paid(on: bool) -> Value {
    json!({"enabled": on, "mode": "per_day", "per_run_micro_usd": 1_000_000, "per_day_micro_usd": 5_000_000, "harness": "codex"})
}
/// Paid use as the running core and as the file have it, and whether a start could use it.
fn paid_now(home: &Path, core: &Sessions) -> (Value, Value, bool) {
    let file: Value = serde_json::from_slice(&file(home)).unwrap();
    let features = &core.settings.features;
    let used = crate::staffing::facts::overflow(features).is_some();
    let held = features.get("team.overflow").cloned().unwrap_or_default();
    (held, file["features"]["team.overflow"].clone(), used)
}

#[test]
fn a_repaired_auto_list_does_not_bring_paid_use_back() {
    for (name, broken) in [
        ("word", json!("broken")),
        ("name", json!(["acp:BAD"])),
        ("twice", json!(["claude:own", "claude:own"])),
    ] {
        let stored = json!({"accounts.auto": broken, "team.overflow": paid(true)});
        let (home, mut core) = opened(&format!("paid-mend-{name}"), stored);
        assert!(!paid_now(&home, &core).2, "off while it cannot be read");
        // As a window sends it that did not read the paid setting, or an older one.
        save(&mut core, json!({"accounts.auto": ["claude:own"]}), &[]).unwrap();
        assert_eq!(
            paid_now(&home, &core),
            (paid(false), paid(false), false),
            "{name}: off, and its limits stay"
        );
    }
}

#[test]
fn a_removed_unreadable_auto_list_does_not_bring_paid_use_back() {
    let stored = json!({"accounts.auto": 7, "team.overflow": paid(true)});
    let (home, mut core) = opened("paid-mend-null", stored);
    save(&mut core, json!({"accounts.auto": null}), &[]).unwrap();
    assert_eq!(paid_now(&home, &core), (paid(false), paid(false), false));
}

#[test]
fn paid_use_that_another_window_turned_on_beside_an_unreadable_list_goes_off_with_the_repair() {
    let stored = json!({"accounts.auto": "broken", "team.overflow": paid(false)});
    let (home, mut core) = opened("paid-mend-second", stored);
    save(&mut core, json!({"team.overflow": paid(true)}), &[]).unwrap();
    save(&mut core, json!({"accounts.auto": ["claude:own"]}), &[]).unwrap();
    assert_eq!(paid_now(&home, &core), (paid(false), paid(false), false));
}

/// The file was changed by hand after the core read it: the accounts reply shows the list of the file.
#[test]
fn an_auto_list_that_only_the_file_has_broken_does_not_leave_paid_use_on() {
    let stored = json!({"accounts.auto": ["claude:own"], "team.overflow": paid(true)});
    let (home, mut core) = opened("paid-mend-file", stored);
    let by_hand = json!({"features": {"accounts.auto": "broken", "team.overflow": paid(true)}});
    fs::write(home.join("settings.json"), by_hand.to_string()).unwrap();
    save(&mut core, json!({"accounts.auto": ["codex:own"]}), &[]).unwrap();
    assert_eq!(paid_now(&home, &core), (paid(false), paid(false), false));
}

#[test]
fn a_repair_that_turns_paid_use_on_itself_keeps_it_on() {
    let stored = json!({"accounts.auto": "broken", "team.overflow": paid(false)});
    let (home, mut core) = opened("paid-mend-on", stored);
    let both = json!({"accounts.auto": [], "team.overflow": paid(true)});
    save(&mut core, both, &["accounts.auto", "team.overflow"]).unwrap();
    assert_eq!(paid_now(&home, &core), (paid(true), paid(true), true));
}

#[test]
fn a_save_of_a_readable_auto_list_leaves_paid_use_alone() {
    let stored = json!({"accounts.auto": ["claude:own"], "team.overflow": paid(true)});
    let (home, mut core) = opened("paid-mend-none", stored);
    save(&mut core, json!({"accounts.auto": []}), &[]).unwrap();
    assert_eq!(paid_now(&home, &core), (paid(true), paid(true), true));
}

/// Serde reads a plain list as the fields in their order; the rules above look for `enabled` by its name.
#[test]
fn paid_use_stored_as_a_plain_list_is_off_and_never_saved() {
    let odd = json!([
        true, "per_day", 1_000_000, 5_000_000, "codex", null, null, null
    ]);
    let stored = json!({"accounts.auto": "broken", "team.overflow": odd});
    let (home, mut core) = opened("paid-plain-list", stored);
    save(&mut core, json!({"accounts.auto": ["claude:own"]}), &[]).unwrap();
    assert!(
        !paid_now(&home, &core).2,
        "a repair of the list starts no paid use"
    );
    let before = file(&home);
    assert!(save(&mut core, json!({"team.overflow": odd}), &[]).is_err());
    assert_eq!(file(&home), before, "byte for byte the same");
}

#[test]
fn paid_use_is_not_turned_on_while_the_account_registry_is_incomplete() {
    let stored = json!({"accounts.auto": [], "team.overflow": paid(false)});
    let (home, mut core) = opened("paid-aside", stored);
    // Another version of the file, then one that cannot be read.
    for registry in ["version = 9\n", "version = "] {
        fs::write(home.join("accounts.toml"), registry).unwrap();
        let before = file(&home);
        let refused = save(&mut core, json!({"team.overflow": paid(true)}), &[]).unwrap_err();
        assert_eq!(refused, "account_list_incomplete", "{registry:?}");
        assert_eq!(file(&home), before, "byte for byte the same");
    }
    assert!(!paid_now(&home, &core).2);
}

#[test]
fn paid_use_can_always_be_turned_off_or_removed() {
    for off in [paid(false), json!(null)] {
        let stored = json!({"accounts.auto": [], "team.overflow": paid(true)});
        let (home, mut core) = opened("paid-aside-off", stored);
        fs::write(home.join("accounts.toml"), "version = ").unwrap();
        save(&mut core, json!({"team.overflow": off}), &[]).unwrap();
        assert_eq!(paid_now(&home, &core), (off.clone(), off, false));
    }
}
