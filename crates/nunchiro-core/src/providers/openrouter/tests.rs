use super::*;
use nunchiro_wire::OpenrouterAuthPhase;
use std::collections::BTreeMap;

#[test]
fn pkce_callback_rejects_mismatched_state_and_never_logs_key() {
    let fake_key = "sk-or-v1-supersecret0123456789abcdef";
    let wrong = verify_pkce_callback_for_test(
        "expected-state-token",
        Some("wrong-state-token"),
        Some("auth-code-123"),
        false,
        fake_key,
    );
    assert!(!wrong.accepted, "mismatched state must be rejected");
    assert_eq!(wrong.status_code, 400);
    let err = wrong.error.as_deref().unwrap_or("");
    assert!(!err.is_empty(), "must provide an error reason");
    assert!(!err.contains(fake_key), "error must never leak key");
    assert!(
        !format!("{wrong:?}").contains(fake_key),
        "debug output must never leak key"
    );

    let missing = verify_pkce_callback_for_test(
        "expected-state-token",
        None,
        Some("auth-code-123"),
        false,
        fake_key,
    );
    assert!(!missing.accepted, "missing state must be rejected");
    assert_eq!(missing.status_code, 400);

    let dup = verify_pkce_callback_for_test(
        "expected-state-token",
        Some("expected-state-token"),
        Some("auth-code-123"),
        true,
        fake_key,
    );
    assert!(!dup.accepted, "duplicate callback must be rejected");
    assert_eq!(dup.status_code, 409);
}

#[test]
fn claude_skin_strips_inherited_anthropic_tokens_and_uses_api_key_helper() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-claude-skin-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let exe = PathBuf::from("/usr/local/bin/nunchiro");
    let inherited = BTreeMap::from([
        ("ANTHROPIC_AUTH_TOKEN".into(), "leaked-oauth-token".into()),
        ("ANTHROPIC_API_KEY".into(), "leaked-api-key".into()),
        ("PATH".into(), "/usr/bin:/bin".into()),
    ]);
    let seat = prepare_claude_skin_seat(&home, &exe, &inherited, None).unwrap();
    assert_eq!(seat.config_dir, home.join("providers/openrouter/claude"));
    assert!(seat.config_dir.is_dir());
    assert!(
        !seat.env.contains_key("ANTHROPIC_AUTH_TOKEN"),
        "inherited ANTHROPIC_AUTH_TOKEN must be stripped"
    );
    assert!(
        !seat.env.contains_key("ANTHROPIC_API_KEY"),
        "inherited ANTHROPIC_API_KEY must be stripped"
    );
    assert!(seat.strip_env.iter().any(|k| k == "ANTHROPIC_AUTH_TOKEN"));
    assert!(seat.strip_env.iter().any(|k| k == "ANTHROPIC_API_KEY"));
    assert_eq!(
        seat.settings["env"]["ANTHROPIC_BASE_URL"].as_str(),
        Some("https://openrouter.ai/api")
    );
    let helper = seat.settings["apiKeyHelper"]
        .as_str()
        .expect("apiKeyHelper must be set whenever ANTHROPIC_BASE_URL is set");
    assert!(helper.contains("provider key openrouter"), "{helper}");
    assert!(
        !helper.contains("sk-or-"),
        "apiKeyHelper must never embed a raw key"
    );
    let fast = seat.settings["env"]["ANTHROPIC_SMALL_FAST_MODEL"]
        .as_str()
        .expect("small/fast model override must be set");
    assert!(
        is_valid_model_slug(fast),
        "fast model must be a valid slug: {fast}"
    );
    assert!(
        fast.contains('/'),
        "fast model must be a vendor-qualified OpenRouter slug: {fast}"
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn codex_openrouter_seat_has_no_auth_json_and_uses_responses_wire_api() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-codex-seat-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    // Plant a stray auth.json to verify the builder removes/never leaves one.
    let codex_dir = home.join("providers/openrouter/codex");
    std::fs::create_dir_all(&codex_dir).unwrap();
    std::fs::write(codex_dir.join("auth.json"), "{\"tokens\":{}}").unwrap();

    let seat = prepare_codex_openrouter_seat(&home).unwrap();
    assert_eq!(seat.codex_home, codex_dir);
    assert!(
        !seat.codex_home.join("auth.json").exists(),
        "Codex OpenRouter seat must have ZERO auth.json"
    );
    assert_eq!(seat.wire_api, "responses");
    assert_eq!(seat.env_key, "OPENROUTER_API_KEY");
    let parsed: toml::Table = seat.config_toml.parse().expect("valid config.toml");
    assert_eq!(
        parsed.get("model_provider").and_then(toml::Value::as_str),
        Some("openrouter")
    );
    assert_eq!(
        parsed["model_providers"]["openrouter"]["wire_api"].as_str(),
        Some("responses")
    );
    assert_eq!(
        parsed["model_providers"]["openrouter"]["env_key"].as_str(),
        Some("OPENROUTER_API_KEY")
    );
    let excluded = parsed["shell_environment_policy"]["exclude"]
        .as_array()
        .expect("shell_environment_policy.exclude must exclude key var");
    assert!(
        excluded
            .iter()
            .any(|v| v.as_str() == Some("OPENROUTER_API_KEY"))
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn maker_from_slug_maps_vendors_and_treats_auto_as_unknown() {
    assert_eq!(maker_from_slug("anthropic/claude-sonnet-4"), "anthropic");
    assert_eq!(maker_from_slug("openai/gpt-5.2"), "openai");
    assert_eq!(maker_from_slug("google/gemini-2.5-pro"), "google");
    assert_eq!(maker_from_slug("x-ai/grok-4"), "xai");
    assert_eq!(
        maker_from_slug("meta-llama/llama-3.3-70b"),
        "other:meta-llama"
    );
    assert_eq!(maker_from_slug("openrouter/auto"), "unknown");
    assert_eq!(maker_from_slug("openrouter/free"), "unknown");
    assert_eq!(maker_from_slug("bare-model-without-vendor"), "unknown");
    assert_eq!(maker_from_slug(""), "unknown");

    assert!(is_valid_model_slug("anthropic/claude-haiku-4.5"));
    assert!(is_valid_model_slug("openai/gpt-5.2:nitro"));
    assert!(!is_valid_model_slug("google/gemini-2.5-flash:free"));
    assert!(!is_valid_model_slug(""));
    assert!(!is_valid_model_slug("UPPER/Case"));
    assert!(!is_valid_model_slug(&"a".repeat(101)));
}

#[test]
fn credits_and_key_limits_parse_checked_micro_usd_and_fail_closed_when_unverified() {
    let key_json = br#"{"data":{"label":"Nunchiro","limit":5.25,"limit_remaining":4.10,"usage":1.15,"usage_daily":0.25}}"#;
    let mut snap = parse_key_payload(key_json).unwrap();
    assert_eq!(snap.key_label.as_deref(), Some("Nunchiro"));
    assert_eq!(snap.key_limit_micro_usd, Some(5_250_000));
    assert_eq!(snap.key_limit_remaining_micro_usd, Some(4_100_000));
    assert_eq!(snap.key_usage_micro_usd, Some(1_150_000));
    assert_eq!(snap.key_usage_daily_micro_usd, Some(250_000));

    let credits_json = br#"{"data":{"total_credits":25.0,"total_usage":3.5}}"#;
    parse_credits_payload(credits_json, &mut snap).unwrap();
    assert_eq!(snap.credits_total_micro_usd, Some(25_000_000));
    assert_eq!(snap.credits_usage_micro_usd, Some(3_500_000));
    assert_eq!(snap.credits_remaining_micro_usd, Some(21_500_000));

    // Negative / NaN / Infinity / overflow values fail closed.
    assert_eq!(parse_decimal_micro_usd("-1.0", false), None);
    assert_eq!(parse_decimal_micro_usd("NaN", false), None);
    assert_eq!(parse_decimal_micro_usd("Infinity", false), None);
    assert_eq!(parse_decimal_micro_usd("1e309", false), None);
    assert_eq!(parse_decimal_micro_usd("\"1.25\"", false), None);
    assert_eq!(parse_decimal_micro_usd("0.0000001", false), Some(0));
    assert_eq!(parse_decimal_micro_usd("0.0000001", true), Some(1));
    assert_eq!(parse_decimal_micro_usd("1.25e2", false), Some(125_000_000));
    assert!(
        parse_credits_payload(
            br#"{"data":{"total_credits":-5.0,"total_usage":0.0}}"#,
            &mut snap
        )
        .is_err()
    );

    // Disconnected or unverified home has fresh == false.
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-unverified-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    assert!(!has_fresh_verified_credits(&home));
    let st = status(&home, false).unwrap();
    assert!(!st.connected);
    assert!(!st.fresh);
    assert_eq!(st.overflow_cap, OpenrouterOverflowCap::Off);
    assert_eq!(st.harness, OpenrouterHarness::Claude);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn pkce_loopback_listener_rejects_mismatched_state_over_tcp() {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-pkce-tcp-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();

    let (attempt_id, auth_url) =
        pkce::start_pkce_with_timeout(&home, Some(5_000_000), Duration::from_secs(10)).unwrap();
    assert!(auth_url.starts_with("https://openrouter.ai/auth?"));
    assert!(auth_url.contains("code_challenge_method=S256"));
    assert!(auth_url.contains("limit=5.00"));

    // Extract ephemeral loopback port from callback_url=http%3A%2F%2F127.0.0.1%3A<port>%2Fcallback
    let after = auth_url
        .split("127.0.0.1%3A")
        .nth(1)
        .expect("loopback callback url");
    let port: u16 = after
        .split("%2F")
        .next()
        .unwrap()
        .parse()
        .expect("numeric port");

    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .write_all(
            b"GET /callback?code=fake-code&state=wrong-state HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 400 "), "{resp}");

    // Wait briefly for the listener thread to publish the Failed state.
    let mut phase = OpenrouterAuthPhase::Waiting;
    for _ in 0..40 {
        let snap = pkce::pkce_state(&home, &attempt_id).unwrap();
        phase = snap.phase;
        if phase != OpenrouterAuthPhase::Waiting {
            assert_eq!(
                snap.error.as_deref(),
                Some("OpenRouter sign-in state did not match")
            );
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(phase, OpenrouterAuthPhase::Failed);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn configure_persists_harness_and_cap_and_seat_grant_controls_key_access() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-cfg-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();

    let reply = handle_request(
        &home,
        ProviderReq::ProviderOpenrouterConfigure {
            harness: Some(OpenrouterHarness::Codex),
            overflow_cap: Some(OpenrouterOverflowCap::PerRun {
                micro_usd: 2_500_000,
            }),
        },
    )
    .unwrap();
    let ProviderReply::OpenrouterStatus { status: st } = reply else {
        panic!("expected status reply");
    };
    assert_eq!(st.harness, OpenrouterHarness::Codex);
    assert_eq!(
        st.overflow_cap,
        OpenrouterOverflowCap::PerRun {
            micro_usd: 2_500_000
        }
    );

    // Seat key access is default-deny until explicitly granted.
    assert!(!seat_may_read_key(&home, "seat-1"));
    grant_seat_key_access(&home, "seat-1");
    assert!(seat_may_read_key(&home, "seat-1"));
    revoke_seat_key_access(&home, "seat-1");
    assert!(!seat_may_read_key(&home, "seat-1"));

    // OwnerWindow is refused ProviderOpenrouterKey by nunchiro_safety::authorize.
    assert!(
        nunchiro_safety::authorize::authorize(
            ProviderReq::ProviderOpenrouterKey,
            nunchiro_safety::authorize::CallerClass::OwnerWindow
        )
        .is_err()
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn claude_skin_strips_oauth_token_and_securestorage_config_dir() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-claude-strip4-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let exe = PathBuf::from("/usr/local/bin/nunchiro");
    let inherited = BTreeMap::from([
        ("ANTHROPIC_AUTH_TOKEN".into(), "tok-1".into()),
        ("ANTHROPIC_API_KEY".into(), "key-2".into()),
        ("CLAUDE_CODE_OAUTH_TOKEN".into(), "oauth-3".into()),
        (
            "CLAUDE_SECURESTORAGE_CONFIG_DIR".into(),
            "/Users/example/.claude-secure".into(),
        ),
        ("PATH".into(), "/usr/bin:/bin".into()),
    ]);
    let seat = prepare_claude_skin_seat(&home, &exe, &inherited, None).unwrap();
    for var in [
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_API_KEY",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    ] {
        assert!(
            !seat.env.contains_key(var),
            "Claude skin must strip {var} from seat env"
        );
        assert!(
            seat.strip_env.iter().any(|k| k == var),
            "Claude skin strip_env must list {var}"
        );
    }
    assert_eq!(
        seat.env.get("PATH").map(String::as_str),
        Some("/usr/bin:/bin")
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn exact_decimal_micro_usd_preserves_precision_above_2_to_53() {
    let credits_json = br#"{"data":{"total_credits":9007199254.740993,"total_usage":0.0000001}}"#;
    let mut snap = CreditSnapshot::default();
    parse_credits_payload(credits_json, &mut snap).unwrap();
    assert_eq!(
        snap.credits_total_micro_usd,
        Some(9_007_199_254_740_993),
        "must preserve exact micro-USD precision above 2^53 without f64 loss"
    );
    assert_eq!(
        snap.credits_usage_micro_usd,
        Some(1),
        "sub-micro-USD spend must round upward safely"
    );
    assert_eq!(
        snap.credits_remaining_micro_usd,
        Some(9_007_199_254_740_992)
    );
}

#[test]
fn cancelled_pkce_attempt_does_not_store_key_after_accept() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;

    struct ClearOverride;
    impl Drop for ClearOverride {
        fn drop(&mut self) {
            if let Ok(mut g) = TEST_API_OVERRIDE.lock() {
                *g = None;
            }
        }
    }

    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-pkce-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    delete_key_bytes(&home);

    let mock_listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mock_port = mock_listener.local_addr().unwrap().port();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let mock_server = std::thread::spawn(move || {
        if let Ok((mut s, _)) = mock_listener.accept() {
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let mut req_buf = [0u8; 2048];
            let _ = s.read(&mut req_buf);
            let _ = entered_tx.send(());
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
            let body = r#"{"key":"sk-or-v1-cancelled-must-not-store-0123456789"}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        }
    });

    {
        let mut g = TEST_API_OVERRIDE.lock().unwrap();
        *g = Some((format!("http://127.0.0.1:{mock_port}/"), None));
    }
    let _clear = ClearOverride;

    let (attempt_id, auth_url) =
        pkce::start_pkce_with_timeout(&home, None, Duration::from_secs(10)).unwrap();
    let port: u16 = auth_url
        .split("127.0.0.1%3A")
        .nth(1)
        .unwrap()
        .split("%2F")
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let state = auth_url
        .split("state=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();

    let client_handle = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
        let req = format!(
            "GET /callback?code=valid-code&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
        stream.write_all(req.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        resp
    });

    entered_rx
        .recv_timeout(Duration::from_secs(8))
        .expect("PKCE listener should reach token exchange");
    let _ = pkce::cancel_pkce(&home, &attempt_id).unwrap();
    let _ = release_tx.send(());

    let browser_resp = client_handle.join().unwrap();
    let _ = mock_server.join();

    assert!(
        !browser_resp.starts_with("HTTP/1.1 200 "),
        "cancelled attempt must not return 200 OK to browser: {browser_resp}"
    );
    assert!(
        load_key_bytes(&home).unwrap().is_none(),
        "cancelled PKCE attempt must never store a key in Keychain"
    );
    assert_eq!(
        pkce::pkce_state(&home, &attempt_id).unwrap().phase,
        OpenrouterAuthPhase::Cancelled
    );

    delete_key_bytes(&home);
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn keychain_read_registers_key_for_log_redaction() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("or-log-redact-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let secret = "sk-or-v1-restart-safe-redaction-0123456789";

    // Simulate a pre-existing Keychain entry after core restart (never passed through store_key_bytes).
    crate::logs::unregister(secret);
    TEST_KEYCHAIN
        .lock()
        .unwrap()
        .insert(home.clone(), secret.as_bytes().to_vec());

    let loaded = load_key_bytes(&home).unwrap().expect("key present");
    assert_eq!(loaded.as_bytes(), secret.as_bytes());
    let redacted = String::from_utf8(crate::logs::redact(
        format!("openrouter payload={secret}").as_bytes(),
    ))
    .unwrap();
    assert!(
        !redacted.contains(secret),
        "load_key_bytes must register key: {redacted}"
    );
    assert!(redacted.contains("[redacted:openrouter]"), "{redacted}");

    // Unregister and verify read_key_for_helper also registers it.
    crate::logs::unregister(secret);
    let helper_key = read_key_for_helper(&home).unwrap();
    assert_eq!(helper_key, secret);
    let redacted2 = String::from_utf8(crate::logs::redact(
        format!("helper key={secret}").as_bytes(),
    ))
    .unwrap();
    assert!(
        !redacted2.contains(secret),
        "read_key_for_helper must register key: {redacted2}"
    );

    delete_key_bytes(&home);
    std::fs::remove_dir_all(&home).unwrap();
}

pub(crate) fn test_balance(home: &Path, remaining: u64, stale: bool) {
    TEST_KEYCHAIN
        .lock()
        .unwrap()
        .insert(home.into(), b"fixture-balance".to_vec());
    let slot = slot_for(home);
    let mut state = slot.state.lock().unwrap();
    state.fetched_at = Some(if stale {
        Instant::now() - CACHE_TTL
    } else {
        // Ahead of the clock, so its age stays zero: a slow test must not outlive its own balance.
        Instant::now() + Duration::from_secs(3600)
    });
    let snapshot = CreditSnapshot {
        credits_remaining_micro_usd: Some(remaining),
        credits_usage_micro_usd: Some(1000 - remaining),
        ..Default::default()
    };
    if !stale {
        meter::reconcile(home, &meter::ended(home), &snapshot)
    }
    state.snapshot = Some(snapshot);
}

#[test]
fn openrouter_meter_serializes_launches_and_refuses_corrupt_ledger() {
    use crate::staffing::{Overflow, PoolFacts};
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path();
    test_balance(home, 100, false);
    let cfg = Overflow {
        enabled: true,
        per_run_micro_usd: 6,
        per_day_micro_usd: 10,
        ..Default::default()
    };
    let pool = PoolFacts {
        id: nunchiro_vocab::PoolId(meter::POOL.into()),
        harnesses: vec![cfg.harness()],
        billing: nunchiro_vocab::Billing::Metered,
        signed_in: crate::accounts::SignedIn::Yes,
        folder_trusted: true,
        windows: vec![],
        fingerprint: None,
        auto: true,
        overage: crate::accounts::billing::Overage::Unknown,
    };
    let slots = crate::machines::admission::SlotTable::default();
    let reserve = || slots.overflow.reserve(home, cfg.clone(), &pool);
    let holds = std::thread::scope(|s| {
        let a = s.spawn(reserve);
        let b = s.spawn(reserve);
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(holds.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(
        holds
            .iter()
            .any(|r| r.as_ref().is_err_and(|e| e == "overflow_spent"))
    );
    drop(holds);
    assert_eq!(
        slots.overflow.facts(home, cfg.clone()).reserved_micro_usd,
        0
    );
    test_balance(home, 5, false);
    assert_eq!(reserve().unwrap_err(), "overflow_spent");
    test_balance(home, 100, false);
    slot_for(home)
        .state
        .lock()
        .unwrap()
        .snapshot
        .as_mut()
        .unwrap()
        .key_limit_remaining_micro_usd = Some(5);
    assert_eq!(reserve().unwrap_err(), "overflow_spent");
    test_balance(home, 100, false);
    let path = home.join("openrouter-spend.json");
    std::fs::write(&path, b"{").unwrap();
    assert_eq!(reserve().unwrap_err(), "overflow_spent");
    assert_eq!(std::fs::read(&path).unwrap(), b"{");
}

#[test]
fn what_is_left_today_is_the_limit_less_what_is_used_and_never_more_than_the_credits() {
    use serde_json::json;
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path();
    let store = |enabled: bool, day: u64| {
        let limits = json!({"enabled": enabled, "mode": "per_day", "per_run_micro_usd": 6, "per_day_micro_usd": day, "harness": "codex"});
        let settings = json!({"features": {"team.overflow": limits}});
        std::fs::write(home.join("settings.json"), settings.to_string()).unwrap();
    };
    test_balance(home, 100, false);
    assert_eq!(meter::left(home), None, "no limit");
    store(true, 0);
    assert_eq!(meter::left(home), None, "no day limit");
    store(true, 20);
    assert_eq!(meter::left(home), Some(20));
    store(false, 20);
    assert_eq!(meter::left(home), Some(20), "also while it is off");
    let day = now_ms() / 86_400_000;
    let hold = json!({"day": day, "amount": 6, "credits_before_micro_usd": 100, "usage_before_micro_usd": 900, "ended": false});
    let ledger = json!({"day": day, "spent": 5, "holds": {"held": hold}});
    let path = home.join("openrouter-spend.json");
    std::fs::write(&path, ledger.to_string()).unwrap();
    assert_eq!(meter::left(home), Some(9), "5 spent and 6 reserved");
    test_balance(home, 4, false);
    assert_eq!(meter::left(home), Some(0), "4 credits, and 6 are reserved");
    test_balance(home, 17, false);
    assert_eq!(meter::left(home), Some(9), "the limit is less");
    test_balance(home, 13, false);
    assert_eq!(meter::left(home), Some(7), "the credits are less");
    test_balance(home, 11, false);
    assert_eq!(
        meter::left(home),
        Some(0),
        "5 are not enough for a run of 6"
    );
    std::fs::write(&path, "broken").unwrap();
    assert_eq!(meter::left(home), Some(0), "nobody knows what was spent");
    std::fs::remove_file(&path).unwrap();
    test_balance(home, 100, true);
    assert_eq!(meter::left(home), None, "an old balance");
}
