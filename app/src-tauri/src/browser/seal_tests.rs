//! Isolation tests for sealed agent browser views, explicit constructors, and the single rollback path.
use super::constructors::{
    AllocatedStore, BoundAgentView, OwnerView, SEALED_STORES_MAX, SealedAgentView, SpaceStore,
    bound_store_id, hex_encode, legacy_shared_view, protected_profile_stores_from,
    raw_you_store_id, read_ids, refuse_you_store, remove_and_unrecord_sealed, sealed_store_id,
    write_ids, you_store_id,
};
use super::view::{AgentDefault, BUILT_IN, Profiles, ViewKind};
use super::{agent, view};
use serde_json::json;
use std::cell::Cell;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nunchiro-app-seal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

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
        ("agent/store.rs", include_str!("agent/store.rs")),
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

#[test]
fn mid_build_forget_rejects_and_closes_legacy_tab() {
    let space = "space-mid-build-forget";
    let tab1 = agent::tab_label(space, 1);
    let tab2 = agent::tab_label(space, 2);
    agent::test_seed_store(space, SpaceStore::LegacyShared, &tab1);

    let mode = Cell::new(AgentDefault::BuiltIn);
    let closed = Cell::new(false);
    let res = agent::with_agent_store_with(
        space,
        None,
        || Ok(mode.get()),
        |_, _| unreachable!("store is already LegacyShared"),
        |_| {},
        |_, _| {},
        |store, default| {
            assert_eq!(*store, SpaceStore::LegacyShared);
            assert_eq!(default, AgentDefault::BuiltIn);
            // Owner switches to sealed and browser_close_legacy_agent_views calls forget(space) mid-build.
            mode.set(AgentDefault::Sealed);
            let taken = agent::take_tabs(space);
            assert_eq!(taken, vec![tab1.clone()]);
            Ok("legacy-tab-2")
        },
        |wv, _| {
            assert_eq!(wv, "legacy-tab-2");
            closed.set(true);
        },
        Some(&tab2),
    );
    assert!(
        res.is_err(),
        "in-flight legacy tab build must be rejected after concurrent forget"
    );
    assert!(
        closed.get(),
        "newly built legacy tab must be closed immediately on rejection"
    );
    let (store, tabs) = agent::test_space_state(space);
    assert_eq!(store, None);
    assert!(
        tabs.is_empty(),
        "rejected tab must not be inserted into s.tabs with s.store == None"
    );
}

#[test]
fn mid_build_seal_switch_without_forget_rejects_legacy_view() {
    let space = "space-mid-build-seal-only";
    let tab1 = agent::tab_label(space, 1);
    let tab2 = agent::tab_label(space, 2);
    agent::test_seed_store(space, SpaceStore::LegacyShared, &tab1);

    let mode = Cell::new(AgentDefault::BuiltIn);
    let closed = Cell::new(false);
    let res = agent::with_agent_store_with(
        space,
        None,
        || Ok(mode.get()),
        |_, _| unreachable!("store is already LegacyShared"),
        |_| {},
        |_, _| {},
        |_, _| {
            // Setting flips to Sealed mid-build before forget runs.
            mode.set(AgentDefault::Sealed);
            Ok("legacy-tab-2")
        },
        |_, _| closed.set(true),
        Some(&tab2),
    );
    assert!(
        res.is_err(),
        "legacy tab build must be rejected if agent_default switched to Sealed mid-build"
    );
    assert!(closed.get());
    let (_, tabs) = agent::test_space_state(space);
    assert!(!tabs.contains(&tab2));
    let _ = agent::take_tabs(space);
}

#[test]
fn failed_concurrent_open_does_not_clobber_live_show_store() {
    let space = "space-rollback-race";
    let _ = agent::take_tabs(space);
    let id = sealed_store_id().unwrap();
    let rolled_back = Cell::new(false);
    let res: Result<&str, String> = agent::with_agent_store_with(
        space,
        None,
        || Ok(AgentDefault::Sealed),
        |_, _| {
            Ok(AllocatedStore {
                store: SpaceStore::Sealed(id),
                agent_default: AgentDefault::Sealed,
                before: None,
                saved: None,
            })
        },
        |_| {},
        |_, _| rolled_back.set(true),
        |_, _| {
            // Concurrent browser_show succeeds on the same space while this first open is still in flight.
            let show_res = agent::with_agent_store_with(
                space,
                None,
                || Ok(AgentDefault::Sealed),
                |_, _| unreachable!("store already allocated"),
                |_| {},
                |_, _| {},
                |store, _| {
                    assert_eq!(*store, SpaceStore::Sealed(id));
                    Ok("live-show-view")
                },
                |_, _| {},
                None,
            );
            assert_eq!(show_res.unwrap(), "live-show-view");
            Err("duplicate webview label".into())
        },
        |_, _| {},
        None,
    );
    assert!(res.is_err());
    assert!(
        !rolled_back.get(),
        "failed open must not roll back a store held by a live concurrent view"
    );
    let (store, _) = agent::test_space_state(space);
    assert_eq!(
        store,
        Some(SpaceStore::Sealed(id)),
        "live browser_show view must keep its store binding"
    );
    let _ = agent::take_tabs(space);
}

#[test]
fn sealed_store_is_marked_live_before_recorded_on_disk() {
    let space = "space-live-before-record";
    let _ = agent::take_tabs(space);
    let id = sealed_store_id().unwrap();
    let saw_live = Cell::new(false);
    let res = agent::with_agent_store_with(
        space,
        None,
        || Ok(AgentDefault::Sealed),
        |_, _| {
            Ok(AllocatedStore {
                store: SpaceStore::Sealed(id),
                agent_default: AgentDefault::Sealed,
                before: None,
                saved: None,
            })
        },
        |recorded| {
            assert_eq!(recorded, id);
            saw_live.set(agent::live_sealed_stores().contains(&id));
        },
        |_, _| {},
        |_, _| Ok(()),
        |_, _| {},
        None,
    );
    assert!(res.is_ok());
    assert!(
        saw_live.get(),
        "sealed store must be visible in live_sealed_stores() before being recorded to disk"
    );
    let _ = agent::take_tabs(space);
}

#[test]
fn stale_legacy_check_fails_closed_when_core_read_errors() {
    assert!(
        agent::is_stale_legacy(
            Some(&SpaceStore::LegacyShared),
            Err("core unreachable".into())
        ),
        "refuse_stale_legacy must fail closed when Profiles::read() errors"
    );
    assert!(agent::is_stale_legacy(
        Some(&SpaceStore::LegacyShared),
        Ok(AgentDefault::Sealed)
    ));
    assert!(!agent::is_stale_legacy(
        Some(&SpaceStore::LegacyShared),
        Ok(AgentDefault::BuiltIn)
    ));
    let id = sealed_store_id().unwrap();
    assert!(!agent::is_stale_legacy(
        Some(&SpaceStore::Sealed(id)),
        Err("core unreachable".into())
    ));
}

#[cfg(unix)]
#[test]
fn sealed_registry_refuses_symlink_fifo_and_oversized_file() {
    use std::os::unix::fs::symlink;
    let dir = temp_dir("reg-read-safe");
    let id = sealed_store_id().unwrap();
    let target = dir.join("target.json");
    std::fs::write(&target, serde_json::to_vec(&vec![hex_encode(id)]).unwrap()).unwrap();

    // Symlink at browser-sealed-stores.json must be refused (never followed).
    let link = dir.join("browser-sealed-stores.json");
    symlink(&target, &link).unwrap();
    assert!(
        read_ids(&link).is_empty(),
        "read_ids must refuse symlinked registry file"
    );
    std::fs::remove_file(&link).unwrap();

    // Oversized file (> 64 KiB) must be refused.
    let mut big = Vec::with_capacity(70 * 1024);
    big.extend_from_slice(b"[\"");
    big.extend_from_slice(hex_encode(id).as_bytes());
    big.extend_from_slice(b"\"");
    while big.len() < 70 * 1024 {
        big.extend_from_slice(b",\"00000000000000000000000000000001\"");
    }
    big.push(b']');
    std::fs::write(&link, &big).unwrap();
    assert!(
        read_ids(&link).is_empty(),
        "read_ids must refuse oversized registry file"
    );
    std::fs::remove_file(&link).unwrap();

    // FIFO must be refused immediately without blocking.
    let c_path = std::ffi::CString::new(link.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
    assert!(
        read_ids(&link).is_empty(),
        "read_ids must refuse FIFO without blocking"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn sealed_registry_write_ignores_tmp_symlink_and_retains_newest_at_cap() {
    use std::os::unix::fs::symlink;
    let dir = temp_dir("reg-write-safe");
    let victim = dir.join("victim.json");
    std::fs::write(&victim, b"keep-me").unwrap();
    let reg = dir.join("browser-sealed-stores.json");
    let fixed_tmp = reg.with_extension("json.tmp");
    symlink(&victim, &fixed_tmp).unwrap();

    let id1 = sealed_store_id().unwrap();
    write_ids(&reg, &[id1]);
    assert_eq!(
        std::fs::read(&victim).unwrap(),
        b"keep-me",
        "write_ids must never overwrite symlink target at .json.tmp"
    );
    assert!(
        !std::fs::symlink_metadata(&reg)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(read_ids(&reg), vec![id1]);

    // When capping at SEALED_STORES_MAX, retain the NEWEST IDs instead of dropping the tail.
    let mut ids = Vec::with_capacity(SEALED_STORES_MAX + 3);
    for _ in 0..(SEALED_STORES_MAX + 3) {
        ids.push(sealed_store_id().unwrap());
    }
    let newest = *ids.last().unwrap();
    write_ids(&reg, &ids);
    let loaded = read_ids(&reg);
    assert_eq!(loaded.len(), SEALED_STORES_MAX);
    assert!(
        loaded.contains(&newest),
        "write_ids must retain newly appended store IDs at the cap"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn protected_profile_stores_fails_closed_when_settings_unreadable() {
    use std::os::unix::fs::symlink;
    let dir = temp_dir("prot-fail-closed");
    let settings = dir.join("settings.json");

    // Missing settings.json + core unavailable -> Ok(empty) (fresh install).
    assert!(
        protected_profile_stores_from(Err("core down".into()), &settings)
            .unwrap()
            .is_empty()
    );

    // Corrupt settings.json + core unavailable -> Err (fail closed!).
    std::fs::write(&settings, b"{corrupt json").unwrap();
    assert!(
        protected_profile_stores_from(Err("core down".into()), &settings).is_err(),
        "protected_profile_stores must fail closed on corrupt settings.json"
    );

    // Symlinked settings.json + core unavailable -> Err (fail closed!).
    let real = dir.join("real.json");
    std::fs::write(&real, br#"{"features":{}}"#).unwrap();
    std::fs::remove_file(&settings).unwrap();
    symlink(&real, &settings).unwrap();
    assert!(
        protected_profile_stores_from(Err("core down".into()), &settings).is_err(),
        "protected_profile_stores must fail closed on symlinked settings.json"
    );
    std::fs::remove_file(&settings).unwrap();

    // Valid settings.json with named profile -> protects that profile's store.
    std::fs::write(
        &settings,
        br#"{"features":{"browser.profiles":{"default":"default","list":[{"id":"work","name":"Work"}]}}}"#,
    )
    .unwrap();
    let protected = protected_profile_stores_from(Err("core down".into()), &settings).unwrap();
    assert!(protected.contains(&view::store_id("work")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn failed_sealed_store_removal_keeps_record_for_next_startup() {
    let dir = temp_dir("forget-retry");
    let reg = dir.join("browser-sealed-stores.json");
    let id = sealed_store_id().unwrap();
    write_ids(&reg, &[id]);

    let unrecord = |target: [u8; 16]| {
        let mut ids = read_ids(&reg);
        ids.retain(|other| *other != target);
        write_ids(&reg, &ids);
    };

    // Failed WebKit removal must NOT unrecord the sealed store ID.
    let res = remove_and_unrecord_sealed(id, |_| Err("webkit busy".into()), unrecord);
    assert!(res.is_err());
    assert_eq!(
        read_ids(&reg),
        vec![id],
        "failed removal must keep sealed store recorded for next startup cleanup"
    );

    // Succeeding WebKit removal unrecords the ID.
    remove_and_unrecord_sealed(id, |_| Ok(()), unrecord).unwrap();
    assert!(read_ids(&reg).is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}
