//! The default for work without a kind: only a new home gets the order, and never through a lost write.
use super::*;
use crate::staffing::rows::{DEFAULT_KEY, WorkDefault, on_here, work_default};
use crate::team::LEVELS_KEY;
use serde_json::json;

fn home(name: &str) -> PathBuf {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("work-default-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    home
}

/// The default after a start, and after the next start.
fn starts(home: &Path) -> [WorkDefault; 2] {
    [(); 2].map(|()| work_default(&Sessions::open(home).unwrap().settings.features))
}

#[test]
fn new_home_gets_the_order_only_when_the_table_is_on() {
    let off = home("new-off");
    assert_eq!(starts(&off), [WorkDefault::Levels; 2]);
    let _on = on_here();
    assert_eq!(
        starts(&off),
        [WorkDefault::Levels; 2],
        "a home made before keeps its levels"
    );
    let on = home("new-on");
    assert_eq!(starts(&on), [WorkDefault::Order; 2]);
    let file: serde_json::Value =
        serde_json::from_slice(&fs::read(on.join("settings.json")).unwrap()).unwrap();
    assert_eq!(
        file["features"],
        json!({ DEFAULT_KEY: "order", crate::browser::AGENT_DEFAULT_KEY: "sealed" })
    );
    for home in [off, on] {
        let _ = fs::remove_dir_all(home);
    }
}

#[test]
fn home_with_only_a_core_token_is_existing() {
    let _on = on_here();
    let home = home("token");
    fs::write(home.join("core.token"), "ephemeral-token").unwrap();
    assert_eq!(starts(&home), [WorkDefault::Levels; 2]);
    let _ = fs::remove_dir_all(home);
}

#[test]
fn changed_levels_stay_the_default() {
    let _on = on_here();
    let home = home("levels");
    let features = json!({ LEVELS_KEY: { "claude": { "light": { "model": "sonnet" } } } });
    let file = json!({ "features": features }).to_string();
    fs::write(home.join("settings.json"), file).unwrap();
    assert_eq!(starts(&home), [WorkDefault::Levels; 2]);
    let _ = fs::remove_dir_all(home);
}

#[test]
fn failed_first_write_keeps_the_levels() {
    let _on = on_here();
    let home = home("failed");
    let mut core = Sessions::open(&home).unwrap();
    core.settings.features.clear();
    // A folder in the place of the file: nothing can be written there.
    fs::remove_file(home.join("settings.json")).unwrap();
    fs::create_dir(home.join("settings.json")).unwrap();
    core.init_agent_browser_default(false);
    assert_eq!(work_default(&core.settings.features), WorkDefault::Levels);
    assert_eq!(
        core.settings.features[crate::browser::AGENT_DEFAULT_KEY],
        "sealed"
    );
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// An export with one file of notes, in its own folder.
fn exported(name: &str) -> (PathBuf, PathBuf) {
    let from = home(name);
    let file = from.join("export.json");
    let export = json!({ "nunchiro_export": 1, "files": { "notes.json": "{\"notes\":[]}" }, "left_out": [], "masked": 0 });
    fs::write(&file, export.to_string()).unwrap();
    (from, file)
}

#[test]
fn imported_home_starts_with_the_levels() {
    let _on = on_here();
    let (from, file) = exported("export");
    let never_started = home("import-first");
    crate::export::import(&never_started, &file).unwrap();
    assert_eq!(starts(&never_started), [WorkDefault::Levels; 2]);
    for home in [from, never_started] {
        let _ = fs::remove_dir_all(home);
    }
}

#[test]
fn import_keeps_the_settings_that_the_user_saved() {
    let (from, file) = exported("export-saved");
    let saved = home("import-saved");
    let settings = saved.join("settings.json");
    let text = json!({ "features": { DEFAULT_KEY: "order" } }).to_string();
    fs::write(&settings, &text).unwrap();
    crate::export::import(&saved, &file).unwrap();
    assert_eq!(fs::read_to_string(&settings).unwrap(), text);
    for home in [from, saved] {
        let _ = fs::remove_dir_all(home);
    }
}

/// The order is there from the first start. Nothing says that the user did not choose it since, so it stays.
#[test]
fn import_into_an_opened_home_keeps_its_order() {
    let _on = on_here();
    let (from, file) = exported("export-later");
    let started = home("import-later");
    assert_eq!(starts(&started), [WorkDefault::Order; 2]);
    // A home that was only opened: the settings are there, nothing that an import brings.
    for made in fs::read_dir(&started).unwrap().flatten() {
        let path = made.path();
        if path != started.join("settings.json") {
            let _ = fs::remove_file(&path).or_else(|_| fs::remove_dir_all(&path));
        }
    }
    crate::export::import(&started, &file).unwrap();
    assert_eq!(starts(&started), [WorkDefault::Order; 2]);
    for home in [from, started] {
        let _ = fs::remove_dir_all(home);
    }
}
