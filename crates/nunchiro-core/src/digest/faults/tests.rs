use super::*;
use std::fs;

#[test]
fn crash_reports_are_counted_once_across_restarts() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path();
    let logs = path.join("logs");
    fs::create_dir(&logs).unwrap();
    let seconds = crate::queue::now_ms() / 1000 - 10;
    for (name, at) in [
        ("app-panic.log.1", seconds),
        ("app-panic.log", seconds + 1),
        ("window-crash.log", seconds + 2),
    ] {
        fs::write(
            logs.join(name),
            format!("--- {at} (unix seconds)\nprivate crash details\n"),
        )
        .unwrap();
    }
    // The normal delivery store already exists. The only interrupted run is the first one.
    crate::record::count(path, true, false, false);
    for interrupted in [true, false] {
        start(path, interrupted);
        let counts = snapshot(path);
        assert_eq!(counts[&Place::Core].count, 1);
        assert_eq!(counts[&Place::App].count, 2);
        assert_eq!(counts[&Place::Window].count, 1);
        assert_eq!(counts[&Place::App].at, (seconds + 1) * 1000);
        let digest = crate::digest::build(
            &[],
            crate::digest::Inputs {
                faults: counts,
                ..Default::default()
            },
            0,
        );
        assert_eq!(digest.counts.wrong, 3);
        assert_eq!(digest.lines.len(), 3);
        assert!(
            !serde_json::to_string(&digest)
                .unwrap()
                .contains("private crash details")
        );
    }
}

#[test]
fn faults_need_no_new_file_and_stay_in_their_own_home() {
    let home = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    start(home.path(), true);
    record(home.path(), Place::Notes, format_args!("note not saved"));
    crate::record::checkpoint_faults(home.path());
    assert_eq!(snapshot(home.path()).len(), 2);
    assert!(snapshot(other.path()).is_empty());
    assert!(!home.path().join(crate::record::FILE).exists());
}
