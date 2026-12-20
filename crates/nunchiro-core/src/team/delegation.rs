//! Owner acknowledgement bound to the installation and canonical project.
use super::{Team, reach};
use crate::{library::scan::sha256_hex, store};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Delegation {
    pub reviews_only: bool,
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
    load(home, project, id).map(|(soul, _)| soul)
}
pub(crate) fn load(home: &Path, project: &Path, id: &str) -> Result<(Vec<u8>, bool), String> {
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
    Ok((soul, ack.reviews_only))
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

pub(crate) fn status(home: &Path, id: &str) -> Result<serde_json::Value, String> {
    let home = home.canonicalize().map_err(|_| "delegation_binding")?;
    if !store::valid_id(id) {
        return Err("delegation_binding".into());
    }
    let team = Team::open(&home);
    let (bot, _) = team.seat(id)?;
    let dir = home.join("team").join(id);
    if dir.canonicalize().ok().as_ref() != Some(&dir) {
        return Err("delegation_binding".into());
    }
    let bytes = store::read_regular(&team.soul(id)).map_err(|_| "soul_changed")?;
    let current = sha256_hex(&bytes);
    let ack = store::read_regular(&dir.join("delegation.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Delegation>(&b).ok())
        .unwrap_or_default();
    let active = bot
        .project
        .as_ref()
        .is_some_and(|p| soul(&home, p, id).is_ok());
    let grants = super::grants::load(&home, id)?.unwrap_or_default();
    Ok(serde_json::json!({
        "soul": String::from_utf8_lossy(&bytes),
        "enabled": active,
        "changed": ack.enabled && ack.soul_ack != current,
        "expected": current,
        "project": bot.project,
        "mcp": grants.mcp,
        "recommends": super::bot_skills::list_bot_skill_names(&home.join("team"), id),
    }))
}

pub(crate) fn set(
    home: &Path,
    id: &str,
    project: &Path,
    expected: &str,
    enabled: bool,
) -> Result<serde_json::Value, String> {
    let home = home.canonicalize().map_err(|_| "delegation_binding")?;
    if !store::valid_id(id) {
        return Err("delegation_binding".into());
    }
    let dir = home.join("team").join(id);
    let file = dir.join("delegation.json");
    if dir.canonicalize().ok().as_ref() != Some(&dir) {
        return Err("delegation_binding".into());
    }
    if enabled {
        let info = status(&home, id)?;
        if info["expected"] != expected {
            return Err("soul_changed".into());
        }
        let (bot, _) = Team::open(&home).seat(id)?;
        if bot.lead
            || bot.project.as_deref() != Some(project)
            || project.canonicalize().ok().as_deref() != Some(project)
            || crate::home_lock::in_home(&home, project)
        {
            return Err("delegation_binding".into());
        }
        if reach::load(&home, id)?.is_some_and(|r| {
            r.private || r.hands || matches!(r.web, crate::caps::WebReach::Named(_))
        }) || has_profile(&home, id)?
        {
            return Err("private_bot".into());
        }
        let ack = Delegation {
            reviews_only: true,
            enabled,
            soul_ack: expected.into(),
            install: home.clone(),
            project: project.into(),
        };
        store::atomic_write(
            &file,
            &serde_json::to_vec(&ack).map_err(|_| "delegation_binding")?,
        )?;
    } else {
        match std::fs::remove_file(file) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("delegation_binding".into()),
        }
        if !dir.join("SOUL.md").is_file() {
            return Ok(serde_json::json!({"enabled":false}));
        }
    }
    status(&home, id)
}
