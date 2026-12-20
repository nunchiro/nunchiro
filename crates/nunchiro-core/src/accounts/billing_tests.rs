use super::*;
use serde_json::json;
use std::fs;

const CLAUDE_IN: &[u8] =
    include_bytes!("../../tests/fixtures/accounts/claude-2.1.311-signed-in.stdout");
const CODEX_IN: &[u8] =
    include_bytes!("../../tests/fixtures/accounts/codex-0.161.0-signed-in.stderr");

fn plan_facts() -> Facts {
    Facts {
        sign_in: SignIn::Subscription,
        ..Facts::default()
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ns-billing-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn features(pairs: &[(&str, Value)]) -> BTreeMap<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

#[test]
fn an_api_key_in_env_makes_the_pool_metered() {
    // Every proof holds: the one case that reads as a plan.
    assert_eq!(verify(&plan_facts()), Billing::Plan);
    // One billing variable in what the seat inherits, and the same sign-in bills per use.
    for agent in [Agent::Claude, Agent::Codex] {
        assert_eq!(env_overrides(agent, &|_| None), Vec::<String>::new());
        for name in billing_env(agent) {
            let env = |asked: &str| (asked == *name).then(|| "sk-test".to_string());
            let facts = Facts {
                overrides: env_overrides(agent, &env),
                ..plan_facts()
            };
            assert_eq!(facts.overrides, vec![name.to_string()]);
            assert_eq!(verify(&facts), Billing::Metered, "{name}");
        }
    }
    // A switch variable set to an off word is not an override.
    let off = |name: &str| (name == "CLAUDE_CODE_USE_BEDROCK").then(|| "0".to_string());
    assert_eq!(env_overrides(Agent::Claude, &off), Vec::<String>::new());

    // The agent's own config can do the same with no variable set.
    let dir = scratch("config");
    assert_eq!(
        config_overrides(Agent::Claude, Some(&dir), None),
        (vec![], false)
    );
    fs::write(
        dir.join("settings.json"),
        r#"{"apiKeyHelper":"/bin/key","env":{"ANTHROPIC_BASE_URL":"https://proxy.example"}}"#,
    )
    .unwrap();
    let (found, unread) = config_overrides(Agent::Claude, Some(&dir), None);
    assert_eq!(found, vec!["apiKeyHelper", "env.ANTHROPIC_BASE_URL"]);
    assert!(!unread);
    fs::write(
        dir.join("config.toml"),
        "model_provider = \"openrouter\"\nprofile = \"work\"\n[profiles.work]\nmodel_provider = \"azure\"\n",
    )
    .unwrap();
    let (found, _) = config_overrides(Agent::Codex, Some(&dir), None);
    assert_eq!(found, vec!["model_provider", "profile.model_provider"]);
    fs::write(dir.join("config.toml"), "model_provider = \"openai\"\n").unwrap();
    assert_eq!(
        config_overrides(Agent::Codex, Some(&dir), None),
        (vec![], false)
    );
    // A project's own Claude settings count for a seat that starts in it.
    let cwd = scratch("cwd");
    fs::create_dir_all(cwd.join(".claude")).unwrap();
    fs::write(
        cwd.join(".claude/settings.local.json"),
        r#"{"env":{"ANTHROPIC_API_KEY":"sk-test"}}"#,
    )
    .unwrap();
    let (found, _) = config_overrides(Agent::Claude, None, Some(&cwd));
    assert_eq!(found, vec!["env.ANTHROPIC_API_KEY"]);

    // A layer that is there and cannot be read may hold an override: never a plan.
    fs::write(dir.join("settings.json"), "{ not json").unwrap();
    let (found, unread) = config_overrides(Agent::Claude, Some(&dir), None);
    assert!(found.is_empty() && unread);
    let facts = Facts {
        unread,
        ..plan_facts()
    };
    assert_eq!(verify(&facts), Billing::Unknown);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&cwd);
}

#[test]
fn plan_is_only_the_cores_own_finding() {
    // The sign-in method comes from the agent's own status command.
    assert_eq!(sign_in(Agent::Claude, CLAUDE_IN, b""), SignIn::Subscription);
    assert_eq!(sign_in(Agent::Codex, b"", CODEX_IN), SignIn::Subscription);
    let status = |method: &str, provider: &str| {
        json!({"loggedIn": true, "authMethod": method, "apiProvider": provider, "subscriptionType": "max"})
            .to_string()
            .into_bytes()
    };
    let key = status("api_key", "firstParty");
    assert_eq!(sign_in(Agent::Claude, &key, b""), SignIn::ApiKey);
    let bedrock = status("claude.ai", "bedrock");
    assert_eq!(sign_in(Agent::Claude, &bedrock, b""), SignIn::ApiKey);
    // No plan word, a signed-out answer and an answer of another shape prove nothing.
    let no_plan = br#"{"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty"}"#;
    assert_eq!(sign_in(Agent::Claude, no_plan, b""), SignIn::Unknown);
    let out = br#"{"loggedIn": false, "authMethod": "none", "apiProvider": "firstParty"}"#;
    assert_eq!(sign_in(Agent::Claude, out, b""), SignIn::Unknown);
    assert_eq!(sign_in(Agent::Claude, b"not json", b""), SignIn::Unknown);
    let codex_key = b"Logged in using an API key - sk-proj-***\n";
    assert_eq!(sign_in(Agent::Codex, b"", codex_key), SignIn::ApiKey);
    assert_eq!(
        sign_in(Agent::Codex, b"", b"Not logged in\n"),
        SignIn::Unknown
    );

    // Unknown is never a plan, and an API key sign-in is metered.
    assert_eq!(verify(&Facts::default()), Billing::Unknown);
    let by_key = Facts {
        sign_in: SignIn::ApiKey,
        ..Facts::default()
    };
    assert_eq!(verify(&by_key), Billing::Metered);
    // The owner's word "this costs money" is always honoured.
    let declared = Facts {
        declared_metered: true,
        ..plan_facts()
    };
    assert_eq!(verify(&declared), Billing::Metered);

    // No setting can say "plan": a pool the owner lists for Auto keeps the billing the core found.
    let stored = features(&[
        (AUTO_KEY, json!(["claude:own", "codex:own"])),
        (METERED_KEY, json!(["claude:own"])),
    ]);
    let dir = scratch("of");
    assert_ne!(
        of(&stored, Agent::Codex, "never-probed", Some(&dir), None),
        Billing::Plan
    );
    record(
        Agent::Claude,
        "billing-test".into(),
        SignedIn::Yes,
        SignIn::Subscription,
    );
    assert_eq!(
        sign_in_of(Agent::Claude, "billing-test"),
        SignIn::Subscription
    );
    record(
        Agent::Claude,
        "billing-test".into(),
        SignedIn::No,
        SignIn::Unknown,
    );
    assert_eq!(sign_in_of(Agent::Claude, "billing-test"), SignIn::Unknown);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn overage_is_read_from_the_agents_own_fields_and_missing_is_unknown() {
    let on = json!({"extra_usage": {"is_enabled": true}});
    let off = json!({"extra_usage": {"is_enabled": false, "credits_can_pay": "no"}});
    assert_eq!(claude_overage(&on), Overage::On);
    assert_eq!(claude_overage(&off), Overage::Off);
    assert_eq!(claude_overage(&json!({"five_hour": {}})), Overage::Unknown);

    let codex = |credits: Value| codex_overage(&json!({ "credits": credits }));
    assert_eq!(
        codex(json!({"has_credits": false, "unlimited": false})),
        Overage::Off
    );
    assert_eq!(
        codex(json!({"hasCredits": true, "unlimited": false})),
        Overage::On
    );
    assert_eq!(
        codex(json!({"has_credits": false, "unlimited": true})),
        Overage::On
    );
    // One field alone, or none, is not "no overage".
    assert_eq!(codex(json!({"has_credits": false})), Overage::Unknown);
    assert_eq!(codex_overage(&json!({})), Overage::Unknown);
}

#[test]
fn the_pool_lists_hold_pool_ids_and_auto_defaults_to_verified_plan_defaults() {
    for good in [
        json!(null),
        json!([]),
        json!(["claude:own", "codex:a1b2", "acp:antigravity", "openrouter"]),
    ] {
        assert_eq!(check_pools(AUTO_KEY, &good), Ok(()));
    }
    for bad in [
        json!("claude:own"),
        json!(["claude"]),
        json!(["claude:"]),
        json!(["plan:claude:own"]),
        json!(["claude:own", "claude:own"]),
        json!(["claude:../x"]),
        json!([7]),
        json!({"claude:own": "plan"}),
        json!(vec!["openrouter"; POOLS_MAX + 1]),
    ] {
        assert!(check_pools(METERED_KEY, &bad).is_err(), "{bad}");
    }

    // Nothing stored: the default account of each harness, only where it is signed in on a verified plan.
    let picked = features(&[("accounts.default.codex", json!("a1b2"))]);
    let all = |_: &PoolId| true;
    assert_eq!(
        auto_pools(&picked, &all),
        vec![PoolId("claude:own".into()), PoolId("codex:a1b2".into())]
    );
    let claude_only = |pool: &PoolId| pool.as_str() == "claude:own";
    assert_eq!(
        auto_pools(&picked, &claude_only),
        vec![PoolId("claude:own".into())]
    );
    assert_eq!(auto_pools(&picked, &|_| false), vec![]);
    // A stored list is the owner's own choice, taken as it is (an empty one turns Auto off).
    let stored = features(&[(AUTO_KEY, json!(["acp:antigravity"]))]);
    assert_eq!(
        auto_pools(&stored, &all),
        vec![PoolId("acp:antigravity".into())]
    );
    assert_eq!(
        auto_pools(&features(&[(AUTO_KEY, json!([]))]), &all),
        vec![]
    );
}

#[test]
fn a_cleared_account_is_no_longer_a_plan() {
    // The account signs out, is removed, or signs in again as another one: the old answer must not stay.
    let dir = scratch("clear");
    let id = "billing-clear-test";
    record(
        Agent::Claude,
        id.into(),
        SignedIn::Yes,
        SignIn::Subscription,
    );
    let none = BTreeMap::new();
    if env_overrides(Agent::Claude, &effective_env).is_empty() {
        assert_eq!(
            of(&none, Agent::Claude, id, Some(&dir), None),
            Billing::Plan
        );
    }
    clear(Agent::Claude, id);
    assert_eq!(sign_in_of(Agent::Claude, id), SignIn::Unknown);
    assert_ne!(
        of(&none, Agent::Claude, id, Some(&dir), None),
        Billing::Plan
    );
    // Another account's answer stays.
    record(Agent::Codex, id.into(), SignedIn::Yes, SignIn::Subscription);
    clear(Agent::Claude, id);
    assert_eq!(sign_in_of(Agent::Codex, id), SignIn::Subscription);
    clear(Agent::Codex, id);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_metered_list_that_cannot_be_read_is_never_a_plan() {
    // The owner's "this costs money" list is there and is not a list of pools: it may have named this pool.
    let dir = scratch("metered-shape");
    let id = "billing-shape-test";
    record(
        Agent::Claude,
        id.into(),
        SignedIn::Yes,
        SignIn::Subscription,
    );
    let quiet = env_overrides(Agent::Claude, &effective_env).is_empty();
    for bad in [
        json!("claude:own"),
        json!({"claude:own": true}),
        json!([1]),
        json!(["not a pool"]),
        json!(["claude:own", "claude:own"]),
    ] {
        let stored = features(&[(METERED_KEY, bad.clone())]);
        let billing = of(&stored, Agent::Claude, id, Some(&dir), None);
        assert_ne!(billing, Billing::Plan, "{bad}");
        if quiet {
            assert_eq!(billing, Billing::Unknown, "{bad}");
        }
    }
    // Null is the key not set, as a settings save takes it.
    let unset = features(&[(METERED_KEY, Value::Null)]);
    if quiet {
        assert_eq!(
            of(&unset, Agent::Claude, id, Some(&dir), None),
            Billing::Plan
        );
    }
    clear(Agent::Claude, id);
    let _ = fs::remove_dir_all(&dir);
}
