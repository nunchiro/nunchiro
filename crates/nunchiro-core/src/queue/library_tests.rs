use super::*;
use crate::staffing::pace::BurnOrigin;
use crate::usage::history;
use std::fs;
use std::path::PathBuf;

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ns-qlib-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

#[test]
fn forget_pace_wipes_usage_history_file() {
    let home = temp_home("forget-pace");
    let file = history::path(&home);
    fs::write(&file, r#"{"version":1,"pools":{}}"#).unwrap();
    assert!(file.exists());
    let _ = history::record_sample(
        &home,
        "claude:own",
        1_790_000_000,
        2,
        BurnOrigin::Organic,
        4.0,
        150.0,
        None,
        true,
    );
    let reply = forget_pace(&home).unwrap();
    assert_eq!(reply["forgotten"], true);
    assert!(!file.exists(), "usage-history.json must be deleted");
    let _ = fs::remove_dir_all(&home);
}
