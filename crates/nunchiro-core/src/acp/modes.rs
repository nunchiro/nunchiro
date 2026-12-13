//! ACP session mode tracking: parses `availableModes` and current mode from `session/new`,
//! `session/load`, `configOptions`, and `session/update`, maps them through `caps::canonical()`
//! (single source of truth), and distinguishes live-switchable modes from launch-only modes.
use crate::api::{
    AcpModeOption, AgentKind, CanonicalMode, ModeState, ModeWalk, PermissionChoice, SkipPermissions,
};
use serde_json::{Value, json};

const MODES_MAX: usize = 64;
const MODE_ID_MAX: usize = 100;

/// How a live ACP mode change is sent to the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ModeSource {
    /// Dedicated ACP v1 `session/set_mode` RPC (`{ sessionId, modeId }`).
    SessionMode,
    /// Session config option (`category == "mode"`) via `session/set_config_option`.
    ConfigOption(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AdvertisedMode {
    pub native_id: String,
    pub canonical: Option<CanonicalMode>,
    pub source: ModeSource,
}

#[derive(Debug, Clone)]
pub(crate) struct ModeTracker {
    advertised: Vec<AdvertisedMode>,
    from_session_modes: bool,
    current: Option<String>,
    in_flight: Option<(CanonicalMode, String)>,
    error: Option<(CanonicalMode, String)>,
    pending_restart: Option<CanonicalMode>,
    supports_skip: bool,
    dirty: bool,
}

impl ModeTracker {
    pub(crate) fn new(supports_skip: bool) -> Self {
        Self {
            advertised: Vec::new(),
            from_session_modes: false,
            current: None,
            in_flight: None,
            error: None,
            pending_restart: None,
            supports_skip,
            dirty: false,
        }
    }

    pub(crate) fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub(crate) fn in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub(crate) fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Parses mode state from `session/new` or `session/load` (`modes` plus fallback `configOptions`).
    pub(crate) fn apply_ready(&mut self, modes: &Value, config: &Value) {
        if let Some((list, current)) = parse_session_modes(modes) {
            self.set_session_modes(list, current);
        }
        self.apply_config(config);
    }

    /// Parses `category == "mode"` from ACP `configOptions` (handshake or `config_option_update`).
    pub(crate) fn apply_config(&mut self, config: &Value) {
        let Some((config_id, current, values)) = parse_config_mode_option(config) else {
            return;
        };
        if let Some(cur) = current
            && self.current.as_deref() != Some(cur.as_str())
        {
            self.current = Some(cur);
            self.dirty = true;
        }
        if !self.from_session_modes {
            let next: Vec<AdvertisedMode> = values
                .into_iter()
                .map(|id| AdvertisedMode {
                    canonical: crate::caps::canonical::from_native(AgentKind::Acp, &id),
                    native_id: id,
                    source: ModeSource::ConfigOption(config_id.clone()),
                })
                .collect();
            if self.advertised != next {
                self.advertised = next;
                self.dirty = true;
            }
        }
    }

    /// Handles ACP `session/update` mode notifications (`current_mode_update`, `available_modes_update`,
    /// `modes_update`). Returns `true` when the update was a mode update.
    pub(crate) fn apply_update(&mut self, u: &Value) -> bool {
        if u["truncated"] == true {
            return false;
        }
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "current_mode_update" => {
                if let Some((list, current)) = parse_session_modes(u)
                    && !list.is_empty()
                {
                    self.set_session_modes(list, current);
                } else if let Some(cur) = current_mode_field(u) {
                    self.set_current(cur);
                }
                true
            }
            "available_modes_update" | "modes_update" => {
                let target = if u["modes"].is_object() {
                    &u["modes"]
                } else {
                    u
                };
                if let Some((list, current)) = parse_session_modes(target) {
                    self.set_session_modes(list, current);
                }
                true
            }
            _ => false,
        }
    }

    fn set_session_modes(&mut self, list: Vec<String>, current: Option<String>) {
        if !list.is_empty() {
            let next: Vec<AdvertisedMode> = list
                .into_iter()
                .map(|id| AdvertisedMode {
                    canonical: crate::caps::canonical::from_native(AgentKind::Acp, &id),
                    native_id: id,
                    source: ModeSource::SessionMode,
                })
                .collect();
            self.from_session_modes = true;
            if self.advertised != next {
                self.advertised = next;
                self.dirty = true;
            }
        }
        if let Some(cur) = current {
            self.set_current(cur);
        }
    }

    fn set_current(&mut self, mode_id: String) {
        if self.current.as_deref() != Some(mode_id.as_str()) {
            self.current = Some(mode_id);
            self.dirty = true;
        }
    }

    /// Finds the advertised native mode id & RPC source matching `canonical` via `caps::canonical()`.
    pub(crate) fn live_target(&self, canonical: CanonicalMode) -> Option<(&str, &ModeSource)> {
        self.advertised
            .iter()
            .find(|m| m.canonical == Some(canonical))
            .map(|m| (m.native_id.as_str(), &m.source))
    }

    /// Whether `canonical` can be applied as a launch-only startup permission change (requires restart).
    pub(crate) fn can_launch_only(&self, canonical: CanonicalMode) -> bool {
        match canonical {
            CanonicalMode::Plan => false,
            CanonicalMode::FullAccess => self.supports_skip,
            CanonicalMode::Manual | CanonicalMode::AcceptEdits | CanonicalMode::Auto => true,
        }
    }

    pub(crate) fn begin_switch(&mut self, canonical: CanonicalMode, native_id: String) {
        self.error = None;
        self.in_flight = Some((canonical, native_id));
        self.dirty = true;
    }

    pub(crate) fn finish_switch(
        &mut self,
        answer: Result<Option<String>, String>,
    ) -> Option<(CanonicalMode, Result<(), String>)> {
        let (canonical, requested) = self.in_flight.take()?;
        self.dirty = true;
        match answer {
            Ok(reported) => {
                self.set_current(reported.unwrap_or(requested));
                self.error = None;
                if self.pending_restart == Some(canonical) {
                    self.pending_restart = None;
                }
                Some((canonical, Ok(())))
            }
            Err(err) => {
                self.error = Some((canonical, err.clone()));
                Some((canonical, Err(err)))
            }
        }
    }

    pub(crate) fn clear_error(&mut self) {
        if self.error.take().is_some() {
            self.dirty = true;
        }
    }

    pub(crate) fn mark_pending_restart(&mut self, canonical: CanonicalMode) {
        self.error = None;
        if self.pending_restart != Some(canonical) {
            self.pending_restart = Some(canonical);
            self.dirty = true;
        }
    }

    /// Builds `ModeState` for snapshots by iterating `caps::canonical()` (single source of truth).
    pub(crate) fn mode_state(&self, ceiling: PermissionChoice, allow_full: bool) -> ModeState {
        let cap_rank = crate::caps::rank(crate::caps::resolve(ceiling, None));
        let mut available = Vec::new();
        let mut skip = SkipPermissions::Unavailable;

        for info in crate::caps::canonical() {
            if !info.acp.supported {
                continue;
            }
            let live = self.live_target(info.id);
            let launch_only = live.is_none() && self.can_launch_only(info.id);
            let mode_rank = crate::caps::rank(crate::caps::canonical::to_choice(info.id));

            if info.id == CanonicalMode::FullAccess {
                let possible = live.is_some() || launch_only;
                if !allow_full {
                    skip = SkipPermissions::Locked;
                } else if mode_rank > cap_rank || !possible {
                    skip = SkipPermissions::Unavailable;
                } else {
                    skip = SkipPermissions::Available;
                }
                if possible {
                    available.push(AcpModeOption {
                        canonical: info.id,
                        native: live.map(|(id, _)| id.to_string()),
                        live: live.is_some(),
                        applies_after_restart: live.is_none(),
                    });
                }
                continue;
            }

            if mode_rank > cap_rank {
                continue;
            }
            if let Some((native, _)) = live {
                available.push(AcpModeOption {
                    canonical: info.id,
                    native: Some(native.to_string()),
                    live: true,
                    applies_after_restart: false,
                });
            } else if launch_only {
                available.push(AcpModeOption {
                    canonical: info.id,
                    native: None,
                    live: false,
                    applies_after_restart: true,
                });
            }
        }

        let walk = self
            .in_flight
            .as_ref()
            .map(|(c, _)| ModeWalk {
                target: canonical_key(*c).into(),
                error: None,
            })
            .or_else(|| {
                self.error.as_ref().map(|(c, err)| ModeWalk {
                    target: canonical_key(*c).into(),
                    error: Some(err.clone()),
                })
            });

        let pending_restart_mode = self
            .pending_restart
            .filter(|m| *m != CanonicalMode::FullAccess || allow_full)
            .filter(|m| crate::caps::rank(crate::caps::canonical::to_choice(*m)) <= cap_rank);

        ModeState {
            skip,
            walk,
            available,
            pending_restart_mode,
        }
    }
}

pub(crate) fn canonical_key(mode: CanonicalMode) -> &'static str {
    match mode {
        CanonicalMode::Manual => "manual",
        CanonicalMode::AcceptEdits => "accept-edits",
        CanonicalMode::Plan => "plan",
        CanonicalMode::Auto => "auto",
        CanonicalMode::FullAccess => "full-access",
    }
}

/// Extracts `modes` (or top-level `availableModes` / `currentModeId`) from `session/new` or `session/load`.
pub(crate) fn extract_ready_modes(result: &Value) -> Value {
    if result["modes"].is_object() {
        return result["modes"].clone();
    }
    let list = result
        .get("availableModes")
        .or_else(|| result.get("available_modes"))
        .filter(|v| v.is_array());
    let current = current_mode_field(result);
    if list.is_some() || current.is_some() {
        return json!({
            "availableModes": list.cloned().unwrap_or(Value::Null),
            "currentModeId": current,
        });
    }
    Value::Null
}

/// Extracts an updated mode id from a `session/set_mode` or mode `session/set_config_option` result.
pub(crate) fn extract_set_mode_reply(result: &Value) -> Option<String> {
    current_mode_field(result)
        .or_else(|| current_mode_field(&result["modes"]))
        .or_else(|| parse_config_mode_option(&result["configOptions"]).and_then(|(_, cur, _)| cur))
}

fn valid_mode_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MODE_ID_MAX
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn current_mode_field(v: &Value) -> Option<String> {
    for key in ["currentModeId", "currentMode", "current_mode_id", "modeId"] {
        if let Some(id) = v.get(key).and_then(Value::as_str).and_then(valid_mode_id) {
            return Some(id);
        }
    }
    None
}

fn parse_session_modes(v: &Value) -> Option<(Vec<String>, Option<String>)> {
    if !v.is_object() {
        return None;
    }
    let current = current_mode_field(v);
    let raw_list = v
        .get("availableModes")
        .or_else(|| v.get("available_modes"))
        .and_then(Value::as_array);
    let mut ids = Vec::new();
    for entry in raw_list.into_iter().flatten() {
        let raw = entry
            .as_str()
            .or_else(|| entry.get("id").and_then(Value::as_str))
            .or_else(|| entry.get("value").and_then(Value::as_str));
        let Some(id) = raw.and_then(valid_mode_id) else {
            continue;
        };
        if ids.len() < MODES_MAX && !ids.contains(&id) {
            ids.push(id);
        }
    }
    (current.is_some() || !ids.is_empty()).then_some((ids, current))
}

fn parse_config_mode_option(options: &Value) -> Option<(String, Option<String>, Vec<String>)> {
    let option = options.as_array()?.iter().find(|o| {
        let is_mode_cat = o["category"] == "mode"
            || (o["category"].is_null()
                && o["id"]
                    .as_str()
                    .is_some_and(crate::caps::is_acp_mode_config_id));
        is_mode_cat
            && o["type"] == "select"
            && o["id"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty() && id.len() <= 256)
    })?;
    let id = option["id"].as_str()?.to_string();
    let current = option["currentValue"].as_str().and_then(valid_mode_id);
    let mut values = Vec::new();
    for entry in option["options"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|e| match e["options"].as_array() {
            Some(group) => group.iter().collect::<Vec<_>>(),
            None => vec![e],
        })
    {
        let Some(val) = entry["value"].as_str().and_then(valid_mode_id) else {
            continue;
        };
        if values.len() < MODES_MAX && !values.contains(&val) {
            values.push(val);
        }
    }
    (!values.is_empty() || current.is_some()).then_some((id, current, values))
}

#[cfg(test)]
#[path = "modes_tests.rs"]
mod tests;

/// Ticket 358: an agent's model option and its choices.
pub(super) struct ModelOption {
    pub(super) id: String,
    pub(super) models: Vec<super::AcpModel>,
}

/// The first select option of `category` (`model`, or ticket 994's `thought_level`) and its choices, flat or in groups;
/// `None` when it offers none. After t3code runtimeModel.ts `findModelConfigOption` and
/// `collectSessionConfigOptionValues` (behaviour only).
pub(super) fn select_option(options: &Value, category: &str) -> Option<ModelOption> {
    let option = options.as_array()?.iter().find(|o| {
        o["category"] == category
            && o["type"] == "select"
            && o["id"]
                .as_str()
                .is_some_and(|id| !id.trim().is_empty() && id.len() <= 256)
    })?;
    let mut models: Vec<super::AcpModel> = Vec::new();
    for entry in option["options"]
        .as_array()?
        .iter()
        .flat_map(|e| match e["options"].as_array() {
            Some(group) => group.iter().collect::<Vec<_>>(),
            None => vec![e],
        })
    {
        let Some(value) = entry["value"]
            .as_str()
            .filter(|v| !v.is_empty() && v.chars().count() <= super::MODEL_TEXT_MAX)
        else {
            continue;
        };
        if models.len() < super::MODELS_MAX && !models.iter().any(|m| m.value == value) {
            let name = entry["name"].as_str().filter(|n| !n.trim().is_empty());
            models.push(super::AcpModel {
                value: value.into(),
                label: name
                    .unwrap_or(value)
                    .chars()
                    .take(super::MODEL_TEXT_MAX)
                    .collect(),
            });
        }
    }
    (!models.is_empty()).then(|| ModelOption {
        id: option["id"].as_str().unwrap_or_default().into(),
        models,
    })
}

/// Model and effort from the Session Config Options (categories `model` and `thought_level`).
pub(super) fn config_options(meta: &mut crate::api::Session, options: &Value) {
    for o in options.as_array().into_iter().flatten() {
        let value = o["currentValue"]
            .as_str()
            .map(|v| v.chars().take(100).collect::<String>());
        match o["category"].as_str() {
            Some("model") => meta.model = value,
            Some("thought_level") => meta.effort = value,
            _ => {}
        }
    }
}

impl super::Acp {
    pub fn current_mode(&self) -> Option<&str> {
        self.modes.current()
    }
    pub fn take_mode_dirty(&mut self) -> bool {
        self.modes.take_dirty()
    }
    pub fn mode_state(&self, ceiling: PermissionChoice, allow_full: bool) -> ModeState {
        self.modes.mode_state(ceiling, allow_full)
    }
    pub fn has_live_mode(&self, canonical: CanonicalMode) -> bool {
        self.modes.live_target(canonical).is_some()
    }
    pub fn can_launch_only_mode(&self, canonical: CanonicalMode) -> bool {
        self.modes.can_launch_only(canonical)
    }
    pub fn mark_pending_restart_mode(&mut self, canonical: CanonicalMode) {
        self.modes.mark_pending_restart(canonical);
    }
    pub(super) fn handle_mode_set(
        &mut self,
        meta: &mut crate::api::Session,
        answer: Result<Option<String>, String>,
    ) {
        if let Some((canonical, outcome)) = self.modes.finish_switch(answer) {
            match outcome {
                Ok(()) => meta.ran_mode = Some(canonical_key(canonical).into()),
                Err(error) => {
                    self.flush();
                    self.push(json!({"kind":"message","role":"assistant",
                        "text":format!("Mode change failed: {error}")}));
                }
            }
        }
    }
    /// Starts a live `session/set_mode` (or mode `session/set_config_option`) RPC for an advertised mode.
    pub fn start_live_mode_switch(
        &mut self,
        canonical: CanonicalMode,
        ceiling: PermissionChoice,
    ) -> Result<bool, String> {
        let session = self.session.clone().ok_or("agent is starting")?;
        if self.prompting || !self.asks.is_empty() || self.modes.in_flight() {
            return Err("switch when the agent is idle".into());
        }
        let (native_id, source) = self
            .modes
            .live_target(canonical)
            .map(|(id, s)| (id.to_string(), s.clone()))
            .ok_or("this agent does not support that mode")?;
        if self.modes.current() == Some(native_id.as_str()) {
            self.modes.clear_error();
            return Ok(false);
        }
        match source {
            ModeSource::SessionMode => self.client.send_mode_rpc(
                "session/set_mode",
                &native_id,
                json!({"sessionId": session, "modeId": native_id}),
                ceiling,
            )?,
            ModeSource::ConfigOption(cid) => self.client.send_mode_rpc(
                "session/set_config_option",
                &native_id,
                json!({"sessionId": session, "configId": cid, "value": native_id}),
                ceiling,
            )?,
        }
        self.modes.begin_switch(canonical, native_id);
        Ok(true)
    }
}
