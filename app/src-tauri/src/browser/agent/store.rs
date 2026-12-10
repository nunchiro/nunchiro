//! Per-space agent store lifecycle, generation guards, and stale-legacy checks.
use super::*;

/// Returns true if the space holds a legacy-shared owner store and the core is no longer
/// explicitly in `"built-in"` mode (failing closed when core settings cannot be read).
pub(in crate::browser) fn is_stale_legacy(
    store: Option<&SpaceStore>,
    agent_default: Result<view::AgentDefault, String>,
) -> bool {
    matches!(store, Some(SpaceStore::LegacyShared))
        && !agent_default.is_ok_and(|d| d == view::AgentDefault::BuiltIn)
}

fn acquire_agent_store(
    space: &str,
    picked: Option<&str>,
    job_profile: Option<&view::ProfileRef>,
    read_default: &impl Fn() -> Result<view::AgentDefault, String>,
    check_bound: &impl Fn(&constructors::BoundProfile) -> Result<(), String>,
    allocate: impl FnOnce(&str, Option<&str>) -> Result<constructors::AllocatedStore, String>,
    record_sealed: impl FnOnce([u8; 16]),
) -> Result<(SpaceStore, view::AgentDefault, u64), String> {
    let _held = profiles_lock();
    let existing = with_space(space, |s| (s.store.clone(), s.store_gen));
    match existing {
        (Some(st), _) if job_profile.is_some() => {
            let pref = job_profile.expect("checked above");
            match st {
                SpaceStore::Bound(mut bp) if bp.id == pref.id && bp.epoch == Some(pref.epoch) => {
                    bp.hosts = pref.hosts.clone();
                    check_bound(&bp)?;
                    let store_gen = with_space(space, |s| {
                        if let Some(SpaceStore::Bound(cur)) = s.store.as_mut() {
                            cur.hosts = pref.hosts.clone();
                        }
                        s.holders = s.holders.saturating_add(1);
                        s.store_gen
                    });
                    Ok((SpaceStore::Bound(bp), view::AgentDefault::Sealed, store_gen))
                }
                _ => Err(format!(
                    "{} browser space store does not match bot profile {:?} (epoch {}); reopen this space",
                    view::PROFILE_REVOKED_PREFIX,
                    pref.id,
                    pref.epoch
                )),
            }
        }
        (Some(SpaceStore::LegacyShared), _) => {
            let d = read_default()?;
            if d != view::AgentDefault::BuiltIn {
                return Err(
                    "agent browsers are sealed; reopen this space to use a sealed browser".into(),
                );
            }
            let store_gen = with_space(space, |s| {
                s.holders = s.holders.saturating_add(1);
                s.store_gen
            });
            Ok((SpaceStore::LegacyShared, d, store_gen))
        }
        (Some(SpaceStore::Bound(bp)), _) => {
            if bp.epoch.is_some() {
                check_bound(&bp)?;
            }
            let store_gen = with_space(space, |s| {
                s.holders = s.holders.saturating_add(1);
                s.store_gen
            });
            Ok((SpaceStore::Bound(bp), view::AgentDefault::Sealed, store_gen))
        }
        (Some(st), _) => {
            let store_gen = with_space(space, |s| {
                s.holders = s.holders.saturating_add(1);
                s.store_gen
            });
            Ok((st, view::AgentDefault::Sealed, store_gen))
        }
        (None, _) => {
            let alloc = allocate(space, picked)?;
            let store = alloc.store.clone();
            let agent_default = alloc.agent_default;
            let store_gen = with_space(space, |s| {
                s.profile = store
                    .profile_id()
                    .map(str::to_string)
                    .or_else(|| alloc.saved.clone());
                s.store = Some(store.clone());
                s.store_gen = s.store_gen.wrapping_add(1);
                s.holders = 1;
                s.pending_alloc = Some(alloc);
                s.store_gen
            });
            // Mark live in SPACES *before* recording on disk so startup cleanup never sweeps a live store.
            if let Some(id) = store.sealed_id() {
                record_sealed(id);
            }
            Ok((store, agent_default, store_gen))
        }
    }
}

fn release_agent_holder(
    space: &str,
    store: &SpaceStore,
    expected_gen: u64,
) -> Option<constructors::AllocatedStore> {
    with_space(space, |s| {
        if s.store_gen != expected_gen || s.store.as_ref() != Some(store) {
            return None;
        }
        s.holders = s.holders.saturating_sub(1);
        if s.holders == 0 {
            s.profile = None;
            s.store = None;
            s.store_gen = s.store_gen.wrapping_add(1);
            return s.pending_alloc.take();
        }
        None
    })
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(in crate::browser) fn with_agent_store_with<T>(
    space: &str,
    picked: Option<&str>,
    read_default: impl Fn() -> Result<view::AgentDefault, String>,
    allocate: impl FnOnce(&str, Option<&str>) -> Result<constructors::AllocatedStore, String>,
    record_sealed: impl FnOnce([u8; 16]),
    rollback: impl FnOnce(&str, constructors::AllocatedStore),
    build: impl FnOnce(&SpaceStore, view::AgentDefault) -> Result<T, String>,
    discard: impl FnOnce(T, &SpaceStore),
    tab_label: Option<&str>,
) -> Result<T, String> {
    with_agent_store_checked(
        space,
        picked,
        None,
        read_default,
        |_| Ok(()),
        allocate,
        record_sealed,
        rollback,
        build,
        discard,
        tab_label,
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::browser) fn with_agent_store_checked<T>(
    space: &str,
    picked: Option<&str>,
    job_profile: Option<&view::ProfileRef>,
    read_default: impl Fn() -> Result<view::AgentDefault, String>,
    check_bound: impl Fn(&constructors::BoundProfile) -> Result<(), String>,
    allocate: impl FnOnce(&str, Option<&str>) -> Result<constructors::AllocatedStore, String>,
    record_sealed: impl FnOnce([u8; 16]),
    rollback: impl FnOnce(&str, constructors::AllocatedStore),
    build: impl FnOnce(&SpaceStore, view::AgentDefault) -> Result<T, String>,
    discard: impl FnOnce(T, &SpaceStore),
    tab_label: Option<&str>,
) -> Result<T, String> {
    let (store, agent_default, expected_gen) = acquire_agent_store(
        space,
        picked,
        job_profile,
        &read_default,
        &check_bound,
        allocate,
        record_sealed,
    )?;
    match build(&store, agent_default) {
        Ok(wv) => {
            let (accepted, rollback_alloc, reason) = {
                let _held = profiles_lock();
                let legacy_ok = !matches!(store, SpaceStore::LegacyShared)
                    || read_default().is_ok_and(|d| d == view::AgentDefault::BuiltIn);
                let bound_err = match &store {
                    SpaceStore::Bound(bp) if bp.epoch.is_some() => check_bound(bp).err(),
                    _ if job_profile.is_some() => Some(format!(
                        "{} browser space store does not match bot profile",
                        view::PROFILE_REVOKED_PREFIX
                    )),
                    _ => None,
                };
                let committed = legacy_ok
                    && bound_err.is_none()
                    && with_space(space, |s| {
                        if s.store_gen != expected_gen || s.store.as_ref() != Some(&store) {
                            return false;
                        }
                        s.pending_alloc = None;
                        if let Some(label) = tab_label {
                            s.tabs.push(label.to_string());
                            s.current = s.tabs.len() - 1;
                            s.moved = None;
                        }
                        true
                    });
                if committed {
                    (true, None, String::new())
                } else {
                    let alloc = release_agent_holder(space, &store, expected_gen);
                    let msg = if let Some(err) = bound_err {
                        err
                    } else if !legacy_ok {
                        "agent browsers are sealed; reopen this space to use a sealed browser"
                            .to_string()
                    } else {
                        "browser space was reset while opening view".to_string()
                    };
                    (false, alloc, msg)
                }
            };
            if accepted {
                return Ok(wv);
            }
            if let Some(alloc) = rollback_alloc {
                rollback(space, alloc);
            }
            discard(wv, &store);
            Err(reason)
        }
        Err(e) => {
            let alloc = {
                let _held = profiles_lock();
                release_agent_holder(space, &store, expected_gen)
            };
            if let Some(alloc) = alloc {
                rollback(space, alloc);
            }
            Err(e)
        }
    }
}

/// Resolves an agent space's store (`Sealed`, `Bound`, or `LegacyShared`), verifying generation and
/// `agent_default` after build so concurrent `forget` or sealing can never leave a stale view open.
pub(super) fn with_agent_store_for<T>(
    space: &str,
    picked: Option<&str>,
    job_profile: Option<&view::ProfileRef>,
    tab_label: Option<&str>,
    build: impl FnOnce(&SpaceStore, view::AgentDefault) -> Result<T, String>,
    discard: impl FnOnce(T, &SpaceStore),
) -> Result<T, String> {
    with_agent_store_checked(
        space,
        picked,
        job_profile,
        || view::Profiles::read().map(|p| p.agent_default),
        |bp| {
            let p = view::Profiles::read()?;
            if p.is_bot_binding_live(&bp.id, bp.epoch.unwrap_or(0)) {
                Ok(())
            } else {
                Err(format!(
                    "{} browser profile binding for {:?} was revoked while opening view",
                    view::PROFILE_REVOKED_PREFIX,
                    bp.id
                ))
            }
        },
        |s, pk| constructors::allocate_agent_store_for(s, pk, job_profile),
        constructors::record_sealed_store,
        constructors::rollback_agent_store,
        build,
        discard,
        tab_label,
    )
}

#[cfg(test)]
pub(in crate::browser) fn test_space_state(space: &str) -> (Option<SpaceStore>, Vec<String>) {
    with_space(space, |s| (s.store.clone(), s.tabs.clone()))
}

#[cfg(test)]
pub(in crate::browser) fn test_seed_store(space: &str, store: SpaceStore, tab: &str) {
    with_space(space, |s| {
        s.store = Some(store);
        s.tabs = vec![tab.to_string()];
        s.store_gen = s.store_gen.wrapping_add(1);
        s.holders = 1;
        s.pending_alloc = None;
    });
}
