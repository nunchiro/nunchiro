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

#[test]
fn model_adopt_propose_and_apply_updates_role_without_relaxing_review_rules() {
    let home = temp_home("model-adopt");
    let card = propose(
        &json!({}),
        &home,
        ConfigProposal::ModelAdopt {
            role: "Reviewer".into(),
            harness: "openrouter".into(),
            model: "acme/model-x".into(),
            why: "Adopt new model for review seat".into(),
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
    assert_eq!(adopt.model, "acme/model-x");

    // Wrong hash fails closed with config_changed.
    assert_eq!(
        apply_model_adopt(&home, &adopt, &expected, "wrong").unwrap_err(),
        "config_changed"
    );

    // Valid owner approval updates only model/harness while keeping read-only verdict intact.
    apply_model_adopt(&home, &adopt, &expected, &expected).unwrap();
    let reviewer = Roles::open(&home).get("reviewer").unwrap();
    assert_eq!(reviewer.model.as_deref(), Some("acme/model-x"));
    assert_eq!(reviewer.kind, AgentKind::Acp);
    assert_eq!(reviewer.agent.as_deref(), Some("openrouter"));
    assert!(!reviewer.writes, "review role must remain read-only");
    assert!(reviewer.verdict, "review role must keep verdict flag");

    // Stale expected hash after role change fails with config_changed.
    assert_eq!(
        apply_model_adopt(&home, &adopt, &expected, &expected).unwrap_err(),
        "config_changed"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn model_intel_scout_ignore_and_outcome_round_trip_offline() {
    let home = temp_home("model-intel");
    let intel = model_intel(&home, &["acme/model-x".into()]).unwrap();
    assert_eq!(intel["discovery"]["unseen_models"], json!(["acme/model-x"]));
    assert!(
        intel["discovery"]["banner"]
            .as_str()
            .unwrap()
            .contains("Not used automatically yet.")
    );

    // Offline scout (refresh: false) makes zero network calls and emits max-3-line comparison.
    let scout_res = model_scout(&home, "acme/model-x", false).unwrap();
    let lines = scout_res["report"]["lines"].as_array().unwrap();
    assert!(!lines.is_empty() && lines.len() <= 3);
    assert_eq!(scout_res["report"]["synthetic_trial_required"], false);
    assert_eq!(scout_res["report"]["proposal"]["key"], "roles.model");

    // Ignore removes model from future discovery banners.
    let ignored = model_ignore(&home, "acme/model-x").unwrap();
    assert_eq!(ignored["ignored"], "acme/model-x");
    let after_ignore = model_intel(&home, &["acme/model-x".into()]).unwrap();
    assert_eq!(after_ignore["discovery"]["unseen_models"], json!([]));

    // Outcome records raw counts; silence maps to Unknown.
    let out = model_outcome(&home, "acme/model-x", "writing", "standard", "kept", None).unwrap();
    assert_eq!(out["raw_counts"], "1 of 1 kept");
    assert!(out["demotion"].is_null());
    let _ = fs::remove_dir_all(&home);
}
