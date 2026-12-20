//! Owner acknowledgement bound to the installation and canonical project.
use super::{Team, reach};
use crate::{library::scan::sha256_hex, store};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Delegation {
    pub enabled: bool,
    pub soul_ack: String,
    pub project: PathBuf,
    pub install: PathBuf,
}
impl Delegation {
    pub(crate) fn check(
        &self,
        home: &Path,
        project: &Path,
        bot_project: Option<&Path>,
        private: bool,
        soul: &[u8],
    ) -> Result<(), String> {
        let Some(place) = bot_project else {
            return Err("home_bot".into());
        };
        if private {
            return Err("private_bot".into());
        }
        if !self.enabled {
            return Err("delegation_disabled".into());
        }
        if self.install != home || self.project != project || place != project {
            return Err("delegation_binding".into());
        }
        if self.soul_ack != sha256_hex(soul) {
            return Err("soul_changed".into());
        }
        Ok(())
    }
}

pub(crate) fn soul(home: &Path, project: &Path, id: &str) -> Result<Vec<u8>, String> {
    if !store::valid_id(id) {
        return Err("delegation_binding".into());
    }
    let home = home.canonicalize().map_err(|_| "delegation_binding")?;
    let team = Team::open(&home);
    let (bot, _) = team.seat(id)?;
    let dir = home.join("team").join(id);
    if dir.canonicalize().ok().as_ref() != Some(&dir) || crate::home_lock::in_home(&home, project) {
        return Err("delegation_binding".into());
    }
    if bot.lead && bot.project.is_some() {
        return Err("delegation_binding".into());
    }
    if bot.project.is_none() {
        return Err("home_bot".into());
    }
    let private = reach::load(&home, id)?
        .is_some_and(|r| r.private || r.hands || matches!(r.web, crate::caps::WebReach::Named(_)))
        || has_profile(&home, id)?;
    if private {
        return Err("private_bot".into());
    }
    let bytes =
        store::read_regular(&dir.join("delegation.json")).map_err(|_| "delegation_disabled")?;
    let ack: Delegation = serde_json::from_slice(&bytes).map_err(|_| "delegation_disabled")?;
    let soul = store::read_regular(&team.soul(id)).map_err(|_| "soul_changed")?;
    ack.check(&home, project, bot.project.as_deref(), private, &soul)?;
    Ok(soul)
}

fn has_profile(home: &Path, id: &str) -> Result<bool, String> {
    #[derive(Deserialize)]
    struct Bindings {
        #[serde(default)]
        features: std::collections::BTreeMap<String, serde_json::Value>,
    }
    let bytes = match store::read_settings(&home.join("settings.json")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err("delegation_binding".into()),
    };
    let settings: Bindings = serde_json::from_slice(&bytes).map_err(|_| "delegation_binding")?;
    Ok(crate::browser::stored_bot_profiles(&settings.features).contains_key(id))
}
