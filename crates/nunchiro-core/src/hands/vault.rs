//! The saved sign-ins, as far as the core knows them: names, never a password or the key of a code.
//!
//! The helper keeps them in the Keychain. Every request here comes from the window on this Mac, and no reply of it goes
//! to a session. The core writes none of it to a file or a log.
use super::{broker, latch, signin, stage, steer};
use nunchiro_vocab::{VaultItem, VerifiedPlace};
use nunchiro_wire::{HandsRefusalCode, HandsReply, HandsReq};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The helper that keeps sign-ins and fills them.
pub const VAULT_PROTOCOL: u32 = 6;
const LIST_WAIT: Duration = Duration::from_secs(10);
const SHEET_WAIT: Duration = Duration::from_secs(15);
/// The helper ends its Touch ID question after 60 seconds.
const TOUCH_WAIT: Duration = Duration::from_secs(64);

fn run(home: &Path, op: &str, args: Value, wait: Duration) -> Result<Value, String> {
    latch::refuse_all_stopped(home)?;
    stage::ensure_helper_running(home);
    broker::for_home(home)
        .run_with_min_protocol(op, args, VAULT_PROTOCOL, wait)
        // The owner asks again with a click, so no action was lost.
        .map_err(|e| match e == broker::MAY_HAVE_RUN {
            true => HandsRefusalCode::VaultLocked
                .format("not_confirmed: nobody confirmed it with Touch ID in time"),
            false => e,
        })
}

fn items(raw: Value) -> Result<Vec<VaultItem>, String> {
    #[derive(Deserialize)]
    struct Listed {
        items: Vec<VaultItem>,
    }
    serde_json::from_value(raw)
        .map(|l: Listed| l.items)
        .map_err(|_| {
            HandsRefusalCode::EffectBlocked
                .format("Nunchiro Hands sent a list of sign-ins that cannot be read")
        })
}

/// The sign-ins that are good for this place and this session. The helper names them without Touch ID.
pub(crate) fn for_place(
    home: &Path,
    place: &VerifiedPlace,
    session_id: &str,
) -> Result<Vec<VaultItem>, String> {
    if !place.may_fill() {
        return Ok(Vec::new());
    }
    let mut args = json!({
        "expected_bundle_id": place.bundle_id,
        "expected_team_id": place.team_id,
        "session": session_id,
    });
    if let Some(site) = place.web.as_ref().and_then(|w| w.site.as_ref()) {
        args["origin"] = json!(site.origin);
    }
    items(run(home, "vault_list", args, LIST_WAIT)?)
}

/// The owner opens the vault with Touch ID, once for each run of the helper.
pub(crate) fn unlock(home: &Path, item: &str) -> Result<(), String> {
    run(home, "vault_unlock", json!({ "item": item }), TOUCH_WAIT).map(drop)
}

/// What the helper's own window says of itself.
fn sheet(raw: Value) -> Result<HandsReply, String> {
    #[derive(Deserialize)]
    struct Sheet {
        sheet: String,
        state: String,
        #[serde(default)]
        item: Option<VaultItem>,
    }
    let said: Sheet = serde_json::from_value(raw).map_err(|_| {
        HandsRefusalCode::EffectBlocked.format("the window for the password did not open")
    })?;
    Ok(HandsReply::SecretSheet {
        sheet: said.sheet,
        state: said.state,
        item: said.item,
    })
}

/// A request of the window on this Mac; the caller has checked that it is.
pub(super) fn handle(home: &Path, req: HandsReq) -> Result<HandsReply, String> {
    match req {
        HandsReq::SecretSheet {
            session_id,
            bundle_id,
        } => {
            let args = signin::spec(home, &bundle_id, json!({ "session": session_id }))?;
            sheet(run(home, "secret_sheet", args, SHEET_WAIT)?)
        }
        HandsReq::SecretSheetState { sheet: id } => {
            let args = json!({ "sheet": id });
            sheet(run(home, "secret_sheet_state", args, LIST_WAIT)?)
        }
        HandsReq::CodePanel {
            session_id,
            bundle_id,
            item,
        } => {
            if steer::taken_by(home, &session_id, &bundle_id).is_none() {
                return Err(HandsRefusalCode::EffectBlocked
                    .format("a code is shown only while you work in the app yourself"));
            }
            let extra = json!({ "session": session_id, "item": item });
            let args = signin::spec(home, &bundle_id, extra)?;
            let said = run(home, "code_panel", args, TOUCH_WAIT)?;
            if said["shown"] == json!(true) {
                return Ok(HandsReply::Ack);
            }
            Err(HandsRefusalCode::Handoff
                .format("code_not_ready: the code of this moment was used already; try again soon"))
        }
        HandsReq::VaultRemove { id } => {
            run(home, "vault_remove", json!({ "item": id }), TOUCH_WAIT).map(|_| HandsReply::Ack)
        }
        HandsReq::VaultWipe => {
            run(home, "vault_wipe", json!({}), TOUCH_WAIT).map(|_| HandsReply::Ack)
        }
        _ => Ok(HandsReply::VaultList {
            items: items(run(home, "vault_list", json!({}), TOUCH_WAIT)?)?,
        }),
    }
}
