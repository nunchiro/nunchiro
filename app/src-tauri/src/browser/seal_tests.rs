//! Isolation tests for sealed agent browser views, explicit constructors, and the single rollback path.
use super::constructors::{
    BoundAgentView, OwnerView, SealedAgentView, bound_store_id, legacy_shared_view,
    raw_you_store_id, refuse_you_store, sealed_store_id, you_store_id,
};
use super::view::{AgentDefault, BUILT_IN, Profiles, ViewKind};
use super::{agent, view};
use serde_json::json;

#[test]
fn unpicked_agent_space_is_sealed_on_new_install() {
    let f = json!({
        "browser.agent_default": "sealed",
    });
    let p = Profiles::from_features(&f);
    assert_eq!(p.agent_default, AgentDefault::Sealed);
    assert_eq!(p.resolve_agent(None).unwrap(), ViewKind::Sealed);
    // Even if an old pick pointed at the built-in store, sealing refuses to share it.
    assert_eq!(p.resolve_agent(Some(BUILT_IN)).unwrap(), ViewKind::Sealed);
    // Tampered unknown values fail closed to Sealed.
    for bad in [
        json!({"browser.agent_default": "none"}),
        json!({"browser.agent_default": true}),
        json!({"browser.agent_default": 42}),
    ] {
        let p = Profiles::from_features(&bad);
        assert_eq!(p.agent_default, AgentDefault::Sealed);
        assert_eq!(p.resolve_agent(None).unwrap(), ViewKind::Sealed);
    }
}

#[test]
fn existing_named_pick_is_kept() {
    let f = json!({
        "browser.agent_default": "sealed",
        "browser.profiles": {
            "default": "default",
            "list": [
                {"id": "work", "name": "Work"},
                {"id": "ops", "name": "Ops"},
            ],
        },
        "browser.space_profiles": [["s-work", "work"], ["s-gone", "removed"]],
    });
    let p = Profiles::from_features(&f);
    assert_eq!(
        p.resolve_agent(p.pick_of("s-work")).unwrap(),
        ViewKind::Bound("work".into())
    );
    assert_eq!(
        p.resolve_agent(Some("ops")).unwrap(),
        ViewKind::Bound("ops".into())
    );
    // Unpicked spaces still stay sealed when the default profile is built-in.
    assert_eq!(
        p.resolve_agent(p.pick_of("s-new")).unwrap(),
        ViewKind::Sealed
    );
    // A removed named profile still errors instead of falling back.
    assert_eq!(
        p.resolve_agent(p.pick_of("s-gone")).unwrap_err(),
        view::PROFILE_GONE
    );
    // If the owner explicitly made a named profile the default, unpicked spaces follow that named profile.
    let named_default = Profiles::from_features(&json!({
        "browser.agent_default": "sealed",
        "browser.profiles": {
            "default": "work",
            "list": [{"id": "work", "name": "Work"}],
        },
    }));
    assert_eq!(
        named_default.resolve_agent(None).unwrap(),
        ViewKind::Bound("work".into())
    );
}

#[test]
fn agent_views_refuse_you_store_by_equality() {
    let url = view::normalize("https://example.com").unwrap();
    let you = you_store_id();
    let raw_you = raw_you_store_id();

    assert!(refuse_you_store(you).is_err());
    assert!(refuse_you_store(raw_you).is_err());

    // Every agent constructor refuses the owner's store across open, new tab, popup, takeover, and restart labels.
    for path in ["open", "new-tab", "popup", "takeover", "restart"] {
        let lbl = format!("browser-test-{path}");
        assert!(
            SealedAgentView::builder(&lbl, url.clone(), you).is_err(),
            "SealedAgentView must refuse you_store_id on {path}"
        );
        assert!(
            SealedAgentView::builder(&lbl, url.clone(), raw_you).is_err(),
            "SealedAgentView must refuse raw_you_store_id on {path}"
        );
        assert!(
            BoundAgentView::builder(&lbl, url.clone(), BUILT_IN).is_err(),
            "BoundAgentView must refuse built-in profile on {path}"
        );
        assert!(
            bound_store_id(BUILT_IN).is_err(),
            "bound_store_id must refuse built-in profile on {path}"
        );
        // Valid random sealed store and valid named profile succeed and never equal the owner's store.
        let sid = sealed_store_id().unwrap();
        assert_ne!(sid, you);
        assert_ne!(sid, raw_you);
        assert!(SealedAgentView::builder(&lbl, url.clone(), sid).is_ok());
        let bid = bound_store_id("work").unwrap();
        assert_ne!(bid, you);
        assert_ne!(bid, raw_you);
        assert!(BoundAgentView::builder(&lbl, url.clone(), "work").is_ok());
    }
    // Two sealed spaces always generate distinct store identifiers.
    assert_ne!(sealed_store_id().unwrap(), sealed_store_id().unwrap());
    // OwnerView is allowed to mount the built-in store.
    let _owner = OwnerView::builder("browser-you", url, BUILT_IN);
}

#[test]
fn rollback_mounts_you_store_through_one_path_only() {
    let url = view::normalize("https://example.com").unwrap();
    // Refused when sealed; allowed only on explicit built-in rollback.
    assert!(legacy_shared_view("browser-s1", url.clone(), AgentDefault::Sealed).is_err());
    assert!(legacy_shared_view("browser-s1", url, AgentDefault::BuiltIn).is_ok());

    // Existing install (absent key) or explicit "built-in" resolves to LegacyShared.
    for features in [json!({}), json!({"browser.agent_default": "built-in"})] {
        let p = Profiles::from_features(&features);
        assert_eq!(p.agent_default, AgentDefault::BuiltIn);
        assert_eq!(p.resolve_agent(None).unwrap(), ViewKind::LegacyShared);
    }

    // Source boundary check: no browser module outside constructors.rs calls `.data_store_identifier(` directly.
    for (name, src) in [
        ("mod.rs", include_str!("mod.rs")),
        ("agent.rs", include_str!("agent.rs")),
        ("selftest.rs", include_str!("selftest.rs")),
    ] {
        let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(
            !prod.contains(".data_store_identifier("),
            "{name} must construct views through constructors.rs, not call data_store_identifier directly"
        );
        assert!(
            !prod.contains("WebviewBuilder::new("),
            "{name} must construct views through constructors.rs, not call WebviewBuilder::new directly"
        );
    }
    let constructors = include_str!("constructors.rs");
    let prod = constructors
        .split("#[cfg(test)]")
        .next()
        .unwrap_or(constructors);
    assert_eq!(
        prod.matches("pub fn legacy_shared_view(").count(),
        1,
        "exactly one rollback function may mount the owner store for an agent"
    );
}

#[test]
fn you_space_still_refuses_verbs() {
    for space in [agent::YOU, "you:a1", "you:tab99", ""] {
        assert!(
            agent::refuse_you(space).is_err(),
            "space={space:?} must be refused for agent verbs"
        );
    }
    assert!(agent::refuse_you("s1").is_ok());
}
