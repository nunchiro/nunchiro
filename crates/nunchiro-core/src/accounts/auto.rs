//! The list "Auto may use" (`accounts.auto`) beside the accounts that are registered on this Mac.
use super::{Account, Agent, NAME, OWN, agent_name, billing, config_home, real_folder, registered};
use crate::{api::AgentKind, store};
use nunchiro_vocab::PoolId;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

/// What a save of the list is refused with while the registry is incomplete: a list written then would drop accounts
/// that nobody turned off.
pub(crate) const INCOMPLETE: &str = "account_list_incomplete";

/// The refusal when no account is on, for the owner to read.
pub(crate) const NOTHING_ON: &str =
    "No account is on for Auto. Turn one on in Settings > Staffing.";

/// The registered accounts, or None when they are not all known: the registry cannot be read, or it was set aside (a
/// file of another version) and none stands in its place. A set-aside file beside a good registry is an old one.
pub(crate) fn whole_registry(home: &Path) -> Option<Vec<(Agent, String)>> {
    let known = registered(home).ok()?;
    let there = home.join(NAME).symlink_metadata().is_ok();
    (there || !store::kept_aside(home, NAME)).then_some(known)
}

/// The settings save check: the owner's list changes only while every account is known.
pub(crate) fn check_save(home: &Path) -> Result<(), String> {
    whole_registry(home)
        .map(drop)
        .ok_or_else(|| INCOMPLETE.into())
}

/// No account of this Mac is on for `Auto`. Only entries with an account count: `openrouter`, `acp:*` and an account
/// that was removed start nothing. With an incomplete registry an entry may have its account, so it counts.
pub(crate) fn nothing_on(home: &Path, features: &BTreeMap<String, Value>) -> bool {
    let on = match billing::auto_list(features) {
        billing::AutoList::Unreadable => return true,
        billing::AutoList::Pools(pools) => pools,
        billing::AutoList::Unset => [Agent::Claude, Agent::Codex]
            .map(|agent| billing::default_pool(features, agent))
            .into(),
    };
    let known = whole_registry(home);
    let has_account = |pool: &PoolId| {
        [Agent::Claude, Agent::Codex].into_iter().any(|agent| {
            let id = pool
                .as_str()
                .strip_prefix(agent_name(agent))
                .and_then(|rest| rest.strip_prefix(':'));
            id.is_some_and(|id| {
                id == OWN
                    || known
                        .as_ref()
                        .is_none_or(|all| all.iter().any(|(a, known)| *a == agent && known == id))
            })
        })
    };
    !on.iter().any(has_account)
}

/// `settings.json` `features` as stored; anything unreadable reads as none.
pub(crate) fn features(home: &Path) -> BTreeMap<String, Value> {
    serde_json::from_value(super::features(home)).unwrap_or_default()
}

/// What a row says beside its sign-in state: how the account pays here, and whether its folder can be read.
pub(super) fn describe(home: &Path, rows: &mut [Account]) {
    let features = features(home);
    for row in rows {
        row.folder_unreadable =
            !row.default && real_folder(home, row.agent, &row.id, false).is_err();
        let kind = match row.agent {
            Agent::Claude => AgentKind::Claude,
            Agent::Codex => AgentKind::Codex,
        };
        let config = if row.default {
            config_home(kind, None)
        } else {
            Some(row.folder.clone())
        };
        row.billing = Some(billing::of(
            &features,
            row.agent,
            &row.id,
            config.as_deref(),
            None,
        ));
    }
}

#[cfg(test)]
#[path = "auto_tests.rs"]
mod tests;
