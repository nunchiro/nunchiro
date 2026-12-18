//! ACP session mode tracking: parses `availableModes` and current mode from `session/new`,
//! `session/load`, `configOptions`, and `session/update`, maps them through `caps::canonical()`
//! (single source of truth), and distinguishes live-switchable modes from launch-only modes.
use crate::api::{
    AcpModeOption, AgentKind, CanonicalMode, ModeState, ModeWalk, PermissionChoice, SkipPermissions,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const MODES_MAX: usize = 64;
const MODE_ID_MAX: usize = 100;
const MODE_ERROR_MAX: usize = 240;
/// Bounded wait for a peer's `session/set_mode` reply (matches the web UI wait).
pub(crate) const MODE_SWITCH_TIMEOUT: Duration = Duration::from_secs(15);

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
struct InFlightMode {
    canonical: CanonicalMode,
    native_id: String,
    prior: Option<CanonicalMode>,
    started: Instant,
    /// The agent answered Ok without saying which mode it is in: the switch ends once it reports one (or in 15 s).
    acked: bool,
    /// A bare Ok is the mode in effect: ACP's `session/set_mode` answer has no field for it. Not for a config option
    /// (its answer carries the options), nor once the agent reported a mode during the switch.
    ok_is_set: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct ModeTracker {
    advertised: Vec<AdvertisedMode>,
    from_session_modes: bool,
    /// The last reported mode within the seat's ceiling: what the window shows.
    current: Option<String>,
    /// OD28-01i: the mode the agent last reported, whatever it is, never one only asked for: what a prompt runs in.
    reported: Option<String>,
    in_flight: Option<InFlightMode>,
    error: Option<(CanonicalMode, String)>,
    pending_restart: Option<CanonicalMode>,
    supports_skip: bool,
    dropped_over_ceiling: bool,
    dirty: bool,
}

/// Strictness rank of a canonical mode: `Plan`/`Manual` (0) < `AcceptEdits` (1) < `Auto` (2) < `FullAccess` (3).
pub(crate) fn mode_rank(mode: CanonicalMode) -> u8 {
    crate::caps::rank(crate::caps::canonical::to_choice(mode)).unwrap_or(0)
}

/// Bounds and sanitizes untrusted peer RPC error text via `client::fit` so `ModeState.walk.error`
/// stays single-line, control-char free, and short.
pub(crate) fn sanitize_error(raw: &str) -> String {
    let mut val = Value::String(raw.to_string());
    let _ = super::client::fit(&mut val);
    let fitted = val.as_str().unwrap_or("");
    let cleaned: String = fitted
        .chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .take(MODE_ERROR_MAX)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "mode switch failed".into()
    } else {
        trimmed.into()
    }
}

fn within_ceiling(
    mode_id: &str,
    ceiling: PermissionChoice,
    allow_full: bool,
) -> Option<CanonicalMode> {
    let canon = crate::caps::canonical::from_native(AgentKind::Acp, mode_id)?;
    if canon == CanonicalMode::FullAccess && !allow_full {
        return None;
    }
    let cap_rank = crate::caps::rank(crate::caps::resolve(ceiling, None)).unwrap_or(0);
    (mode_rank(canon) <= cap_rank).then_some(canon)
}

impl ModeTracker {
    pub(crate) fn new(supports_skip: bool) -> Self {
        Self {
            advertised: Vec::new(),
            from_session_modes: false,
            current: None,
            reported: None,
            in_flight: None,
            error: None,
            pending_restart: None,
            supports_skip,
            dropped_over_ceiling: false,
            dirty: false,
        }
    }

    pub(crate) fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// OD28-01i: the mode the agent last reported; `None` when it reported none or one the core does not know.
    pub(super) fn now(&self) -> Option<CanonicalMode> {
        let id = self.reported.as_deref()?;
        crate::caps::canonical::from_native(AgentKind::Acp, id)
    }

    /// `now` in words, for a notice.
    pub(super) fn now_text(&self) -> String {
        match &self.reported {
            Some(id) => format!("the agent reports {}", sanitize_error(id)),
            None => "the agent reports none".into(),
        }
    }

    /// The switch in flight was answered without a mode: `(answered so, the mode it asked for is reported now)`.
    fn acked(&self) -> (bool, bool) {
        let flight = self.in_flight.as_ref().filter(|f| f.acked);
        let set = flight.is_some_and(|f| self.now() == Some(f.canonical));
        (flight.is_some(), set)
    }

    pub(crate) fn dropped_over_ceiling(&self) -> bool {
        self.dropped_over_ceiling
    }

    fn safe_revert_target(
        &self,
        prior: Option<CanonicalMode>,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) -> Option<CanonicalMode> {
        let cap_rank = crate::caps::rank(crate::caps::resolve(ceiling, None)).unwrap_or(0);
        let allowed = |c: CanonicalMode| {
            (c != CanonicalMode::FullAccess || allow_full)
                && mode_rank(c) <= cap_rank
                && self.live_target(c).is_some()
        };
        prior
            .filter(|&c| allowed(c))
            .or_else(|| allowed(CanonicalMode::Manual).then_some(CanonicalMode::Manual))
    }

    pub(crate) fn in_flight(&self) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|f| f.started.elapsed() < MODE_SWITCH_TIMEOUT)
    }

    /// Expires an in-flight switch that exceeded `MODE_SWITCH_TIMEOUT`, unblocking prompts and switches.
    /// Returns `(timed_out_target, optional_revert_target)` when a widening switch timed out.
    pub(crate) fn expire_in_flight(
        &mut self,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) -> Option<(CanonicalMode, Option<CanonicalMode>)> {
        let expired = self
            .in_flight
            .as_ref()
            .is_some_and(|f| f.started.elapsed() >= MODE_SWITCH_TIMEOUT);
        if !expired {
            return None;
        }
        let f = self.in_flight.take()?;
        self.error = Some((f.canonical, "mode switch timed out".into()));
        self.dirty = true;
        let widening = f
            .prior
            .is_none_or(|p| mode_rank(f.canonical) > mode_rank(p));
        let revert = if widening {
            self.dropped_over_ceiling = true;
            self.safe_revert_target(f.prior, ceiling, allow_full)
        } else {
            None
        };
        Some((f.canonical, revert))
    }

    #[cfg(test)]
    pub(crate) fn backdate_in_flight(&mut self, ago: Duration) {
        if let Some(f) = self.in_flight.as_mut() {
            f.started = Instant::now().checked_sub(ago).unwrap_or(f.started);
        }
    }

    pub(crate) fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Parses mode state from `session/new` or `session/load` (`modes` plus fallback `configOptions`).
    pub(crate) fn apply_ready(
        &mut self,
        modes: &Value,
        config: &Value,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        if let Some((list, current)) = parse_session_modes(modes) {
            self.set_session_modes(list, current, ceiling, allow_full);
        }
        self.apply_config(config, ceiling, allow_full);
    }

    /// Parses `category == "mode"` from ACP `configOptions` (handshake or `config_option_update`).
    /// Never overwrites `current` or advertised modes once `session/modes` (`availableModes`) is authoritative.
    pub(crate) fn apply_config(
        &mut self,
        config: &Value,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        let Some((config_id, current, values)) = parse_config_mode_option(config) else {
            return;
        };
        if self.from_session_modes {
            self.reported = current.or(self.reported.take());
            return;
        }
        if let Some(cur) = current {
            self.set_current_checked(cur, ceiling, allow_full);
        }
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

    /// Handles ACP `session/update` mode notifications (`current_mode_update`, `available_modes_update`,
    /// `modes_update`). Returns `true` when the update was a mode update.
    pub(crate) fn apply_update(
        &mut self,
        u: &Value,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) -> bool {
        if u["truncated"] == true {
            return false;
        }
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            "current_mode_update" => {
                if let Some((list, current)) = parse_session_modes(u) {
                    self.set_session_modes(list, current, ceiling, allow_full);
                } else if let Some(cur) = current_mode_field(u) {
                    self.set_current_checked(cur, ceiling, allow_full);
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
                    self.set_session_modes(list, current, ceiling, allow_full);
                }
                true
            }
            _ => false,
        }
    }

    fn set_session_modes(
        &mut self,
        list: Option<Vec<String>>,
        current: Option<String>,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        if let Some(list) = list {
            if list.is_empty() {
                if !self.advertised.is_empty() || self.from_session_modes {
                    self.advertised.clear();
                    self.from_session_modes = false;
                    self.dirty = true;
                }
            } else {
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
        }
        if let Some(cur) = current {
            self.set_current_checked(cur, ceiling, allow_full);
        }
    }

    fn set_current_checked(
        &mut self,
        mode_id: String,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        self.reported = Some(mode_id.clone());
        if let Some(flight) = self.in_flight.as_mut() {
            flight.ok_is_set = false;
        }
        if within_ceiling(&mode_id, ceiling, allow_full).is_none() {
            self.dropped_over_ceiling = true;
            return;
        }
        self.dropped_over_ceiling = false;
        self.set_current(mode_id);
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
    /// `AcceptEdits` and `Plan` have no launch-only CLI flag or core auto-answer mode, so they are live-only.
    pub(crate) fn can_launch_only(&self, canonical: CanonicalMode) -> bool {
        match canonical {
            CanonicalMode::Plan | CanonicalMode::AcceptEdits => false,
            CanonicalMode::FullAccess => self.supports_skip,
            CanonicalMode::Manual | CanonicalMode::Auto => true,
        }
    }

    pub(crate) fn begin_switch(&mut self, canonical: CanonicalMode, native_id: String) {
        let prior = self
            .current
            .as_deref()
            .and_then(|cur| crate::caps::canonical::from_native(AgentKind::Acp, cur));
        self.error = None;
        self.in_flight = Some(InFlightMode {
            canonical,
            native_id,
            prior,
            started: Instant::now(),
            acked: false,
            ok_is_set: self.from_session_modes,
        });
        self.dirty = true;
    }

    pub(crate) fn finish_switch(
        &mut self,
        answer: Result<Option<String>, String>,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) -> Option<(
        CanonicalMode,
        Result<CanonicalMode, String>,
        Option<CanonicalMode>,
    )> {
        let flight = self.in_flight.take()?;
        let (canonical, prior) = (flight.canonical, flight.prior);
        self.dirty = true;
        match answer {
            Ok(reported) => {
                // OD28-01i: an Ok that names no mode is the one asked for only where it cannot name one.
                let reported =
                    reported.or_else(|| flight.ok_is_set.then(|| flight.native_id.clone()));
                let silent = reported.is_none() && self.now() != Some(canonical);
                self.reported = reported.clone().or(self.reported.take());
                let effective_id = reported.unwrap_or_else(|| flight.native_id.clone());
                let Some(effective) =
                    crate::caps::canonical::from_native(AgentKind::Acp, &effective_id)
                else {
                    let msg = "agent reported an unsupported mode".to_string();
                    self.error = Some((canonical, msg.clone()));
                    self.dropped_over_ceiling = true;
                    let revert = self.safe_revert_target(prior, ceiling, allow_full);
                    return Some((canonical, Err(msg), revert));
                };
                if effective == CanonicalMode::FullAccess && !allow_full {
                    let msg = crate::caps::ALLOW_FULL_ACCESS_REFUSAL.to_string();
                    self.error = Some((canonical, msg.clone()));
                    self.dropped_over_ceiling = true;
                    let revert = self.safe_revert_target(prior, ceiling, allow_full);
                    return Some((canonical, Err(msg), revert));
                }
                let cap_rank = crate::caps::rank(crate::caps::resolve(ceiling, None)).unwrap_or(0);
                if mode_rank(effective) > cap_rank {
                    let msg = format!(
                        "caps_escalation_denied: ceiling is {}",
                        crate::caps::name(crate::caps::resolve(ceiling, None))
                    );
                    self.error = Some((canonical, msg.clone()));
                    self.dropped_over_ceiling = true;
                    let revert = self.safe_revert_target(prior, ceiling, allow_full);
                    return Some((canonical, Err(msg), revert));
                }
                if mode_rank(effective) > mode_rank(canonical) {
                    let msg = format!(
                        "caps_escalation_denied: agent reported wider mode {} than requested {}",
                        effective.as_str(),
                        canonical.as_str()
                    );
                    self.error = Some((canonical, msg.clone()));
                    self.dropped_over_ceiling = true;
                    let revert = self.safe_revert_target(prior, ceiling, allow_full);
                    return Some((canonical, Err(msg), revert));
                }
                if silent {
                    self.in_flight = Some(InFlightMode {
                        acked: true,
                        ..flight
                    });
                    return None;
                }
                self.dropped_over_ceiling = false;
                self.set_current(effective_id);
                self.error = None;
                if self.pending_restart == Some(effective) {
                    self.pending_restart = None;
                }
                Some((canonical, Ok(effective), None))
            }
            Err(err) => {
                let clean = sanitize_error(&err);
                self.error = Some((canonical, clean.clone()));
                Some((canonical, Err(clean), None))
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
    /// When `spawned_with_skip` is true, `--dangerously-skip-permissions` cannot be revoked in-process,
    /// so non-FullAccess modes are never advertised as `live: true` (Manual/Auto are launch-only when eligible).
    pub(crate) fn mode_state(
        &self,
        ceiling: PermissionChoice,
        allow_full: bool,
        launch_only_allowed: bool,
        spawned_with_skip: bool,
    ) -> ModeState {
        let cap_rank = crate::caps::rank(crate::caps::resolve(ceiling, None));
        let mut available = Vec::new();
        let mut skip = SkipPermissions::Unavailable;

        for info in crate::caps::canonical() {
            if !info.acp.supported {
                continue;
            }
            let live = (!spawned_with_skip)
                .then(|| self.live_target(info.id))
                .flatten();
            let launch_only =
                launch_only_allowed && live.is_none() && self.can_launch_only(info.id);
            let mode_rank = crate::caps::rank(crate::caps::canonical::to_choice(info.id));

            if info.id == CanonicalMode::FullAccess {
                let possible = spawned_with_skip || live.is_some() || launch_only;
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
                        applies_after_restart: !spawned_with_skip && live.is_none(),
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
            .filter(|f| f.started.elapsed() < MODE_SWITCH_TIMEOUT)
            .map(|f| ModeWalk {
                target: f.canonical.as_str().into(),
                error: None,
            })
            .or_else(|| {
                self.error.as_ref().map(|(c, err)| ModeWalk {
                    target: c.as_str().into(),
                    error: Some(err.clone()),
                })
            });

        let pending_restart_mode = self
            .pending_restart
            .filter(|_| launch_only_allowed)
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

fn parse_session_modes(v: &Value) -> Option<(Option<Vec<String>>, Option<String>)> {
    if !v.is_object() {
        return None;
    }
    let current = current_mode_field(v);
    let raw_list = v
        .get("availableModes")
        .or_else(|| v.get("available_modes"))
        .and_then(Value::as_array);
    let list = raw_list.map(|arr| {
        let mut ids = Vec::new();
        for entry in arr {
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
        ids
    });
    (current.is_some() || list.is_some()).then_some((list, current))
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

/// True when the configured (or bundled known) ACP agent `name` supports `--dangerously-skip-permissions`
/// (Antigravity 1.5+ CLI or managed `Layout::Current`; false for legacy 1.4.1 or other agents).
pub(crate) fn supports_skip_permissions_for_name(home: &std::path::Path, name: &str) -> bool {
    let entry = super::config::load(home)
        .ok()
        .and_then(|entries| entries.into_iter().find(|e| e.name == name))
        .or_else(|| {
            super::known()
                .iter()
                .find(|k| k.name == name)
                .map(|k| super::config::Entry {
                    name: k.name.clone(),
                    command: k.command.clone(),
                    args: k.args.clone(),
                    env: k.env.clone(),
                    display: None,
                })
        });
    let Some(entry) = entry else {
        return false;
    };
    let resolved = super::found(&entry.command);
    super::antigravity::supports_skip_permissions(home, &entry, resolved.as_deref())
}

impl super::Acp {
    pub fn current_mode(&self) -> Option<&str> {
        self.modes.current()
    }
    pub fn take_mode_dirty(&mut self) -> bool {
        self.modes.take_dirty()
    }
    pub fn mode_state(
        &self,
        ceiling: PermissionChoice,
        allow_full: bool,
        launch_only_allowed: bool,
    ) -> ModeState {
        self.modes.mode_state(
            ceiling,
            allow_full,
            launch_only_allowed,
            self.spawned_with_skip,
        )
    }
    pub fn has_live_mode(&self, canonical: CanonicalMode) -> bool {
        !self.spawned_with_skip && self.modes.live_target(canonical).is_some()
    }
    pub fn can_launch_only_mode(&self, canonical: CanonicalMode) -> bool {
        self.modes.can_launch_only(canonical)
    }
    pub fn mark_pending_restart_mode(&mut self, canonical: CanonicalMode) {
        self.modes.mark_pending_restart(canonical);
    }
    fn send_best_effort_revert(&mut self, target: CanonicalMode, ceiling: PermissionChoice) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some((native_id, source)) = self
            .modes
            .live_target(target)
            .map(|(id, s)| (id.to_string(), s.clone()))
        else {
            return;
        };
        let _ = match source {
            ModeSource::SessionMode => self.client.send_mode_rpc(
                "session/set_mode",
                &native_id,
                json!({"sessionId": session, "modeId": native_id}),
                ceiling,
                false,
            ),
            ModeSource::ConfigOption(cid) => self.client.send_mode_rpc(
                "session/set_config_option",
                &native_id,
                json!({"sessionId": session, "configId": cid, "value": native_id}),
                ceiling,
                false,
            ),
        };
    }
    /// OD28-01i: the mode this seat requires is not the one the agent last reported. At its start (or while a stricter
    /// pick of the owner's waits) only that mode counts; once it was in effect, a stricter one the agent goes to by
    /// itself (a plan) is taken too, a looser or unknown one never.
    pub(super) fn mode_unmet(&self) -> bool {
        self.required_mode
            .is_some_and(|(want, met)| match self.modes.now() {
                Some(now) if met => mode_rank(now) > mode_rank(want),
                now => now != Some(want),
            })
    }
    /// OD28-01i: the mode this seat requires is not in effect (`error`): the seat takes no prompt (`release`) and no
    /// model until it is, and the hand-offs waiting here are stopped.
    pub(super) fn block_mode(&mut self, error: &str) {
        let Some((want, _)) = self.required_mode else {
            return;
        };
        let why = format!(
            "the permission mode {} could not be set ({error})",
            want.as_str()
        );
        if self.owner_switch {
            self.end_owner_switch(why.clone());
        }
        // A plain start's model waits for the mode; a hand-off's goes with it.
        if !self.handoffs.is_empty() {
            self.want = None;
        }
        self.stopped
            .extend(self.handoffs.drain(..).map(|handoff| handoff.row));
        self.notice(format!("This chat takes no messages: {why}. Your message was not sent; pick a permission mode for this chat, or close it."));
        self.mode_blocked = Some(why);
    }
    pub(super) fn expire_mode_timeout(&mut self) {
        let (ceiling, allow_full) = self.last_ceiling;
        let (acked, _) = self.modes.acked();
        let Some((_, revert)) = self.modes.expire_in_flight(ceiling, allow_full) else {
            return;
        };
        self.client.clear_mode_setting();
        if let Some(target) = revert {
            self.send_best_effort_revert(target, ceiling);
        }
        if self.mode_unmet() {
            return self.block_mode(super::switch::no_report(acked));
        }
        self.notice("Mode change failed: mode switch timed out".into());
        self.apply_want();
    }
    #[cfg(test)]
    pub(crate) fn backdate_mode_in_flight(&mut self, ago: Duration) {
        self.modes.backdate_in_flight(ago);
    }
    /// OD28-01i: the owner's permission for this agent, required before anything goes into the seat and sent before any
    /// model or level. An agent that does not offer it keeps its own, as before.
    pub(super) fn require_startup_mode(
        &mut self,
        meta: &crate::api::Session,
        ceiling: PermissionChoice,
    ) {
        if meta.read_only
            || meta.parent.is_some()
            || meta.no_mcp
            || meta.teammate.is_some()
            || meta.schedule.is_some()
            || self.entry_has_fixed_mode
            || self.spawned_with_skip
        {
            return;
        }
        let ran = meta.ran_mode.as_deref();
        let Some(want) = ran
            .and_then(|r| crate::caps::canonical::from_native(AgentKind::Acp, r))
            .filter(|m| !matches!(m, CanonicalMode::Plan | CanonicalMode::FullAccess))
        else {
            return;
        };
        let Some((native, _)) = self.modes.live_target(want) else {
            return;
        };
        // Auto is the core's own (it answers the asks), and a mode above the seat's ceiling is never sent: there, any
        // mode that is not looser will do.
        let any_stricter = want == CanonicalMode::Auto
            || crate::caps::check_acp_mode_option(ceiling, native).is_err();
        self.required_mode = Some((want, any_stricter));
        if self.mode_unmet()
            && let Err(error) = self.send_mode_switch(want, ceiling)
        {
            self.block_mode(&error);
        }
    }
    /// The answer to a mode switch: the whole config in it is what the agent runs on now, then the switch ends (or
    /// waits for the mode it did not name).
    pub(super) fn handle_mode_set(
        &mut self,
        meta: &mut crate::api::Session,
        answer: Result<Value, String>,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        if let Ok(result) = &answer {
            self.config(meta, &result["configOptions"], ceiling, allow_full);
        }
        let answer = answer.map(|result| extract_set_mode_reply(&result));
        let Some((_, outcome, revert)) = self.modes.finish_switch(answer, ceiling, allow_full)
        else {
            return;
        };
        if let Some(target) = revert {
            self.send_best_effort_revert(target, ceiling);
        }
        match outcome {
            // Another mode than the required one is not it (`judge`); the stored mode stays the owner's.
            Ok(effective)
                if self
                    .required_mode
                    .is_some_and(|(m, met)| !met && m != effective) => {}
            Ok(effective) => {
                meta.ran_mode = Some(effective.as_str().into());
                self.required_mode = self.required_mode.map(|_| (effective, true));
            }
            Err(error) if self.mode_unmet() => self.block_mode(&error),
            Err(error) => self.notice(format!("Mode change failed: {error}")),
        }
    }
    /// An update said which mode the agent is in: ends a switch it had answered without naming one.
    pub(super) fn mode_reported(
        &mut self,
        meta: &mut crate::api::Session,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        if self.modes.acked() == (true, true) {
            self.handle_mode_set(meta, Ok(Value::Null), ceiling, allow_full);
            self.apply_want();
        }
    }
    /// Starts a live `session/set_mode` (or mode `session/set_config_option`) RPC for an advertised mode.
    pub fn start_live_mode_switch(
        &mut self,
        canonical: CanonicalMode,
        ceiling: PermissionChoice,
    ) -> Result<bool, String> {
        self.last_ceiling = (ceiling, self.last_ceiling.1);
        self.expire_mode_timeout();
        self.session.as_ref().ok_or("agent is starting")?;
        // A `want` that waits for the mode is no reason to refuse the mode (OD28-01i).
        if self.prompting
            || !self.asks.is_empty()
            || self.modes.in_flight()
            || self.setting.is_some()
        {
            return Err("switch when the agent is idle".into());
        }
        let unmet = self.mode_unmet();
        let sent = self.send_mode_switch(canonical, ceiling)?;
        // The owner's pick is the required mode once it is in effect; at once when it is stricter or the old one is
        // not in effect, so nothing goes in looser than what they asked for last.
        if let Some((mode, met)) = self.required_mode.as_mut()
            && (!sent || unmet || mode_rank(canonical) < mode_rank(*mode))
        {
            (*mode, *met) = (canonical, !sent);
        }
        Ok(sent)
    }
    /// Sends the switch to `canonical` when it is not the agent's mode already.
    fn send_mode_switch(
        &mut self,
        canonical: CanonicalMode,
        ceiling: PermissionChoice,
    ) -> Result<bool, String> {
        let session = self.session.clone().ok_or("agent is starting")?;
        let (native_id, source) = self
            .modes
            .live_target(canonical)
            .map(|(id, s)| (id.to_string(), s.clone()))
            .ok_or("this agent does not support that mode")?;
        if !self.modes.dropped_over_ceiling()
            && self.modes.current() == Some(native_id.as_str())
            && self.modes.now() == Some(canonical)
        {
            self.modes.clear_error();
            return Ok(false);
        }
        match source {
            ModeSource::SessionMode => self.client.send_mode_rpc(
                "session/set_mode",
                &native_id,
                json!({"sessionId": session, "modeId": native_id}),
                ceiling,
                true,
            )?,
            ModeSource::ConfigOption(cid) => self.client.send_mode_rpc(
                "session/set_config_option",
                &native_id,
                json!({"sessionId": session, "configId": cid, "value": native_id}),
                ceiling,
                true,
            )?,
        }
        self.modes.begin_switch(canonical, native_id);
        Ok(true)
    }
}
