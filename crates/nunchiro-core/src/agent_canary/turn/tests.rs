use super::*;
use crate::agent_canary::{
    Record, check_failed, enter_not_taken, problem, seat_waits, sent, tick, watched,
};

const V: &str = "9.9.9 (Codex)";

fn home(tag: &str) -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!("nunchiro-turn-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    delivery::opt_in(Some(&home));
    home
}
fn record(home: &Path, version: &str) {
    with(home, |kept| {
        let r = Record {
            version: version.into(),
            build: build().into(),
            ..Default::default()
        };
        kept.state.insert("codex".into(), r);
        save(home, &kept.state);
    });
}
/// The core restarts: what it keeps in memory goes, the file stays.
fn restart(home: &Path) {
    super::super::KEPT.lock().unwrap().remove(home);
}

#[test]
fn a_new_version_gets_one_turn_and_none_again_after_a_restart() {
    let home = home("once");
    record(&home, V);
    assert_eq!(claim(&home), Some((AgentKind::Codex, V.to_string())));
    assert_eq!(claim(&home), None, "one turn at a time");
    with(&home, |kept| kept.turns.clear());
    assert_eq!(claim(&home), None, "the same version is not run twice");
    restart(&home);
    assert_eq!(claim(&home), None, "nor after a restart");
    // A new version gets its own turn, once.
    super::super::version_seen(&home, AgentKind::Codex, "9.9.10 (Codex)");
    assert_eq!(
        claim(&home),
        Some((AgentKind::Codex, "9.9.10 (Codex)".to_string()))
    );
    with(&home, |kept| kept.turns.clear());
    assert_eq!(claim(&home), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_turn_that_misses_once_fails_keeps_seats_waiting_and_warns() {
    let (home, kind) = (home("miss"), AgentKind::Codex);
    record(&home, V);
    with(&home, |kept| kept.spawned.insert("codex".into()));
    claim(&home).unwrap();
    started(&home, "codex", "t1");
    assert_eq!(verdict(&home, "codex", LIMIT), None, "going");
    sent(&home, kind, V, "t1", true, 0);
    enter_not_taken(&home, kind, V, "t1");
    assert_eq!(
        verdict(&home, "codex", LIMIT),
        Some(Verdict::Failed(delivery::NO_SUBMIT.into()))
    );
    assert!(check_failed(kind) && seat_waits(kind), "seats keep waiting");
    assert!(problem(&home).unwrap().cause.contains(delivery::NO_SUBMIT));
    // Another session's single miss is still no failure.
    with(&home, |kept| {
        kept.turns.clear();
        kept.state.get_mut("codex").unwrap().failed.clear();
    });
    sent(&home, kind, V, "s2", true, 0);
    enter_not_taken(&home, kind, V, "s2");
    assert!(!check_failed(kind));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_canary_turn_takes_the_delivery_watch_from_a_session_that_holds_it() {
    let (home, kind) = (home("takes"), AgentKind::Codex);
    record(&home, V);
    with(&home, |kept| kept.spawned.insert("codex".into()));
    sent(&home, kind, V, "s1", true, 0);
    claim(&home).unwrap();
    started(&home, "codex", "t1");
    sent(&home, kind, V, "t1", true, 0);
    assert_eq!(
        watched(&home, kind).as_deref(),
        Some("t1"),
        "the canary's own turn is watched at once"
    );
    tick(&home, kind, Some(V), "t1", true, false, 1);
    assert!(with(&home, |kept| delivery::checked(&kept.state["codex"])));
    assert!(!seat_waits(kind));
    assert_eq!(verdict(&home, "codex", LIMIT), Some(Verdict::Ok));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_builder_on_a_long_turn_does_not_keep_the_canary_turn_from_passing() {
    let (home, kind) = (home("busy"), AgentKind::Codex);
    record(&home, V);
    with(&home, |kept| kept.spawned.insert("codex".into()));
    // A builder's long turn holds the watch: it works on, so no miss is counted.
    sent(&home, kind, V, "s1", true, 0);
    tick(&home, kind, Some(V), "s1", true, true, 0);
    claim(&home).unwrap();
    started(&home, "codex", "t1");
    sent(&home, kind, V, "t1", true, 0);
    assert_eq!(
        watched(&home, kind).as_deref(),
        Some("t1"),
        "the canary's own turn takes the watch from the busy builder"
    );
    tick(&home, kind, Some(V), "t1", true, false, 1);
    // The check is over: the 10-minute overdue rule has nothing left to stamp, and no session is watched any more.
    assert!(!with(&home, |kept| kept.waited.contains_key("codex")));
    assert!(watched(&home, kind).is_none(), "nothing left to watch");
    assert!(!check_failed(kind) && !seat_waits(kind));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_turn_ends_on_a_seen_delivery_or_its_limit() {
    let home = home("verdict");
    record(&home, V);
    claim(&home).unwrap();
    // A failure another session left on the record is not this turn's.
    with(&home, |kept| {
        let r = kept.state.get_mut("codex").unwrap();
        r.failed.push(delivery::NO_LANDED.into());
    });
    assert_eq!(verdict(&home, "codex", LIMIT), None);
    assert_eq!(
        verdict(&home, "codex", Duration::ZERO),
        Some(Verdict::NoAnswer)
    );
    with(&home, |kept| {
        let r = kept.state.get_mut("codex").unwrap();
        (r.landed, r.submitted, r.turn_end) = (true, true, true);
    });
    assert_eq!(verdict(&home, "codex", LIMIT), Some(Verdict::Ok));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_test_core_runs_no_turn() {
    let home = home("off");
    record(&home, V);
    delivery::opt_in(None);
    assert_eq!(claim(&home), None);
    // Outside unit tests: cargo's NUNCHIRO_KEYCHAIN, or a home in the temp folder, is a test core.
    assert!(std::env::var_os("NUNCHIRO_KEYCHAIN").is_some());
    assert!(crate::start_secrets::temp_home(&home));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn only_the_canarys_own_folders_are_turn_folders() {
    let home = home("folders");
    let own = home.join("canary").join("turn-claude-1");
    let other = home.join("canary").join("claude-1");
    for d in [&own, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    assert!(turn_folder(&home, &own));
    assert!(!turn_folder(&home, &other) && !turn_folder(&home, &home));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_gone_turn_folder_is_still_one_and_dot_dot_is_not() {
    let home = home("gone");
    let gone = home.join("canary").join("turn-codex-gone");
    assert!(
        turn_folder(&home, &gone),
        "lexical: the folder need not exist"
    );
    assert!(!turn_folder(
        &home,
        &home.join("canary").join("turn-x").join("..").join("turn-y")
    ));
    assert!(!turn_folder(&home, &home.join("canary/../canary/turn-z")));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn two_installs_alternating_versions_run_one_turn_each() {
    let home = home("abab");
    let (a, b) = ("9.9.1 (Codex)", "9.9.2 (Codex)");
    let mut turns = 0;
    for v in [a, b, a, b] {
        super::super::version_seen(&home, AgentKind::Codex, v);
        if claim(&home).is_some() {
            turns += 1;
        }
        with(&home, |kept| kept.turns.clear());
    }
    assert_eq!(turns, 2, "A, B, A, B: one turn per version");
    let _ = std::fs::remove_dir_all(&home);
}
