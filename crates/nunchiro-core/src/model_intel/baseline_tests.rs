use super::*;

#[test]
fn bundled_models_toml_parses_with_valid_coarse_tiers_and_public_urls() {
    let catalog = bundled_baseline().expect("bundled models.toml must parse");
    assert_eq!(catalog.version, 1);
    assert!(
        catalog.models.len() >= 6,
        "baseline must cover major released model families"
    );
    let source_urls: Vec<&str> = catalog.sources.iter().map(|s| s.url.as_str()).collect();
    assert!(source_urls.contains(&"https://artificialanalysis.ai/"));
    assert!(source_urls.contains(&"https://arena.ai/leaderboard/agent"));
    assert!(source_urls.contains(&"https://openrouter.ai/models"));
    for model in &catalog.models {
        assert!(!model.id.is_empty());
        assert!(!model.family.is_empty());
        assert!(!model.input_modalities.is_empty());
        assert!(!model.output_modalities.is_empty());
        assert!(model.source_urls.iter().all(|u| u.starts_with("https://")));
    }
    assert!(catalog.find("claude-sonnet-4.5").is_some());
    assert!(catalog.find("anthropic/claude-sonnet-4.5").is_some());
    // A short name means the newest version of its model, not the one that this list rates.
    for short in ["opus", "sonnet", "haiku"] {
        assert!(catalog.find(short).is_none(), "{short}");
    }
    assert_eq!(
        catalog.find("google/veo-2").map(|m| m.seat_kind),
        Some(SeatKind::MediaGenerator)
    );
}

#[test]
fn bundled_models_toml_contains_no_raw_copyrighted_score_tables() {
    assert!(
        !contains_raw_score_table(BUNDLED_TOML),
        "models.toml must never embed raw third-party benchmark score tables"
    );
    let bad_fixture = r#"
version = 1
[[models]]
id = "acme/model-x"
family = "acme"
elo_score = 1420
arena_score = 1398
"#;
    assert!(contains_raw_score_table(bad_fixture));
}
