//! An app that is not on the owner's list yet: the helper reads who signed it, the owner answers one card, and that Yes
//! puts the app on the list and gives the lease.
use super::allowlist::{AllowlistStore, format_policy_refusal, no_browser};
use super::step::HandsLeaseTarget;
use super::{HandsCaller, broker, latch, stage, verbs};
use nunchiro_safety::{
    APPLE_PLATFORM_TEAM_ID, AllowedAppEntry, AppIdentity, HandsPolicyRefusal, check_hard_denylist,
    is_personal_browser, validate_allowlist_entry,
};
use nunchiro_wire::HandsRefusalCode;
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;

const IDENTIFY_WAIT: Duration = Duration::from_secs(10);

/// What the helper read from the app's verified code signature.
#[derive(Debug, Deserialize)]
struct AppId {
    bundle_id: String,
    team_id: String,
    #[serde(default)]
    app_name: Option<String>,
    #[serde(default)]
    maker: Option<String>,
    #[serde(default)]
    electron: bool,
    #[serde(default)]
    browser: bool,
}

/// What a lease card for `bundle_id` is about: the owner's record of the app, or the app itself on its first use.
pub(super) fn lease_target(
    home: &Path,
    caller: &HandsCaller,
    session_id: &str,
    bundle_id: &str,
) -> Result<HandsLeaseTarget, String> {
    let known = AllowlistStore::with_lock(home, |store| Ok(store.known(bundle_id)?.cloned()))?;
    let Some(record) = known else {
        // The helper has to run for this, and after a Stop only the owner's own Yes starts it.
        let covered = latch::covers(home, session_id, bundle_id);
        if latch::all_stopped(home) || (covered && !broker::for_home(home).status().available) {
            return Err(latch::stopped());
        }
        caller.door.check_app(bundle_id, false)?;
        return identify(home, bundle_id);
    };
    let (permit, _) = verbs::permit_for(home, caller, bundle_id)?;
    Ok(HandsLeaseTarget {
        bundle_id: permit.bundle_id().to_string(),
        team_id: permit.team_id().to_string(),
        app_name: record.app_name,
        profile: super::autonomy::profile_now(home, &record.bundle_id),
        maker: record.maker,
        ..HandsLeaseTarget::default()
    })
}

/// Asks the helper who `bundle_id` is. Refuses what no card may offer, now with the app's real name and signer.
pub(super) fn identify(home: &Path, bundle_id: &str) -> Result<HandsLeaseTarget, String> {
    stage::ensure_helper_running(home);
    let raw = broker::for_home(home).run_with_min_protocol(
        "app_identify",
        serde_json::json!({ "bundle_id": bundle_id.trim() }),
        verbs::HANDS_ACT_PROTOCOL,
        IDENTIFY_WAIT,
    )?;
    let unsure = || {
        HandsRefusalCode::AppNotAllowed
            .format("Nunchiro could not verify who made this app, so it is not offered")
    };
    let app: AppId = serde_json::from_value(raw).map_err(|_| unsure())?;
    if !app.bundle_id.eq_ignore_ascii_case(bundle_id.trim()) {
        return Err(unsure());
    }
    let apple = app.team_id == APPLE_PLATFORM_TEAM_ID;
    let id = AppIdentity {
        bundle_id: Some(&app.bundle_id),
        team_id: (!apple).then_some(app.team_id.as_str()),
        app_name: app.app_name.as_deref(),
        executable_name: None,
        is_apple_platform: apple,
    };
    if let Some(cat) = check_hard_denylist(&id) {
        return Err(format_policy_refusal(HandsPolicyRefusal::HardDenied(cat)));
    }
    if app.browser || is_personal_browser(&id) {
        return Err(no_browser());
    }
    let target = HandsLeaseTarget {
        bundle_id: app.bundle_id,
        team_id: app.team_id,
        app_name: app.app_name,
        maker: app.maker,
        first_use: true,
        electron: app.electron,
        ..HandsLeaseTarget::default()
    };
    validate_allowlist_entry(&entry(&target)).map_err(format_policy_refusal)?;
    Ok(target)
}

fn entry(target: &HandsLeaseTarget) -> AllowedAppEntry {
    AllowedAppEntry {
        bundle_id: target.bundle_id.clone(),
        team_id: target.team_id.clone(),
        electron: target.electron,
        allow_browser: false,
    }
}

/// The card waited up to 30 minutes: the app on this Mac must still be the one the owner read about.
pub(crate) fn same_app(home: &Path, bundle_id: &str, team_id: &str) -> Result<(), String> {
    let now = identify(home, bundle_id)?;
    if now.team_id == team_id {
        return Ok(());
    }
    Err(HandsRefusalCode::AppNotAllowed
        .format("this app changed since the card was shown, so nothing was allowed"))
}

pub(crate) fn listed(home: &Path, bundle_id: &str) -> bool {
    AllowlistStore::with_lock(home, |store| Ok(store.known(bundle_id)?.is_some())).unwrap_or(false)
}

/// Puts the app of a first-use card on the owner's list, or one added without a card (`text_off`). `false`: it is there
/// already.
pub(crate) fn allow(
    home: &Path,
    target: &HandsLeaseTarget,
    text_off: bool,
    now_ms: u64,
) -> Result<bool, String> {
    AllowlistStore::with_lock(home, |store| {
        if store.known(&target.bundle_id)?.is_some() {
            return Ok(false);
        }
        let (name, maker) = (target.app_name.clone(), target.maker.clone());
        store.allow_named(entry(target), name, maker, text_off, now_ms)?;
        Ok(true)
    })
}

/// Takes back an `allow` whose lease was not given: the owner's Yes was for both.
pub(crate) fn undo(home: &Path, bundle_id: &str, now_ms: u64) {
    let undone = AllowlistStore::with_lock(home, |store| store.revoke(bundle_id, now_ms));
    if let Err(e) = undone {
        eprintln!("hands: {bundle_id} stays on the list without a lease: {e}");
    }
}
