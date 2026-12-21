use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ns-history-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

#[test]
fn usage_history_round_trip_mode_0600_and_forget() {
    let home = temp_home("round-trip");
    let updated = record_sample(
        &home,
        "claude:own",
        1_790_000_000,
        4,
        BurnOrigin::Organic,
        5.5,
        140.0,
        Some("pro"),
    )
    .unwrap();
    assert_eq!(updated.pools["claude:own"].weeks.len(), 1);

    let file = path(&home);
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let loaded = load(&home);
    assert_eq!(loaded.pools["claude:own"].weeks.len(), 1);
    assert!((loaded.pools["claude:own"].weeks[0].buckets[4].organic_pts() - 5.5).abs() < 1e-9);

    forget(&home).unwrap();
    assert!(!file.exists());
    assert!(load(&home).pools.is_empty());
    // Idempotent when already missing.
    forget(&home).unwrap();
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn usage_history_corrupt_or_oversized_falls_back_cleanly() {
    let home = temp_home("corrupt");
    let file = path(&home);
    fs::write(&file, b"{not valid json").unwrap();
    assert!(load(&home).pools.is_empty());

    // Oversized file (> 512 KiB) falls back cleanly.
    fs::write(&file, vec![b' '; 600 * 1024]).unwrap();
    assert!(load(&home).pools.is_empty());

    let _ = fs::remove_dir_all(&home);
}
