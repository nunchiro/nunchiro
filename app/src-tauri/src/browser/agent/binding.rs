//! Named Bot Profile binding enforcement, allowlist checks, and live view sync for agent spaces.
use tauri::{AppHandle, Manager};

use super::super::constructors::{self, SpaceStore};
use super::super::view;
use super::{SPACES, YOU, is_stale_legacy, nav_state, peek, with_space};

/// Checks whether a URL is allowed to navigate or open inside `space`, enforcing the active
/// Named Profile `hosts` allowlist (including redirects and popups) alongside `view::allowed`.
/// When `was_bound` is true (a view originally created on a `SpaceStore::Bound`), clearing or
/// replacing `s.store` (e.g. concurrent `forget()`) fails closed instead of falling back to `view::allowed`.
pub(in super::super) fn allow_navigation_for_space_checked(
    space: &str,
    url: &tauri::Url,
    was_bound: bool,
) -> Result<(), String> {
    match peek(space, |s| s.store.clone()).flatten() {
        Some(SpaceStore::Bound(bp)) => {
            view::check_host_allowlist(url, &bp.id, &bp.hosts, bp.strict_empty())
        }
        _ if was_bound => Err(format!(
            "{} browser profile binding for this space is no longer active",
            view::PROFILE_REVOKED_PREFIX
        )),
        _ => view::allowed(url),
    }
}

pub(in super::super) fn allow_navigation_for_space(
    space: &str,
    url: &tauri::Url,
) -> Result<(), String> {
    allow_navigation_for_space_checked(space, url, false)
}

pub(super) fn check_url_for_verb(
    space: &str,
    job_profile: Option<&view::ProfileRef>,
    url: &tauri::Url,
) -> Result<(), String> {
    if let Some(pref) = job_profile {
        return view::check_host_allowlist(url, &pref.id, &pref.hosts, true);
    }
    allow_navigation_for_space(space, url)
}

/// Every webview label that may be open for `space`: tab 1 (`view::label(space)`, including
/// owner-opened side-pane views not yet adopted into `s.tabs`) plus all `s.tabs`, deduplicated.
pub(in super::super) fn space_view_labels(space: &str) -> Vec<String> {
    let tab1 = view::label(space);
    let mut labels = vec![tab1];
    if let Some(tabs) = peek(space, |s| s.tabs.clone()) {
        for lbl in tabs {
            if !labels.contains(&lbl) {
                labels.push(lbl);
            }
        }
    }
    labels
}

/// Returns `true` if any existing open webview in `labels` fails `check_host_allowlist`,
/// cannot be read (`Err`), or has an unparseable URL (fail closed).
/// Labels whose webview does not exist (`None`) are skipped.
pub(in super::super) fn tabs_violate_hosts(
    labels: &[String],
    profile_id: &str,
    hosts: &[String],
    strict_empty: bool,
    mut read_url: impl FnMut(&str) -> Option<Result<String, String>>,
) -> bool {
    if hosts.is_empty() && !strict_empty {
        return false;
    }
    labels.iter().any(|lbl| {
        let Some(res) = read_url(lbl) else {
            return false;
        };
        let Ok(raw) = res else {
            return true;
        };
        let Ok(url) = tauri::Url::parse(&raw) else {
            return true;
        };
        view::check_host_allowlist(&url, profile_id, hosts, strict_empty).is_err()
    })
}

fn read_tab_url(app: &AppHandle, space: &str, label: &str) -> Option<Result<String, String>> {
    app.get_webview(label).map(|wv| {
        nav_state(&wv, space).and_then(|v| {
            v["url"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "missing current tab url".to_string())
        })
    })
}

fn active_host_policy(
    space: &str,
    job_profile: Option<&view::ProfileRef>,
) -> Option<(String, Vec<String>, bool)> {
    if let Some(pref) = job_profile {
        return Some((pref.id.clone(), pref.hosts.clone(), true));
    }
    if let Some(SpaceStore::Bound(bp)) = peek(space, |s| s.store.clone()).flatten()
        && (bp.strict_empty() || !bp.hosts.is_empty())
    {
        let strict = bp.strict_empty();
        return Some((bp.id, bp.hosts, strict));
    }
    None
}

/// Verifies that an open webview's current URL satisfies the active Named Profile host allowlist
/// before running non-navigation verbs (snapshot, screenshot, click, fill, select, press, scroll, tab).
pub(super) fn verify_webview_allowed(
    space: &str,
    job_profile: Option<&view::ProfileRef>,
    wv: &tauri::Webview,
) -> Result<(), String> {
    let Some((profile_id, hosts, strict_empty)) = active_host_policy(space, job_profile) else {
        return Ok(());
    };
    let nav = nav_state(wv, space).map_err(|_| {
        format!(
            "{} could not verify current page host for browser profile {profile_id:?}",
            view::OFF_PROFILE_PREFIX
        )
    })?;
    let raw = nav["url"].as_str().ok_or_else(|| {
        format!(
            "{} current page has no URL for browser profile {profile_id:?}",
            view::OFF_PROFILE_PREFIX
        )
    })?;
    let url = tauri::Url::parse(raw).map_err(|_| {
        format!(
            "{} current page URL is invalid for browser profile {profile_id:?}",
            view::OFF_PROFILE_PREFIX
        )
    })?;
    view::check_host_allowlist(&url, &profile_id, &hosts, strict_empty)
}

/// Verifies that every open tab in `space` satisfies the active Named Profile host allowlist.
pub(super) fn verify_all_tabs_allowed(
    app: &AppHandle,
    space: &str,
    job_profile: Option<&view::ProfileRef>,
) -> Result<(), String> {
    let Some((profile_id, hosts, strict_empty)) = active_host_policy(space, job_profile) else {
        return Ok(());
    };
    let labels = space_view_labels(space);
    if tabs_violate_hosts(&labels, &profile_id, &hosts, strict_empty, |lbl| {
        read_tab_url(app, space, lbl)
    }) {
        let _ = super::super::forget(app, space);
        return Err(format!(
            "{} open tab is outside the allowed hosts for browser profile {profile_id:?}; stale view closed",
            view::OFF_PROFILE_PREFIX
        ));
    }
    Ok(())
}

/// Verifies that a bot-bound space's open view and incoming `ProfileRef` still match the core's
/// authoritative `browser.bot_profiles` binding and monotonic `epoch`. Closes stale views fail-closed.
pub(super) fn refuse_stale_binding(
    app: &AppHandle,
    space: &str,
    job_profile: Option<&view::ProfileRef>,
) -> Result<(), String> {
    let existing = peek(space, |s| s.store.clone()).flatten();
    let has_bot_store = existing
        .as_ref()
        .and_then(SpaceStore::bound_profile)
        .is_some_and(|bp| bp.epoch.is_some());
    if job_profile.is_none() && !has_bot_store {
        return Ok(());
    }
    let Some(pref) = job_profile else {
        let _ = super::super::forget(app, space);
        return Err(format!(
            "{} bound browser space cannot run without an active profile binding",
            view::PROFILE_REVOKED_PREFIX
        ));
    };
    let profiles = view::Profiles::read()?;
    if !profiles.is_binding_active(pref) {
        let _ = super::super::forget(app, space);
        return Err(format!(
            "{} browser profile binding for {:?} (epoch {}) was revoked or changed",
            view::PROFILE_REVOKED_PREFIX,
            pref.id,
            pref.epoch
        ));
    }
    if let Some(st) = existing {
        match st {
            SpaceStore::Bound(bp) if bp.id == pref.id && bp.epoch == Some(pref.epoch) => {
                if bp.hosts != pref.hosts {
                    with_space(space, |s| {
                        if let Some(SpaceStore::Bound(cur)) = s.store.as_mut() {
                            cur.hosts = pref.hosts.clone();
                        }
                    });
                    let labels = space_view_labels(space);
                    if tabs_violate_hosts(&labels, &pref.id, &pref.hosts, true, |lbl| {
                        read_tab_url(app, space, lbl)
                    }) {
                        let _ = super::super::forget(app, space);
                        return Err(format!(
                            "{} open tab is outside updated allowed hosts for browser profile {:?}; stale view closed",
                            view::OFF_PROFILE_PREFIX,
                            pref.id
                        ));
                    }
                }
            }
            _ => {
                let _ = super::super::forget(app, space);
                return Err(format!(
                    "{} browser space profile binding changed; stale view closed",
                    view::PROFILE_REVOKED_PREFIX
                ));
            }
        }
    }
    Ok(())
}

/// Synchronizes all open bound views against current `browser.bot_profiles` and `browser.profiles` hosts.
/// Closes any bot-bound view whose binding was revoked, whose epoch advanced, whose `agent_default`
/// rolled back to `"built-in"`, or whose open tab is now outside an updated `hosts` allowlist (or unreadable).
pub(in super::super) fn sync_bound_views(app: &AppHandle) -> Result<usize, String> {
    let bound: Vec<(String, constructors::BoundProfile)> = SPACES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter_map(|(space, s)| {
            if super::super::rules_of(space) == YOU {
                return None;
            }
            s.store
                .as_ref()
                .and_then(SpaceStore::bound_profile)
                .map(|bp| (space.clone(), bp.clone()))
        })
        .collect();
    if bound.is_empty() {
        return Ok(0);
    }
    let profiles = view::Profiles::read()?;
    let mut closed = 0;
    for (space, bp) in bound {
        if let Some(epoch) = bp.epoch {
            if !profiles.is_bot_binding_live(&bp.id, epoch) {
                if super::super::forget(app, &space).is_ok() {
                    closed += 1;
                }
                continue;
            }
            let updated_hosts = profiles.hosts_of(&bp.id).to_vec();
            with_space(&space, |s| {
                if let Some(SpaceStore::Bound(cur)) = s.store.as_mut()
                    && cur.id == bp.id
                    && cur.epoch == Some(epoch)
                {
                    cur.hosts = updated_hosts.clone();
                }
            });
            let labels = space_view_labels(&space);
            if tabs_violate_hosts(&labels, &bp.id, &updated_hosts, true, |lbl| {
                read_tab_url(app, &space, lbl)
            }) && super::super::forget(app, &space).is_ok()
            {
                closed += 1;
            }
        } else {
            let updated_hosts = profiles.hosts_of(&bp.id).to_vec();
            with_space(&space, |s| {
                if let Some(SpaceStore::Bound(cur)) = s.store.as_mut()
                    && cur.id == bp.id
                    && cur.epoch.is_none()
                {
                    cur.hosts = updated_hosts.clone();
                }
            });
            if !updated_hosts.is_empty() {
                let labels = space_view_labels(&space);
                if tabs_violate_hosts(&labels, &bp.id, &updated_hosts, false, |lbl| {
                    read_tab_url(app, &space, lbl)
                }) && super::super::forget(app, &space).is_ok()
                {
                    closed += 1;
                }
            }
        }
    }
    Ok(closed)
}

pub(super) fn refuse_stale_legacy(app: &AppHandle, space: &str) -> Result<(), String> {
    let st = peek(space, |s| s.store.clone()).flatten();
    if is_stale_legacy(st.as_ref(), view::Profiles::read().map(|p| p.agent_default)) {
        let _ = super::super::forget(app, space);
        return Err(
            "agent browsers are now sealed; run `nunchiro browser open <url>` to open a sealed browser".into(),
        );
    }
    Ok(())
}

/// Characters of a page's address an agent's answer may carry.
pub(super) const POPUP_NOTE_MAX: usize = 512;

/// A page-chosen address is data in the agent's answer: capped when stored, quoted here, and never advice on what to do with it.
pub(super) fn with_popup_note(space: &str, what: String) -> String {
    let (popup, refused) = with_space(space, |s| (s.popup.take(), s.popup_refused.take()));
    match (popup, refused) {
        (_, Some(reason)) => format!("{what}; {reason}"),
        (Some(url), None) => {
            format!("{what}; refused a new-window request from the page for: {url:?}")
        }
        (None, None) => what,
    }
}

/// Ticket 307: tells the agent about a refused new window, in the answer of its next verb.
pub(in super::super) fn note_popup(space: &str, url: &str) {
    with_space(space, |s| {
        s.popup = Some(url.chars().take(POPUP_NOTE_MAX).collect());
        s.popup_refused = None;
    });
}

/// Records an off-profile popup refusal so the agent sees the `off_profile:` reason on its next answer.
pub(in super::super) fn note_popup_refused(space: &str, reason: &str) {
    with_space(space, |s| {
        s.popup = None;
        s.popup_refused = Some(reason.chars().take(POPUP_NOTE_MAX).collect());
    });
}

/// The owner acted: whatever the agent had not heard yet is no longer news for it.
pub(in super::super) fn clear_popup_note(space: &str) {
    with_space(space, |s| {
        s.popup = None;
        s.popup_refused = None;
    });
}

/// Stores what the pane's view asked for; true when that differs from what is stored, the only time the window hears of it
/// (a `window.open` loop must not reach the main window per call).
pub(in super::super) fn offer_popup(space: &str, target: Option<String>) -> bool {
    with_space(space, |s| {
        let changed = s.asked.as_ref() != Some(&target);
        s.asked = Some(target);
        changed
    })
}

/// A new page, or the owner dismissed the offer: the next request counts as new, even for the same address.
pub(in super::super) fn clear_offer(space: &str) {
    with_space(space, |s| s.asked = None);
}
