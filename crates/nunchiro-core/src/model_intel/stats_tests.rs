use super::*;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
fn silence_maps_to_unknown_and_ai_judge_is_rejected_as_owner_preference() {
    assert_eq!(OwnerOutcome::from_signal(None, None), OwnerOutcome::Unknown);
    assert_eq!(
        OwnerOutcome::from_signal(Some(""), None),
        OwnerOutcome::Unknown
    );
    assert_eq!(
        OwnerOutcome::from_signal(Some("silence"), None),
        OwnerOutcome::Unknown
    );
    assert_eq!(
        OwnerOutcome::from_signal(Some("kept_after_edits"), Some(85)),
        OwnerOutcome::KeptAfterEdits { kept_pct: Some(85) }
    );

    let tmp = tempfile::tempdir().unwrap();
    let err = record_outcome(
        tmp.path(),
        "acme/model-x",
        "writing",
        "standard",
        PreferenceOrigin::AiJudge,
        OwnerOutcome::Kept,
    )
    .unwrap_err();
    assert!(err.contains("ai_judge"), "{err}");
    assert!(!stats_path(tmp.path()).exists());
}

#[test]
fn stats_store_is_0600_cohort_isolated_no_text_and_supports_blind_picks() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();

    record_outcome(
        home,
        "acme/model-x",
        "writing",
        "standard",
        PreferenceOrigin::OwnerExplicit,
        OwnerOutcome::Kept,
    )
    .unwrap();
    record_outcome(
        home,
        "acme/model-x",
        "code",
        "deep",
        PreferenceOrigin::OwnerExplicit,
        OwnerOutcome::Redone,
    )
    .unwrap();
    let stats = record_blind_pick(home, "acme/model-x", "acme/model-y", "writing").unwrap();

    let path = stats_path(home);
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert_eq!(stats.cohorts.len(), 2, "cohorts must remain isolated");
    assert_eq!(stats.blind_picks.len(), 1);

    let raw = fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("prompt") && !raw.contains("response"));

    // Corrupt file falls back cleanly.
    fs::write(&path, b"not-json").unwrap();
    assert!(load_stats(home).cohorts.is_empty());

    // Symlink is refused.
    fs::remove_file(&path).unwrap();
    let real = home.join("other.json");
    fs::write(&real, raw).unwrap();
    symlink(&real, &path).unwrap();
    assert!(load_stats(home).cohorts.is_empty());
}

#[test]
fn demotion_requires_twelve_explicit_real_samples_and_formats_raw_counts() {
    let mut row = CohortStats {
        model: "acme/model-x".into(),
        cohort: "writing".into(),
        level: "standard".into(),
        kept: 3,
        kept_after_edits: 0,
        redone: 5,
        discarded: 3,
        unknown: 10,
        kept_pct_sum: 0,
        kept_pct_count: 0,
        first_recorded_at_ms: 0,
    };
    // 11 explicit samples (+ 10 unknown ignored) => must NOT suggest demotion.
    assert_eq!(row.explicit_samples(), 11);
    assert!(suggest_demotion(&row).is_none());

    // 12th explicit sample crosses n >= 12 floor.
    row.discarded += 1;
    assert_eq!(row.explicit_samples(), 12);
    let suggestion = suggest_demotion(&row).expect("must suggest demotion at n=12 when <50% kept");
    assert_eq!(suggestion.kept, 3);
    assert_eq!(suggestion.total, 12);
    assert_eq!(suggestion.summary, "3 of 12 kept");
    assert!(!suggestion.summary.contains('%'));

    // Good model formats raw count string without bare percentages.
    let good = CohortStats {
        model: "acme/model-x".into(),
        cohort: "code".into(),
        level: "deep".into(),
        kept: 7,
        kept_after_edits: 2,
        redone: 2,
        discarded: 1,
        unknown: 4,
        kept_pct_sum: 170,
        kept_pct_count: 2,
        first_recorded_at_ms: 0,
    };
    assert_eq!(good.format_raw_counts(), "9 of 12 kept");
    assert!(suggest_demotion(&good).is_none());
}

#[test]
fn external_tie_break_weight_holds_until_twelve_then_decays_linearly_over_ninety_days() {
    assert!((external_tie_break_weight(60.0, 0) - 1.0).abs() < 1e-9);
    assert!((external_tie_break_weight(89.0, 11) - 1.0).abs() < 1e-9);
    assert!((external_tie_break_weight(0.0, 12) - 1.0).abs() < 1e-9);
    assert!((external_tie_break_weight(45.0, 12) - 0.5).abs() < 1e-9);
    assert!((external_tie_break_weight(90.0, 12) - 0.0).abs() < 1e-9);
    assert!((external_tie_break_weight(180.0, 25) - 0.0).abs() < 1e-9);
    assert!((external_tie_break_weight(-10.0, 20) - 1.0).abs() < 1e-9);
    assert!((external_tie_break_weight(f64::NAN, 20) - 1.0).abs() < 1e-9);
    assert!((external_tie_break_weight(f64::INFINITY, 20) - 0.0).abs() < 1e-9);
    assert!((external_tie_break_weight(f64::NEG_INFINITY, 20) - 1.0).abs() < 1e-9);
}
