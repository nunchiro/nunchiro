//! Edge-case tests for Named Bot Profile store binding, fail-closed navigation/popup guards,
//! tab allowlist verification, public suffix rejection, and IPv4-mapped IPv6 canonicalization.
use super::constructors::{AllocatedStore, BoundProfile, SpaceStore};
use super::view::{
    AgentDefault, OFF_PROFILE_PREFIX, PROFILE_REVOKED_PREFIX, ProfileRef, check_host_allowlist,
    label, normalize_host,
};
use super::{agent, popup_target_for_checked};
use std::cell::Cell;
use tauri::Url;

#[test]
fn normalize_host_rejects_public_suffixes_and_canonicalizes_ipv4_mapped_ipv6() {
    for suffix in [
        "co.uk",
        "CO.UK.",
        "com.au",
        "org.uk",
        "ac.uk",
        "gov.uk",
        "github.io",
        "pages.dev",
        "netlify.app",
        "vercel.app",
        "herokuapp.com",
        "appspot.com",
        "cloudfront.net",
        "amazonaws.com",
    ] {
        assert!(
            normalize_host(suffix).is_err(),
            "bare public suffix {suffix:?} must be refused"
        );
    }
    assert_eq!(normalize_host("shop.co.uk").unwrap(), "shop.co.uk");
    assert_eq!(
        normalize_host("my-org.github.io").unwrap(),
        "my-org.github.io"
    );

    // IPv4-mapped IPv6 must serialize in WHATWG form matching `tauri::Url::host_str()`.
    let mapped = normalize_host("::ffff:127.0.0.1").unwrap();
    assert_eq!(mapped, "[::ffff:7f00:1]");
    assert_eq!(
        normalize_host("[::ffff:127.0.0.1]").unwrap(),
        "[::ffff:7f00:1]"
    );
    let url = Url::parse("http://[::ffff:127.0.0.1]:8080/page").unwrap();
    assert!(
        check_host_allowlist(&url, "errand", std::slice::from_ref(&mapped), true).is_ok(),
        "normalized IPv4-mapped IPv6 must match parsed URL host {:?}",
        url.host_str()
    );

    // Off-profile error quotes the untrusted host.
    let evil = Url::parse("https://evil.test/").unwrap();
    let err = check_host_allowlist(&evil, "errand", &["example.com".into()], true).unwrap_err();
    assert!(err.starts_with(OFF_PROFILE_PREFIX), "{err}");
    assert!(err.contains("\"evil.test\""), "host must be quoted: {err}");
}

#[test]
fn acquire_agent_store_refuses_mismatched_or_unbound_existing_store() {
    let want = ProfileRef {
        id: "errand".into(),
        epoch: 7,
        hosts: vec!["example.com".into()],
    };
    let cases = [
        ("edge-legacy", SpaceStore::LegacyShared),
        ("edge-sealed", SpaceStore::Sealed([0x11; 16])),
        (
            "edge-wrong-id",
            SpaceStore::Bound(BoundProfile {
                id: "other".into(),
                epoch: Some(7),
                hosts: vec!["example.com".into()],
            }),
        ),
        (
            "edge-wrong-epoch",
            SpaceStore::Bound(BoundProfile {
                id: "errand".into(),
                epoch: Some(6),
                hosts: vec!["example.com".into()],
            }),
        ),
        (
            "edge-no-epoch",
            SpaceStore::Bound(BoundProfile {
                id: "errand".into(),
                epoch: None,
                hosts: vec!["example.com".into()],
            }),
        ),
    ];

    for (space, existing) in cases {
        let tab1 = agent::tab_label(space, 1);
        agent::test_seed_store(space, existing, &tab1);
        let built = Cell::new(false);
        let err = agent::with_agent_store_checked(
            space,
            None,
            Some(&want),
            || Ok(AgentDefault::BuiltIn),
            |_| Ok(()),
            |_, _| {
                Ok(AllocatedStore {
                    store: SpaceStore::Bound(BoundProfile {
                        id: want.id.clone(),
                        epoch: Some(want.epoch),
                        hosts: want.hosts.clone(),
                    }),
                    agent_default: AgentDefault::Sealed,
                    before: None,
                    saved: None,
                })
            },
            |_| {},
            |_, _| {},
            |_, _| {
                built.set(true);
                Ok("should-not-build")
            },
            |_, _| {},
            Some(&tab1),
        )
        .unwrap_err();
        assert!(
            err.starts_with(PROFILE_REVOKED_PREFIX),
            "{space}: expected profile_revoked:, got {err}"
        );
        assert!(
            !built.get(),
            "{space}: must not build view on mismatched store"
        );
        let _ = agent::take_tabs(space);
    }

    // Matching existing bound store is accepted and updates hosts in place.
    let ok_space = "edge-matching-bound";
    let tab1 = agent::tab_label(ok_space, 1);
    agent::test_seed_store(
        ok_space,
        SpaceStore::Bound(BoundProfile {
            id: "errand".into(),
            epoch: Some(7),
            hosts: vec!["old.example".into()],
        }),
        &tab1,
    );
    let got = agent::with_agent_store_checked(
        ok_space,
        None,
        Some(&want),
        || Ok(AgentDefault::Sealed),
        |bp| {
            assert_eq!(bp.hosts, vec!["example.com"]);
            Ok(())
        },
        |_, _| unreachable!("existing store must be reused"),
        |_| {},
        |_, _| {},
        |store, _| Ok(store.clone()),
        |_, _| {},
        None,
    )
    .unwrap();
    assert_eq!(
        got,
        SpaceStore::Bound(BoundProfile {
            id: "errand".into(),
            epoch: Some(7),
            hosts: vec!["example.com".into()],
        })
    );
    let _ = agent::take_tabs(ok_space);
}

#[test]
fn bound_navigation_and_popup_fail_closed_after_forget_clears_store() {
    let space = "edge-forget-toctou";
    let tab1 = agent::tab_label(space, 1);
    agent::test_seed_store(
        space,
        SpaceStore::Bound(BoundProfile {
            id: "errand".into(),
            epoch: Some(3),
            hosts: vec!["example.com".into()],
        }),
        &tab1,
    );
    let ok_url = Url::parse("https://example.com/inbox").unwrap();
    let evil_url = Url::parse("https://evil.test/exfil").unwrap();

    // While active, allowed host passes and evil host fails with off_profile:.
    assert!(agent::allow_navigation_for_space_checked(space, &ok_url, true).is_ok());
    assert!(
        agent::allow_navigation_for_space_checked(space, &evil_url, true)
            .unwrap_err()
            .starts_with(OFF_PROFILE_PREFIX)
    );

    // Concurrent `forget()` clears `s.store` via `take_tabs`: a view created as bound MUST fail closed.
    let _ = agent::take_tabs(space);
    for url in [&ok_url, &evil_url] {
        let nav_err = agent::allow_navigation_for_space_checked(space, url, true).unwrap_err();
        assert!(
            nav_err.starts_with(PROFILE_REVOKED_PREFIX),
            "navigation on cleared bound view must fail closed with profile_revoked:, got {nav_err}"
        );
        let pop_err = popup_target_for_checked(space, url, true).unwrap_err();
        assert!(
            pop_err.starts_with(PROFILE_REVOKED_PREFIX),
            "popup on cleared bound view must fail closed with profile_revoked:, got {pop_err}"
        );
    }
}

#[test]
fn sync_tabs_checks_tab1_and_fails_closed_on_unreadable_or_off_profile_urls() {
    let space = "edge-sync-tabs";
    let tab1 = label(space);
    let tab2 = agent::tab_label(space, 2);

    // Even when `s.tabs` is empty (owner-opened tab 1 before adoption), `space_view_labels` includes tab 1.
    assert_eq!(agent::space_view_labels(space), vec![tab1.clone()]);

    // With tab 1 and tab 2 registered, labels are deduplicated and include both.
    agent::test_seed_store(
        space,
        SpaceStore::Bound(BoundProfile {
            id: "errand".into(),
            epoch: Some(1),
            hosts: vec!["example.com".into()],
        }),
        &tab1,
    );
    let labels = vec![tab1.clone(), tab2.clone()];
    let hosts = vec!["example.com".to_string()];

    // All open views on allowed hosts -> OK (false).
    assert!(!agent::tabs_violate_hosts(
        &labels,
        "errand",
        &hosts,
        true,
        |_| Some(Ok("https://docs.example.com/a".into()))
    ));

    // Closed webviews (`None`) do not trigger false closure.
    assert!(!agent::tabs_violate_hosts(
        &labels,
        "errand",
        &hosts,
        true,
        |_| None
    ));

    // nav_state error on any open tab -> fails closed (true).
    assert!(agent::tabs_violate_hosts(
        &labels,
        "errand",
        &hosts,
        true,
        |lbl| {
            if lbl == tab1 {
                Some(Err("window did not answer".into()))
            } else {
                Some(Ok("https://example.com/".into()))
            }
        }
    ));

    // Unparseable or about:blank URL on any open tab -> fails closed (true).
    for raw in ["not-a-url", "about:blank", ""] {
        assert!(
            agent::tabs_violate_hosts(&labels, "errand", &hosts, true, |_| Some(Ok(
                raw.to_string()
            ))),
            "URL {raw:?} must fail closed"
        );
    }

    // Non-bot profile (`strict_empty = false`) with non-empty `hosts` also closes off-profile tabs.
    assert!(agent::tabs_violate_hosts(
        &labels,
        "errand",
        &hosts,
        false,
        |lbl| {
            if lbl == tab2 {
                Some(Ok("https://evil.test/".into()))
            } else {
                Some(Ok("https://example.com/".into()))
            }
        }
    ));
    // Non-bot profile with empty hosts stays open.
    assert!(!agent::tabs_violate_hosts(
        &labels,
        "errand",
        &[],
        false,
        |_| Some(Ok("https://any.example/".into()))
    ));

    let _ = agent::take_tabs(space);
}
