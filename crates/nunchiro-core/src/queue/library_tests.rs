use super::*;
use crate::model_intel::openrouter::{
    ExternalBenchFlags, ModelPricing, OpenRouterCache, OpenRouterModel,
};
use crate::model_intel::scout::ObservedModel;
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

fn obs(model: &str, harness: &str) -> ObservedModel {
    ObservedModel {
        model: model.into(),
        harness: harness.into(),
    }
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

#[test]
fn model_adopt_propose_and_apply_updates_role_without_relaxing_review_rules() {
    let home = temp_home("model-adopt");
    // Give Reviewer an effort only valid on Codex (`ultra`), then switch harnesses and verify cleanup.
    let mut reviewer_seed = Roles::open(&home).get("reviewer").unwrap();
    reviewer_seed.kind = AgentKind::Codex;
    reviewer_seed.model = Some("gpt-6.1-terra".into());
    reviewer_seed.effort = Some("ultra".into());
    Roles::open(&home).save(reviewer_seed).unwrap();

    let card = propose(
        &json!({}),
        &home,
        ConfigProposal::ModelAdopt {
            role: "Reviewer".into(),
            harness: "claude".into(),
            model: "sonnet".into(),
            why: "Adopt Sonnet for review seat".into(),
        },
    )
    .expect("ModelAdopt proposal must succeed");

    let OwnerAsk::ConfigChange {
        expected,
        model_adopt: Some(adopt),
        ..
    } = card
    else {
        panic!("expected ConfigChange with model_adopt");
    };
    assert_eq!(adopt.role, "Reviewer");
    assert_eq!(adopt.harness, "claude");
    assert_eq!(adopt.model, "sonnet");

    // Wrong hash fails closed with config_changed.
    assert_eq!(
        apply_model_adopt(&home, &adopt, &expected, "wrong").unwrap_err(),
        "config_changed"
    );

    // Valid owner approval updates model/harness, clears incompatible effort, and keeps read-only verdict intact.
    apply_model_adopt(&home, &adopt, &expected, &expected).unwrap();
    let reviewer = Roles::open(&home).get("reviewer").unwrap();
    assert_eq!(reviewer.model.as_deref(), Some("sonnet"));
    assert_eq!(reviewer.kind, AgentKind::Claude);
    assert_eq!(reviewer.agent, None);
    assert_eq!(
        reviewer.effort, None,
        "incompatible effort must be cleared on harness switch"
    );
    assert!(!reviewer.writes, "review role must remain read-only");
    assert!(reviewer.verdict, "review role must keep verdict flag");

    // Stale expected hash after role change fails with config_changed.
    assert_eq!(
        apply_model_adopt(&home, &adopt, &expected, &expected).unwrap_err(),
        "config_changed"
    );

    // Configured ACP agent in agents.toml is accepted while unconfigured ACP or service is rejected.
    fs::write(
        home.join("agents.toml"),
        "[[agent]]\nname = \"hermes\"\ncommand = \"/usr/local/bin/hermes\"\nargs = [\"acp\"]\n",
    )
    .unwrap();
    let acp_card = propose(
        &json!({}),
        &home,
        ConfigProposal::ModelAdopt {
            role: "Builder".into(),
            harness: "acp:hermes".into(),
            model: "anthropic/claude-sonnet-4.5".into(),
            why: "Adopt model via configured Hermes ACP agent".into(),
        },
    )
    .expect("configured non-service ACP harness must succeed");
    let OwnerAsk::ConfigChange {
        expected: acp_exp,
        model_adopt: Some(acp_adopt),
        ..
    } = acp_card
    else {
        panic!("expected ConfigChange");
    };
    apply_model_adopt(&home, &acp_adopt, &acp_exp, &acp_exp).unwrap();
    let builder = Roles::open(&home).get("builder").unwrap();
    assert_eq!(builder.kind, AgentKind::Acp);
    assert_eq!(builder.agent.as_deref(), Some("hermes"));
    assert_eq!(
        builder.model.as_deref(),
        Some("anthropic/claude-sonnet-4.5")
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn model_intel_scout_ignore_and_outcome_round_trip_offline() {
    let home = temp_home("model-intel");
    // First run establishes baseline; subsequent newly appearing model is discovered with its harness.
    let seeded = model_intel(&home, &[obs("sonnet", "claude")]).unwrap();
    assert_eq!(seeded["discovery"]["unseen_models"], json!([]));

    let intel = model_intel(&home, &[obs("sonnet", "claude"), obs("opus", "claude")]).unwrap();
    assert_eq!(intel["discovery"]["unseen_models"], json!(["opus"]));
    assert_eq!(
        intel["discovery"]["unseen_entries"],
        json!([{"model": "opus", "harness": "claude"}])
    );
    assert!(
        intel["discovery"]["banner"]
            .as_str()
            .unwrap()
            .contains("Not used automatically yet.")
    );

    // Offline scout (refresh: false) makes zero network calls and emits max-3-line comparison.
    let scout_res = model_scout(&home, "opus", false).unwrap();
    let lines = scout_res["report"]["lines"].as_array().unwrap();
    assert!(!lines.is_empty() && lines.len() <= 3);
    assert_eq!(scout_res["report"]["synthetic_trial_required"], false);
    assert_eq!(scout_res["report"]["proposal"]["key"], "roles.model");
    assert_eq!(scout_res["report"]["proposal"]["harness"], "claude");

    // Ignore removes model from future discovery banners.
    let ignored = model_ignore(&home, "opus").unwrap();
    assert_eq!(ignored["ignored"], "opus");
    let after_ignore =
        model_intel(&home, &[obs("sonnet", "claude"), obs("opus", "claude")]).unwrap();
    assert_eq!(after_ignore["discovery"]["unseen_models"], json!([]));

    // Outcome records raw counts; silence maps to Unknown.
    let out = model_outcome(&home, "opus", "writing", "standard", "kept", None).unwrap();
    assert_eq!(out["raw_counts"], "1 of 1 kept");
    assert!(out["demotion"].is_null());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn model_adopt_rejects_media_generator_openrouter_and_mismatched_harness() {
    let home = temp_home("adopt-guards");
    assert!(
        propose(
            &json!({}),
            &home,
            ConfigProposal::ModelAdopt {
                role: "Builder".into(),
                harness: "openrouter".into(),
                model: "acme/model-x".into(),
                why: "Try unlaunchable openrouter ACP harness".into(),
            },
        )
        .is_err(),
        "openrouter service must never be accepted as an ACP harness"
    );
    assert!(
        propose(
            &json!({}),
            &home,
            ConfigProposal::ModelAdopt {
                role: "Builder".into(),
                harness: "acp:openrouter".into(),
                model: "acme/model-x".into(),
                why: "Try openrouter via acp prefix".into(),
            },
        )
        .is_err(),
        "acp:openrouter must be rejected"
    );
    assert!(
        propose(
            &json!({}),
            &home,
            ConfigProposal::ModelAdopt {
                role: "Builder".into(),
                harness: "claude".into(),
                model: "google/veo-2".into(),
                why: "Try media generator as agent role".into(),
            },
        )
        .is_err(),
        "MediaGenerator model must be rejected"
    );
    assert!(
        propose(
            &json!({}),
            &home,
            ConfigProposal::ModelAdopt {
                role: "Builder".into(),
                harness: "claude".into(),
                model: "gpt-6.1-terra".into(),
                why: "Try Codex model on Claude harness".into(),
            },
        )
        .is_err(),
        "mismatched (claude, gpt-*) must be rejected by roles::check_model"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn first_run_model_intel_seeds_baseline_without_flooding_and_discovers_later_models() {
    let home = temp_home("first-run-seed");
    let first = model_intel(
        &home,
        &[obs("sonnet", "claude"), obs("gpt-6.1-terra", "codex")],
    )
    .unwrap();
    assert_eq!(
        first["discovery"]["unseen_models"],
        json!([]),
        "first run must seed existing plan models without flooding unseen_models"
    );

    let second = model_intel(
        &home,
        &[
            obs("sonnet", "claude"),
            obs("gpt-6.1-terra", "codex"),
            obs("opus", "claude"),
        ],
    )
    .unwrap();
    assert_eq!(
        second["discovery"]["unseen_models"],
        json!(["opus"]),
        "models appearing after baseline seed must be discovered"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn model_scout_surfaces_local_stats_raw_counts_and_tie_break_decay() {
    let home = temp_home("scout-stats");
    let base_ms = super::super::now_ms().saturating_sub(45 * 86_400_000);
    for _ in 0..9 {
        stats::record_outcome_at(
            &home,
            "sonnet",
            "code",
            "standard",
            stats::PreferenceOrigin::OwnerExplicit,
            stats::OwnerOutcome::Kept,
            base_ms,
        )
        .unwrap();
    }
    for _ in 0..3 {
        stats::record_outcome_at(
            &home,
            "sonnet",
            "code",
            "standard",
            stats::PreferenceOrigin::OwnerExplicit,
            stats::OwnerOutcome::Redone,
            base_ms,
        )
        .unwrap();
    }
    let scout_res = model_scout(&home, "sonnet", false).unwrap();
    assert_eq!(scout_res["report"]["local_stats_summary"], "9 of 12 kept");
    let weight = scout_res["report"]["tie_break_weight"]
        .as_f64()
        .expect("scout comparison must expose tie_break_weight from local stats");
    assert!(
        (weight - 0.5).abs() < 0.05,
        "45-day-old n=12 local stats must decay benchmark tie-break weight near 0.5, got {weight}"
    );
    let lines = scout_res["report"]["lines"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|l| l.as_str().unwrap_or("").contains("9 of 12 kept")),
        "local raw counts must be visibly surfaced in scout lines: {lines:?}"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn price_change_after_cache_refresh_produces_single_pricing_alert() {
    let home = temp_home("price-alert");
    let initial_cache = OpenRouterCache {
        version: openrouter::CACHE_VERSION,
        fetched_at_ms: 1_000,
        models: vec![OpenRouterModel {
            id: "acme/model-x".into(),
            name: "Acme Model X".into(),
            context_length: Some(128_000),
            input_modalities: vec!["text".into()],
            output_modalities: vec!["text".into()],
            pricing: ModelPricing {
                prompt: Some(0.000001),
                completion: Some(0.000002),
            },
            benchmarks: ExternalBenchFlags::default(),
        }],
    };
    openrouter::save_cache(&home, &initial_cache).unwrap();

    // First run seeds known model + initial price in model-intel-state.json.
    let first = model_intel(&home, &[obs("acme/model-x", "claude")]).unwrap();
    assert_eq!(first["discovery"]["alerts"], json!([]));

    // Simulate refreshed OpenRouter cache with updated pricing.
    let updated_cache = OpenRouterCache {
        version: openrouter::CACHE_VERSION,
        fetched_at_ms: 2_000,
        models: vec![OpenRouterModel {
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
        }],
    };
    openrouter::save_cache(&home, &updated_cache).unwrap();
    let catalog = baseline::bundled_baseline().unwrap();
    scout::seed_missing_metadata(&home, &catalog, &updated_cache.models).unwrap();

    let second = model_intel(&home, &[obs("acme/model-x", "claude")]).unwrap();
    let alerts = second["discovery"]["alerts"].as_array().unwrap();
    assert_eq!(
        alerts.len(),
        1,
        "expected exactly 1 pricing alert, got {alerts:?}"
    );
    assert_eq!(alerts[0]["kind"], "pricing_changed");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn model_scout_infers_configured_acp_harness_for_non_claude_slug_model() {
    let home = temp_home("scout-acp-harness");
    fs::write(
        home.join("agents.toml"),
        "[[agent]]\nname = \"hermes\"\ncommand = \"/usr/local/bin/hermes\"\nargs = [\"acp\"]\n",
    )
    .unwrap();
    // Builder defaults to Claude, but `hermes/qwen-local` is not a valid Claude model.
    let res = model_scout(&home, "hermes/qwen-local", false).unwrap();
    assert_eq!(
        res["report"]["proposal"]["harness"], "acp:hermes",
        "scout proposal must use configured ACP harness rather than claude fallback"
    );
    let _ = fs::remove_dir_all(&home);
}
