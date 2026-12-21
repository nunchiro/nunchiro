use super::*;
use serde_json::json;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
fn openrouter_parser_extracts_metadata_and_tolerates_schema_drift() {
    let payload = json!({
        "data": [
            {
                "id": "acme/model-x",
                "name": "Acme Model X",
                "context_length": 200000,
                "architecture": {
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["text"],
                    "future_field": true
                },
                "pricing": {
                    "prompt": "0.000003",
                    "completion": "0.000015",
                    "image": "0"
                },
                "artificial_analysis": {
                    "coding_tier": "top",
                    "speed_tps": 92
                },
                "design_arena": {
                    "uicomponent": { "rank": 2 },
                    "svg": { "rank": 4 },
                    "codetovideo": { "rank": 1 },
                    "blender3d": { "rank": 5 }
                },
                "unknown_root_field": [1, 2, 3]
            },
            {
                "id": "",
                "name": "Bad Empty Id"
            },
            "not-an-object",
            {
                "id": "acme/model-minimal",
                "pricing": { "prompt": "NaN", "completion": "-1" }
            }
        ]
    });
    let bytes = serde_json::to_vec(&payload).unwrap();
    let models = parse_models_response(&bytes).expect("valid payload must parse");
    assert_eq!(models.len(), 2);
    let first = &models[0];
    assert_eq!(first.id, "acme/model-x");
    assert_eq!(first.name, "Acme Model X");
    assert_eq!(first.context_length, Some(200_000));
    assert_eq!(first.input_modalities, vec!["text", "image"]);
    assert_eq!(first.output_modalities, vec!["text"]);
    assert!((first.pricing.prompt.unwrap() - 0.000003).abs() < 1e-12);
    assert!((first.pricing.completion.unwrap() - 0.000015).abs() < 1e-12);
    assert!(first.benchmarks.has_artificial_analysis);
    assert!(first.benchmarks.has_design_arena);

    let second = &models[1];
    assert_eq!(second.id, "acme/model-minimal");
    assert_eq!(second.pricing.prompt, None);
    assert_eq!(second.pricing.completion, None);
}

#[test]
fn openrouter_parser_rejects_oversized_and_malformed_payloads() {
    let huge = vec![b' '; RESPONSE_CAP_BYTES + 1];
    assert!(parse_models_response(&huge).is_err());
    assert!(parse_models_response(b"{not json").is_err());
    assert!(parse_models_response(br#"{"wrong":[]}"#).is_err());
}

#[test]
fn openrouter_cache_is_0600_refuses_symlinks_and_recovers_from_corruption() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let cache = OpenRouterCache {
        version: CACHE_VERSION,
        fetched_at_ms: 1_790_000_000_000,
        models: vec![OpenRouterModel {
            id: "acme/model-x".into(),
            name: "Acme Model X".into(),
            context_length: Some(128_000),
            input_modalities: vec!["text".into()],
            output_modalities: vec!["text".into()],
            pricing: ModelPricing {
                prompt: Some(0.000001),
                completion: Some(0.000005),
            },
            benchmarks: ExternalBenchFlags::default(),
        }],
    };
    save_cache(home, &cache).expect("save_cache must succeed");
    let path = cache_path(home);
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let loaded = load_cache(home);
    assert_eq!(loaded, cache);

    // Corrupt file falls back cleanly to empty cache.
    fs::write(&path, b"{corrupt").unwrap();
    assert!(load_cache(home).models.is_empty());

    // Symlink is refused.
    fs::remove_file(&path).unwrap();
    let target = home.join("real.json");
    fs::write(&target, serde_json::to_vec(&cache).unwrap()).unwrap();
    symlink(&target, &path).unwrap();
    assert!(load_cache(home).models.is_empty());
}

#[test]
fn openrouter_fetcher_uses_pinned_url_with_zero_auth_header_and_no_redirects() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let args_log = tmp.path().join("argv.txt");
    let stub = tmp.path().join("fake-curl.sh");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\nprintf '{{\"data\":[{{\"id\":\"acme/model-x\",\"name\":\"Acme Model X\",\"context_length\":128000}}]}}'\nprintf '\\nstatus=200\\n' >&2\n",
        args_log.display()
    );
    fs::write(&stub, script).unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

    let client = crate::themes_online::Client::new(OPENROUTER_ORIGIN, Duration::from_secs(5))
        .unwrap()
        .with_program(stub);
    let models = fetch_live_models_with_client(&client).expect("stub fetch must succeed");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "acme/model-x");

    let argv = fs::read_to_string(&args_log).unwrap();
    assert!(argv.contains("https://openrouter.ai/api/v1/models"));
    assert!(argv.contains("--max-redirs\n0\n"));
    assert!(!argv.to_ascii_lowercase().contains("authorization"));
    assert!(!argv.contains("-H\n@-"));
}

#[test]
fn openrouter_http_error_says_openrouter_and_cache_stores_no_raw_scores() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let stub = tmp.path().join("fake-curl-503.sh");
    fs::write(&stub, "#!/bin/sh\nprintf '\\nstatus=503\\n' >&2\nexit 22\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

    let client = crate::themes_online::Client::new(OPENROUTER_ORIGIN, Duration::from_secs(5))
        .unwrap()
        .with_program(stub);
    let err = fetch_live_models_with_client(&client).unwrap_err();
    assert_eq!(err, "OpenRouter model list answered HTTP 503");

    let payload = json!({
        "data": [{
            "id": "acme/model-x",
            "name": "Acme Model X",
            "context_length": 200000,
            "architecture": { "input_modalities": ["text"], "output_modalities": ["text"] },
            "pricing": { "prompt": "0.000003", "completion": "0.000015" },
            "artificial_analysis": { "coding_tier": "top", "speed_tps": 92 },
            "design_arena": { "uicomponent": { "rank": 2 } }
        }]
    });
    let models = parse_models_response(&serde_json::to_vec(&payload).unwrap()).unwrap();
    let stored = serde_json::to_string(&models[0]).unwrap();
    assert!(
        !stored.contains("speed_tps") && !stored.contains("rank") && !stored.contains("92"),
        "cache must not store raw third-party benchmark scores: {stored}"
    );
}
