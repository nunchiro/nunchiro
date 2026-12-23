//! Tests for Named Bot Profile store isolation, host allowlist enforcement across navigations/redirects/popups,
//! monotonic epoch revocation checks, and refusal while `browser.agent_default` is `"built-in"`.
use super::constructors::{
    AllocatedStore, BoundAgentView, BoundProfile, SpaceStore, bound_store_id, raw_you_store_id,
    you_store_id,
};
use super::view::{
    AgentDefault, BUILT_IN, OFF_PROFILE_PREFIX, OWNER_PROFILE, PROFILE_REVOKED_PREFIX, ProfileRef,
    Profiles, check_host_allowlist, host_matches, normalize,
};
use super::{agent, popup_target_for};
use serde_json::json;
use std::cell::Cell;
use tauri::Url;

#[test]
fn bound_bot_opens_its_profile_only() {
    let url = normalize("https://example.com/inbox").unwrap();
    let hosts = vec!["example.com".to_string()];

    // Bound profile uses its own store id, never built-in, owner, or another profile's store.
    let errand_id = bound_store_id("errand").unwrap();
    let work_id = bound_store_id("work").unwrap();
    assert_ne!(errand_id, you_store_id());
    assert_ne!(errand_id, raw_you_store_id());
    assert_ne!(errand_id, work_id);

    // Allowed host opens on the bound profile.
    assert!(
        BoundAgentView::builder_with_hosts("browser-bot-1", url.clone(), "errand", &hosts, true)
            .is_ok()
    );

    // Built-in ("default") and owner ("you") stores are refused.
    assert!(
        BoundAgentView::builder_with_hosts("browser-bot-1", url.clone(), BUILT_IN, &hosts, true)
            .is_err()
    );
    assert!(
        BoundAgentView::builder_with_hosts(
            "browser-bot-1",
            url.clone(),
            OWNER_PROFILE,
            &hosts,
            true
        )
        .is_err()
    );
    assert!(bound_store_id(OWNER_PROFILE).is_err());

    // Bot-bound profile with empty `hosts` fails closed with `off_profile:` so no open browsing occurs.
    let empty_err =
        BoundAgentView::builder_with_hosts("browser-bot-1", url.clone(), "errand", &[], true)
            .err()
            .unwrap();
    assert!(
        empty_err.starts_with(OFF_PROFILE_PREFIX),
        "bot-bound profile with empty hosts must fail closed: {empty_err}"
    );

    // Legacy non-bot space-picked profile with empty `hosts` keeps existing open behavior.
    assert!(
        BoundAgentView::builder_with_hosts("browser-space-1", url, "errand", &[], false).is_ok()
    );
}

#[test]
fn off_profile_navigation_is_refused() {
    let space = "space-bound-nav-test";
    let hosts = vec![
        "example.com".to_string(),
        "xn--bcher-kva.example".to_string(),
        "127.0.0.1".to_string(),
        "[::1]".to_string(),
        "localhost".to_string(),
    ];
    agent::test_seed_store(
        space,
        SpaceStore::Bound(BoundProfile {
            id: "errand".into(),
            epoch: Some(1),
            hosts: hosts.clone(),
        }),
        &agent::tab_label(space, 1),
    );

    // Allowed hosts: exact, dot-boundary subdomain, port, trailing dot, IDN -> punycode, exact loopback IPs.
    for ok in [
        "https://example.com/",
        "https://EXAMPLE.COM/path?q=1",
        "https://example.com./path",
        "https://sub.example.com:8443/a",
        "https://a.b.example.com/",
        "https://bücher.example/catalog",
        "https://xn--bcher-kva.example/catalog",
        "http://127.0.0.1:9000/app",
        "http://[::1]:9000/app",
        "http://localhost:9000/app",
    ] {
        let u = Url::parse(ok).unwrap();
        assert!(
            agent::allow_navigation_for_space(space, &u).is_ok(),
            "expected allowed URL {ok}"
        );
    }

    // Off-profile navigations and redirect targets (suffix traps, userinfo spoof, other domains, sub.localhost).
    for bad in [
        "https://evil.test/",
        "https://notexample.com/",
        "https://example.com.evil.test/",
        "https://example.com@evil.test/login",
        "https://sub.localhost:9000/",
        "http://127.0.0.2:9000/",
        "http://[::2]:9000/",
    ] {
        let u = Url::parse(bad).unwrap();
        let err = agent::allow_navigation_for_space(space, &u).unwrap_err();
        assert!(
            err.starts_with(OFF_PROFILE_PREFIX),
            "expected off_profile refusal for {bad}, got {err}"
        );
        // Initial builder also refuses off-profile URLs.
        let build_err =
            BoundAgentView::builder_with_hosts("browser-nav-init", u, "errand", &hosts, true)
                .err()
                .unwrap();
        assert!(
            build_err.starts_with(OFF_PROFILE_PREFIX),
            "{bad}: {build_err}"
        );
    }

    // Disallowed non-http(s) schemes are always refused.
    for scheme in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,hi",
    ] {
        let u = Url::parse(scheme).unwrap();
        assert!(
            check_host_allowlist(&u, "errand", &hosts, true).is_err(),
            "scheme {scheme} must be refused"
        );
    }

    // Exact match helper double-checks boundary conditions.
    assert!(host_matches("sub.example.com", "example.com"));
    assert!(!host_matches("notexample.com", "example.com"));
    assert!(!host_matches("sub.localhost", "localhost"));
    assert!(!host_matches("1.127.0.0.1", "127.0.0.1"));
}

#[test]
fn popup_to_unlisted_host_is_refused() {
    let space = "space-bound-popup-test";
    agent::test_seed_store(
        space,
        SpaceStore::Bound(BoundProfile {
            id: "errand".into(),
            epoch: Some(2),
            hosts: vec!["example.com".into()],
        }),
        &agent::tab_label(space, 1),
    );

    let listed = Url::parse("https://docs.example.com/oauth").unwrap();
    assert_eq!(
        popup_target_for(space, &listed).unwrap(),
        "https://docs.example.com/oauth"
    );

    for unlisted in [
        "https://attacker.test/phish",
        "https://example.com.attacker.test/",
        "https://example.com@attacker.test/",
    ] {
        let u = Url::parse(unlisted).unwrap();
        let err = popup_target_for(space, &u).unwrap_err();
        assert!(
            err.starts_with(OFF_PROFILE_PREFIX),
            "popup to {unlisted} must fail with off_profile:, got {err}"
        );
    }

    // Bot-bound space with empty hosts also refuses popups fail-closed.
    let empty_space = "space-bound-popup-empty";
    agent::test_seed_store(
        empty_space,
        SpaceStore::Bound(BoundProfile {
            id: "errand".into(),
            epoch: Some(3),
            hosts: vec![],
        }),
        &agent::tab_label(empty_space, 1),
    );
    let err = popup_target_for(empty_space, &listed).unwrap_err();
    assert!(err.starts_with(OFF_PROFILE_PREFIX), "{err}");
}

#[test]
fn revoking_binding_increments_epoch_closes_views_and_drops_queued_verbs() {
    let space = "space-bound-revoke-midbuild";
    let tab1 = agent::tab_label(space, 1);

    let bp = BoundProfile {
        id: "errand".into(),
        epoch: Some(5),
        hosts: vec!["example.com".into()],
    };

    // Simulate a binding being revoked mid-build: post-build check rejects and discards the view with `profile_revoked:`.
    let live = Cell::new(true);
    let discarded = Cell::new(false);
    let res = agent::with_agent_store_checked(
        space,
        None,
        None,
        || Ok(AgentDefault::Sealed),
        |cur| {
            if live.get() && cur.epoch == Some(5) {
                Ok(())
            } else {
                Err(format!(
                    "{PROFILE_REVOKED_PREFIX} binding revoked mid-build"
                ))
            }
        },
        |_, _| {
            Ok(AllocatedStore {
                store: SpaceStore::Bound(bp.clone()),
                agent_default: AgentDefault::Sealed,
                before: None,
                saved: None,
            })
        },
        |_| {},
        |_, _| {},
        |store, _| {
            assert_eq!(*store, SpaceStore::Bound(bp.clone()));
            // Revocation lands while the view is being constructed.
            live.set(false);
            Ok("bound-view-handle")
        },
        |wv, _| {
            assert_eq!(wv, "bound-view-handle");
            discarded.set(true);
        },
        Some(&tab1),
    );

    let err = res.unwrap_err();
    assert!(err.starts_with(PROFILE_REVOKED_PREFIX), "{err}");
    assert!(
        discarded.get(),
        "revoked mid-build view must be closed/discarded"
    );
    assert_eq!(agent::test_space_state(space), (None, vec![]));

    // Profiles::is_binding_active rejects old epoch, changed hosts, and removed binding.
    let active_features = json!({
        "browser.agent_default": "sealed",
        "browser.profiles": {
            "default": "default",
            "list": [
                {"id": "errand", "name": "Errand", "hosts": ["example.com"]}
            ]
        },
        "browser.bot_profiles": {
            "bot-1": {"profile_id": "errand", "epoch": 6}
        },
        "browser.bot_profile_epoch": 6
    });
    let profiles = Profiles::from_features(&active_features);
    assert!(profiles.is_binding_active(&ProfileRef {
        id: "errand".into(),
        epoch: 6,
        hosts: vec!["example.com".into()],
    }));
    // Stale epoch 5 is rejected.
    assert!(!profiles.is_binding_active(&ProfileRef {
        id: "errand".into(),
        epoch: 5,
        hosts: vec!["example.com".into()],
    }));
    // Stale hosts list is rejected.
    assert!(!profiles.is_binding_active(&ProfileRef {
        id: "errand".into(),
        epoch: 6,
        hosts: vec!["example.com".into(), "extra.test".into()],
    }));
}

#[test]
fn bot_profile_binding_refused_while_agent_default_built_in() {
    for mode in [json!("built-in"), serde_json::Value::Null] {
        let mut features = json!({
            "browser.profiles": {
                "default": "default",
                "list": [
                    {"id": "errand", "name": "Errand", "hosts": ["example.com"]},
                    {"id": "work", "name": "Work", "hosts": ["github.com"]}
                ]
            },
            "browser.bot_profiles": {
                "bot-1": {"profile_id": "errand", "epoch": 2}
            },
            "browser.bot_profile_epoch": 2
        });
        if !mode.is_null() {
            features["browser.agent_default"] = mode;
        }
        let profiles = Profiles::from_features(&features);
        assert_eq!(profiles.agent_default, AgentDefault::BuiltIn);
        assert!(!profiles.is_bot_binding_live("errand", 2));
        assert!(!profiles.is_binding_active(&ProfileRef {
            id: "errand".into(),
            epoch: 2,
            hosts: vec!["example.com".into()],
        }));
        // Removing another profile preserves `hosts` on remaining profiles.
        let kept = profiles.without("work");
        assert_eq!(kept["list"][0]["hosts"], json!(["example.com"]));
    }
}

/// A removal writes two whole values, so it must not take back what another writer stored since the read.
#[test]
fn a_profile_removed_while_the_list_changed_is_refused() {
    let read = |tags: serde_json::Value| {
        Profiles::from_settings(&serde_json::json!({
            "features": {"browser.profiles": {"list": [{"id": "a", "name": "A"}]}},
            "feature_tags": tags,
        }))
    };
    // The core's rule: each expected tag is the one of now, null for a key that is not there.
    let core = |now: serde_json::Value| {
        move |request: serde_json::Value| {
            let expected = request["patch"]["expected"].as_object().cloned();
            let old = expected
                .unwrap_or_default()
                .iter()
                .any(|(k, t)| now[k] != *t);
            Some(match old {
                true => serde_json::json!({"Err": "setting_changed"}),
                false => serde_json::json!({"Ok": request}),
            })
        }
    };
    let p = read(serde_json::json!({"browser.profiles": "t1", "other": "x"}));
    let same = serde_json::json!({"browser.profiles": "t1"});
    assert_eq!(p.remove("a", core(same)), Ok(()));
    for newer in [
        serde_json::json!({"browser.profiles": "t2"}),
        serde_json::json!({"browser.profiles": "t1", "browser.space_profiles": "t3"}),
    ] {
        let refused = p.remove("a", core(newer));
        assert_eq!(refused.unwrap_err(), super::view::SETTING_CHANGED);
    }
    // A core that gives no tags refuses the field it does not know, so nothing is sent to compare.
    let older = |request: serde_json::Value| {
        assert!(request["patch"].get("expected").is_none(), "{request}");
        Some(serde_json::json!({"Ok": {}}))
    };
    assert_eq!(read(serde_json::Value::Null).remove("a", older), Ok(()));
    let failed = p.remove("a", |_| None).unwrap_err();
    assert_eq!(failed, "The profile list could not be saved");
}
