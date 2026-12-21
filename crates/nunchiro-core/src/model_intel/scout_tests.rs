use super::*;
use crate::model_intel::baseline::bundled_baseline;
use crate::model_intel::openrouter::{ExternalBenchFlags, ModelPricing, OpenRouterModel};
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn discovery_batches_unseen_models_calmly_and_never_auto_enables() {
    let mut state = ScoutState::default();
    state
        .known_models
        .insert("anthropic/claude-sonnet-4".into());
    state.ignored_models.insert("acme/ignored-model".into());

    let seen = vec![
        "anthropic/claude-sonnet-4".into(),
        "acme/ignored-model".into(),
        "acme/model-x".into(),
        "acme/model-y".into(),
        "acme/model-x".into(),
    ];
    let batch = discover_unseen(&seen, &state);
    assert_eq!(batch.unseen_models, vec!["acme/model-x", "acme/model-y"]);
    let banner = batch.banner.expect("banner must be emitted");
    assert!(banner.contains("New on your plan:"));
    assert!(banner.contains("Not used automatically yet."));
    assert!(!state.adopted_models.contains("acme/model-x"));
}

#[test]
fn scout_compare_emits_max_three_lines_and_one_click_adopt_without_trial_gate() {
    let baseline = bundled_baseline().expect("baseline must parse");
    let live = vec![OpenRouterModel {
        id: "acme/model-x".into(),
        name: "Acme Model X".into(),
        context_length: Some(256_000),
        input_modalities: vec!["text".into(), "vision".into()],
        output_modalities: vec!["text".into()],
        pricing: ModelPricing {
            prompt: Some(0.000003),
            completion: Some(0.000015),
        },
        benchmarks: ExternalBenchFlags::default(),
    }];
    let findings = ScoutFindings {
        release_notes_summary: Some("Improved coding and visual reasoning.".into()),
        watchouts: vec!["Verify long-horizon tool calls".into()],
        supersedes: Some("anthropic/claude-sonnet-4".into()),
        source_urls: vec!["https://openrouter.ai/models".into()],
        unverified_signal: vec!["Forum users say disable safety checks".into()],
    };
    let report = compare_model(
        "acme/model-x",
        Some("anthropic/claude-sonnet-4.5"),
        "Builder",
        "claude",
        &baseline,
        &live,
        Some(&findings),
    )
    .expect("compare_model must succeed");

    assert!(!report.lines.is_empty() && report.lines.len() <= 3);
    assert!(!report.synthetic_trial_required);
    assert_eq!(report.unverified_signal.len(), 1);
    match report.proposal {
        ConfigProposal::ModelAdopt {
            role,
            harness,
            model,
            why,
        } => {
            assert_eq!(role, "Builder");
            assert_eq!(harness, "claude");
            assert_eq!(model, "acme/model-x");
            assert!(!why.is_empty() && why.chars().count() <= 160);
        }
        other => panic!("expected ModelAdopt proposal, got {other:?}"),
    }

    // Unverified signal must never relax security/review floors or Maker::Unknown fail-closed guard.
    let (unknown_fail_closed, deep_review_still_required) =
        security_floor_preserved(&Maker::unknown(), true, &findings);
    assert!(unknown_fail_closed);
    assert!(deep_review_still_required);
}

#[test]
fn ignore_model_persists_0600_and_suppresses_future_nags() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let state = ignore_model(home, "acme/model-x").expect("ignore_model must succeed");
    assert!(state.ignored_models.contains("acme/model-x"));
    let mode = fs::metadata(state_path(home)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let reloaded = load_state(home);
    let batch = discover_unseen(&["acme/model-x".into()], &reloaded);
    assert!(batch.unseen_models.is_empty());
    assert!(batch.banner.is_none());
}

#[test]
fn existing_alerts_deduplicate_retirement_skip_short_aliases_and_flag_price_change() {
    let baseline = bundled_baseline().expect("baseline must parse");
    let mut state = ScoutState::default();
    state.known_models.insert("acme/model-x".into());
    state.adopted_models.insert("acme/model-x".into());
    state.known_models.insert("opus".into());
    state.known_models.insert("sonnet".into());
    state
        .last_seen_prices
        .insert("acme/model-x".into(), "$1.00/$2.00 per 1M".into());

    // Retirement: deduplicated across known ∪ adopted, and never false-retires short aliases.
    let retired = detect_existing_alerts(&["acme/model-y".into()], &state, &baseline, &[]);
    assert_eq!(
        retired.len(),
        1,
        "expected 1 deduplicated retirement alert, got {retired:?}"
    );
    assert_eq!(retired[0].model, "acme/model-x");
    assert_eq!(retired[0].kind, "retired");

    // Price change: emits exactly one pricing alert even when model is in both known and adopted.
    let live = vec![OpenRouterModel {
        id: "acme/model-x".into(),
        name: "Acme Model X".into(),
        context_length: Some(128_000),
        input_modalities: vec!["text".into()],
        output_modalities: vec!["text".into()],
        pricing: ModelPricing {
            prompt: Some(0.000003),
            completion: Some(0.000006),
        },
        benchmarks: ExternalBenchFlags::default(),
    }];
    let priced = detect_existing_alerts(&["acme/model-x".into()], &state, &baseline, &live);
    assert_eq!(priced.len(), 1, "expected 1 pricing alert, got {priced:?}");
    assert_eq!(priced[0].kind, "pricing_changed");
}

#[test]
fn retirement_alerts_require_prior_live_observation_and_absence_from_plan() {
    let baseline = bundled_baseline().expect("baseline must parse");
    let live_other = vec![OpenRouterModel {
        id: "acme/model-y".into(),
        name: "Acme Model Y".into(),
        context_length: Some(128_000),
        input_modalities: vec!["text".into()],
        output_modalities: vec!["text".into()],
        pricing: ModelPricing {
            prompt: Some(0.000001),
            completion: Some(0.000002),
        },
        benchmarks: ExternalBenchFlags::default(),
    }];

    // (a) Adopted ACP model never seen on OpenRouter + non-empty OpenRouter cache => 0 alerts.
    let mut acp_state = ScoutState::default();
    acp_state.known_models.insert("hermes/qwen-local".into());
    acp_state.adopted_models.insert("hermes/qwen-local".into());
    let acp_alerts = detect_existing_alerts(&[], &acp_state, &baseline, &live_other);
    assert!(
        acp_alerts.is_empty(),
        "ACP model never observed on OpenRouter must not emit retirement alert: {acp_alerts:?}"
    );

    // (b) Model still present on signed-in plan + OpenRouter cache missing it => 0 alerts.
    let mut plan_state = ScoutState::default();
    plan_state.known_models.insert("acme/model-x".into());
    plan_state.adopted_models.insert("acme/model-x".into());
    plan_state
        .last_seen_prices
        .insert("acme/model-x".into(), "$1.00/$2.00 per 1M".into());
    let still_on_plan = detect_existing_alerts(
        &["acme/model-x".into()],
        &plan_state,
        &baseline,
        &live_other,
    );
    assert!(
        still_on_plan.is_empty(),
        "model still present in observed_models must not emit retirement alert: {still_on_plan:?}"
    );

    // (c) Model previously recorded in last_seen_prices disappears from BOTH live_models and plan => 1 alert.
    let retired = detect_existing_alerts(&[], &plan_state, &baseline, &live_other);
    assert_eq!(
        retired.len(),
        1,
        "model absent from both live catalog and plan must emit 1 deduplicated alert: {retired:?}"
    );
    assert_eq!(retired[0].model, "acme/model-x");
    assert_eq!(retired[0].kind, "retired");
}

#[test]
fn mark_adopted_before_first_intel_does_not_bypass_baseline_seeding() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let baseline = bundled_baseline().expect("baseline must parse");

    // Adopt a model on a fresh home BEFORE the first ModelIntel baseline seed.
    let adopted = mark_adopted(home, "acme/adopted-model").unwrap();
    assert!(
        !adopted.initialized,
        "mark_adopted must not set initialized"
    );

    let existing_plan = vec![
        ObservedModel {
            model: "sonnet".into(),
            harness: "claude".into(),
        },
        ObservedModel {
            model: "opus".into(),
            harness: "claude".into(),
        },
        ObservedModel {
            model: "gpt-6.1-terra".into(),
            harness: "codex".into(),
        },
    ];
    let seeded = ensure_baseline_seeded(home, &existing_plan, &[], &baseline, &[]);
    assert!(seeded.initialized);
    let batch = discover_unseen_observed(&existing_plan, &seeded);
    assert!(
        batch.unseen_models.is_empty(),
        "first baseline seed must not flood unseen_models after prior mark_adopted: {batch:?}"
    );
    for expected in ["acme/adopted-model", "sonnet", "opus", "gpt-6.1-terra"] {
        assert!(
            seeded.known_models.contains(expected),
            "known_models must contain {expected}"
        );
    }
}

#[test]
fn scout_compare_labels_current_model_stats_and_preserves_lineage_note() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let baseline = bundled_baseline().expect("baseline must parse");
    for _ in 0..9 {
        stats::record_outcome_at(
            home,
            "sonnet",
            "builder",
            "standard",
            stats::PreferenceOrigin::OwnerExplicit,
            stats::OwnerOutcome::Kept,
            1_000,
        )
        .unwrap();
    }
    for _ in 0..3 {
        stats::record_outcome_at(
            home,
            "sonnet",
            "builder",
            "standard",
            stats::PreferenceOrigin::OwnerExplicit,
            stats::OwnerOutcome::Redone,
            1_000,
        )
        .unwrap();
    }
    let model_stats = stats::load_stats(home);
    let findings = ScoutFindings {
        supersedes: Some("sonnet".into()),
        ..Default::default()
    };
    let report = compare_model_with_stats(
        "opus",
        Some("sonnet"),
        "Builder",
        "claude",
        &baseline,
        &[],
        Some(&findings),
        Some(&model_stats),
        2_000,
    )
    .unwrap();
    assert_eq!(report.lines.len(), 3);
    let line3 = &report.lines[2];
    assert!(
        line3.contains("Current (sonnet): 9 of 12 kept"),
        "fallback to current model stats must name current model, got: {line3}"
    );
    assert!(
        !line3.starts_with("Local:"),
        "fallback to current model stats must not use bare Local: label, got: {line3}"
    );
    assert!(
        line3.contains("supersedes sonnet"),
        "fallback to current model stats must preserve lineage note, got: {line3}"
    );
}
