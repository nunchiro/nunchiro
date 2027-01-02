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
    /// A bare Ok is the mode in effect: ACP's `session/set_mode` answer has no field for it. Not for a config option
    /// (its answer carries the options), nor once the agent reported a mode during the switch (`said`).
    ok_is_set: bool,
}

/// A yes applies to the next reported mode, including echoes of the same name.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Approval {
    Next,
    Current,
}

#[derive(Debug, Clone)]
pub(crate) struct ModeTracker {
    pub(super) approval: Option<Approval>,
    advertised: Vec<AdvertisedMode>,
    from_session_modes: bool,
    /// The last reported mode within the seat's ceiling: what the window shows.
    current: Option<String>,
    /// The mode the agent last said it is in, whatever it is, never one only asked for: what a prompt runs
    /// in. Written by `said` alone, from every update and answer.
    reported: Option<String>,
    /// The mode the agent opened in on this run (`apply_ready`); never changed by later reports or switches.
    opened: Option<CanonicalMode>,
    in_flight: Option<InFlightMode>,
    switch_rpc: u64,
    error: Option<(CanonicalMode, String)>,
    pending_restart: Option<CanonicalMode>,
    supports_skip: bool,
    dropped_over_ceiling: bool,
    dirty: bool,
    /// The strict ceiling is the limit of the lead alone (`hold_to_lead`), no hand-off's.
    pub(super) lead_only: bool,
    pending_setting: Option<CanonicalMode>,
    /// The user named the mode of this start: it counts for a bot too.
    named: bool,
    resume: Option<CanonicalMode>,
    previous: Option<CanonicalMode>,
    resumed: bool,
    /// The user's lower mode keeps the core from answering, until Auto is picked.
    pub(super) resume_answers_blocked: bool,
    pub(super) under_setting: bool,
    pub(super) held: bool,
    /// The switch in flight is the user's pick of Auto: Auto counts once the agent confirms its asking mode.
    auto_pick: bool,
    /// The asking mode was confirmed on this run without an intervening switch error or looser mode.
    asking_confirmed: bool,
    /// The core sent the asking mode again since the last prompt, so a refusal makes no loop.
    pub(super) asked_again: bool,
    /// The core answers the agent's requests in this pass.
    pub(super) answers: bool,
    /// Auto applies to this chat (project switch or `Auto` startup mode), independent of outside content.
    pub(super) auto_rule: bool,
    /// The user allowed the agent's own switch out of Auto to this mode: a new choice, stored at the end of the pass.
    pub(super) chosen: Option<CanonicalMode>,
    /// Per-project own-Auto worker state: never widens `allowed`, `ran_mode`, `start_mode` or `next_mode`.
    own_auto: OwnAuto,
}

#[derive(Debug, Clone, Default)]
struct OwnAuto {
    armed: bool,
    active: bool,
    tried: bool,
    sent: bool,
    lowered: bool,
    stop: bool,
    rpc: u64,
    watch_native_auto: bool,
    user_auto: bool,
    leave_auto: bool,
    leave_own: bool,
    leave_rpc: u64,
}

/// Strictness rank of a canonical mode: `Plan`/`Manual` (0) < `AcceptEdits` (1) < `Auto` (2) < `FullAccess` (3).
pub(crate) fn mode_rank(mode: CanonicalMode) -> u8 {
    crate::caps::rank(crate::caps::canonical::to_choice(mode)).unwrap_or(0)
}

/// The mode the agent works in for the user's choice. Auto is never a mode of the agent: it asks, and the core answers.
pub(super) fn native_mode(choice: CanonicalMode) -> CanonicalMode {
    match choice {
        CanonicalMode::Auto => CanonicalMode::Manual,
        other => other,
    }
}

/// The agent's mode allows more than the user's choice.
pub(super) fn above(now: CanonicalMode, choice: CanonicalMode) -> bool {
    mode_rank(now) > mode_rank(native_mode(choice))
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
            approval: None,
            advertised: Vec::new(),
            from_session_modes: false,
            current: None,
            reported: None,
            opened: None,
            in_flight: None,
            switch_rpc: 0,
            error: None,
            pending_restart: None,
            supports_skip,
            dropped_over_ceiling: false,
            dirty: false,
            lead_only: false,
            pending_setting: None,
            named: false,
            resume: None,
            previous: None,
            resumed: false,
            resume_answers_blocked: false,
            under_setting: false,
            held: false,
            auto_pick: false,
            asking_confirmed: false,
            asked_again: false,
            answers: false,
            auto_rule: false,
            chosen: None,
            own_auto: OwnAuto::default(),
        }
    }

    pub(crate) fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// The mode the agent last reported; `None` when it reported none or one the core does not know.
    pub(super) fn now(&self) -> Option<CanonicalMode> {
        let id = self.reported.as_deref()?;
        crate::caps::canonical::from_native(AgentKind::Acp, id)
    }

    /// The agent named no mode at all, or the one it is in has a name that the core does not know.
    fn none_known(&self) -> bool {
        match self.reported {
            Some(_) => self.now().is_none(),
            None => self.advertised.is_empty() && !self.dropped_over_ceiling,
        }
    }

    /// `now`, when it is within the seat's ceiling.
    pub(super) fn now_within(
        &self,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) -> Option<CanonicalMode> {
        within_ceiling(self.reported.as_deref()?, ceiling, allow_full)
    }

    /// Why `allowed` is not in effect, for a notice: the error of the switch to it, else what the agent reports.
    pub(super) fn why_not(&self, allowed: CanonicalMode) -> String {
        match (&self.error, &self.reported) {
            (Some((target, error)), _) if *target == allowed => error.clone(),
            (_, Some(id)) => format!("the agent reports {}", sanitize_error(id)),
            (_, None) => "the agent reports none".into(),
        }
    }

    fn stop_own_auto(&mut self) {
        self.own_auto.active = false;
        self.own_auto.tried = true;
        self.own_auto.rpc = 0;
        self.own_auto.leave_rpc = 0;
        self.own_auto.leave_own = false;
        self.own_auto.stop = true;
    }

    pub(super) fn clear_user_auto(&mut self) {
        self.own_auto.user_auto = false;
    }

    pub(super) fn watching_native_auto(mut self, watch: bool) -> Self {
        self.own_auto.watch_native_auto = watch;
        self
    }

    fn in_flight_is_default(&self) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|f| f.native_id == "default" && f.started.elapsed() < MODE_SWITCH_TIMEOUT)
    }

    /// The agent said which mode it is in, in an update or an answer, asked for or not, in time or late. A
    /// switch in flight no longer takes a bare Ok for the mode it asked for.
    fn said(&mut self, mode_id: Option<&str>) {
        self.approval = match (self.approval.take(), mode_id) {
            (Some(Approval::Next), Some(_)) => Some(Approval::Current),
            (current, Some(_)) if mode_id == self.reported.as_deref() => current,
            _ => None,
        };
        self.reported = mode_id.map(str::to_owned);
        if let Some(flight) = self.in_flight.as_mut() {
            flight.ok_is_set = false;
        }
        let now = self.now();
        if self.own_auto.active && now != Some(CanonicalMode::Auto) {
            self.stop_own_auto();
        }
        if self.own_auto.watch_native_auto {
            if mode_id == Some("default") {
                self.own_auto.leave_auto = false;
            } else if now == Some(CanonicalMode::Auto)
                && !self.own_auto.active
                && self.own_auto.rpc == 0
                && !self.own_auto.user_auto
                && !self.auto_pick
            {
                self.own_auto.leave_auto = true;
            }
        }
    }

    /// Invalidates the last reported mode after a malformed, truncated, or unverifiable mode
    /// notification so `current_mode()`, `mode_unmet()`, and `release()` fail closed until a valid
    /// mode is reported again.
    pub(super) fn invalidate_reported(&mut self) {
        self.dirty |= self.current.take().is_some();
        self.said(None);
        self.dropped_over_ceiling = true;
        self.asking_confirmed = false;
    }

    /// Tracks whether the asking mode is confirmed without an intervening error or looser mode.
    pub(super) fn note_asking(&mut self) {
        if self.held || self.now().is_some_and(|n| mode_rank(n) > 0) {
            self.asking_confirmed = false;
        } else if !self.in_flight()
            && self.error.is_none()
            && self.now() == Some(CanonicalMode::Manual)
        {
            self.asking_confirmed = true;
        }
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
        self.opened = self.now();
    }

    /// Parses `category == "mode"` from ACP `configOptions` (handshake or `config_option_update`).
    /// Never overwrites `current` or advertised modes once `session/modes` (`availableModes`) is authoritative.
    /// Returns `true` when `configOptions` reported a current mode id.
    pub(crate) fn apply_config(
        &mut self,
        config: &Value,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) -> bool {
        let malformed = has_malformed_config_mode_current(config);
        if malformed {
            self.invalidate_reported();
        }
        let Some((config_id, current, values)) = parse_config_mode_option(config) else {
            return false;
        };
        let current = (!malformed).then_some(current).flatten();
        let reported = current.is_some();
        if self.from_session_modes {
            if let Some(cur) = current {
                self.said(Some(&cur));
            }
            return reported;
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
        reported
    }

    /// Handles ACP `session/update` mode notifications (`current_mode_update`, `available_modes_update`,
    /// `modes_update`). Returns `true` when the update was a mode update.
    pub(crate) fn apply_update(
        &mut self,
        u: &Value,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) -> bool {
        let kind = u["sessionUpdate"].as_str().unwrap_or_default();
        if super::is_truncated(u) {
            if matches!(
                kind,
                "current_mode_update"
                    | "available_modes_update"
                    | "modes_update"
                    | "config_option_update"
            ) {
                self.invalidate_reported();
            }
            return false;
        }
        match kind {
            "current_mode_update" => {
                if let Some((list, current)) = parse_session_modes(u) {
                    let has_current = current.is_some();
                    self.set_session_modes(list, current, ceiling, allow_full);
                    if !has_current {
                        self.invalidate_reported();
                    }
                } else {
                    self.invalidate_reported();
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
                    let has_current = current.is_some();
                    self.set_session_modes(list, current, ceiling, allow_full);
                    if !has_current && has_current_mode_key(target) {
                        self.invalidate_reported();
                    }
                } else if has_current_mode_key(target) {
                    self.invalidate_reported();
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
        self.said(Some(&mode_id));
        let Some(canon) = within_ceiling(&mode_id, ceiling, allow_full) else {
            self.dropped_over_ceiling = true;
            return;
        };
        if self.dropped_over_ceiling {
            let cur_rank = self
                .current
                .as_deref()
                .and_then(|c| crate::caps::canonical::from_native(AgentKind::Acp, c))
                .map_or(0, mode_rank);
            if mode_rank(canon) > cur_rank {
                return;
            }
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

    /// The agent offers a mode whose name the core does not know.
    fn other_modes(&self) -> bool {
        self.advertised.iter().any(|m| m.canonical.is_none())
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
            ok_is_set: self.from_session_modes,
        });
        self.auto_pick = false;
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
        let Some(flight) = self.in_flight.take() else {
            // The switch ended at its 15 s: a mode its answer names is still where the agent is.
            if let Ok(Some(named)) = answer {
                self.set_current_checked(named, ceiling, allow_full);
            }
            return None;
        };
        let (canonical, prior) = (flight.canonical, flight.prior);
        self.dirty = true;
        match answer {
            Ok(named) => {
                // An Ok that names no mode is the one asked for only where it cannot name one and the agent
                // reported nothing since; else the agent is where it last said.
                if let Some(id) = named.or_else(|| flight.ok_is_set.then_some(flight.native_id)) {
                    self.said(Some(&id));
                }
                let Some(effective_id) = self.reported.clone() else {
                    let msg = "the agent did not say which mode it is in".to_string();
                    self.error = Some((canonical, msg.clone()));
                    return Some((canonical, Err(msg), None));
                };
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

/// Extracts a mode id from a late reply when `configOptions` did not already report the same mode.
pub(crate) fn unforwarded_mode_reply(result: &Value, cfg_forwarded: bool) -> Option<String> {
    let mode = extract_set_mode_reply(result)?;
    let covered = cfg_forwarded
        && parse_config_mode_option(&result["configOptions"])
            .and_then(|(_, cur, _)| cur)
            .as_deref()
            == Some(mode.as_str());
    (!covered).then_some(mode)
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

const CURRENT_MODE_KEYS: [&str; 4] = ["currentModeId", "currentMode", "current_mode_id", "modeId"];

fn has_current_mode_key(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|map| CURRENT_MODE_KEYS.iter().any(|k| map.contains_key(*k)))
}

fn current_mode_field(v: &Value) -> Option<String> {
    for key in CURRENT_MODE_KEYS {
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

fn is_mode_bearing_config_option(o: &Value) -> bool {
    o["category"] == "mode"
        || (o["category"].is_null()
            && o["id"]
                .as_str()
                .is_some_and(crate::caps::is_acp_mode_config_id))
}

fn is_mode_config_option(o: &Value) -> bool {
    is_mode_bearing_config_option(o)
        && o["type"] == "select"
        && o["id"]
            .as_str()
            .is_some_and(|id| !id.trim().is_empty() && id.len() <= 256)
}

fn has_malformed_config_mode_current(options: &Value) -> bool {
    options.as_array().is_some_and(|arr| {
        arr.iter()
            .filter(|o| is_mode_bearing_config_option(o))
            .any(|o| {
                o.get("currentValue")
                    .and_then(Value::as_str)
                    .and_then(valid_mode_id)
                    .is_none()
            })
    })
}

fn parse_config_mode_option(options: &Value) -> Option<(String, Option<String>, Vec<String>)> {
    let option = options
        .as_array()?
        .iter()
        .find(|o| is_mode_config_option(o))?;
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
            super::known().iter().find_map(|k| match k {
                super::KnownEntry::Agent(a) if a.name == name => Some(super::config::Entry {
                    name: a.name.clone(),
                    command: a.command.clone(),
                    args: a.args.clone(),
                    env: a.env.clone(),
                    display: None,
                }),
                _ => None,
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
        local_owner: bool,
    ) -> ModeState {
        let mut state = self.modes.mode_state(
            ceiling,
            allow_full,
            local_owner && self.strict_mode_ceiling.is_none(),
            self.spawned_with_skip,
        );
        let auto = CanonicalMode::Auto;
        if !self.has_live_mode(native_mode(auto)) {
            state.available.retain(|m| m.canonical != auto || !m.live);
        }
        if local_owner
            && self.core_auto_mode(auto)
            && crate::caps::rank(ceiling) >= Some(mode_rank(auto))
        {
            state.available.retain(|m| m.canonical != auto);
            if !self.mode_unmet() && self.modes.now() != Some(CanonicalMode::FullAccess) {
                state.available.push(AcpModeOption {
                    canonical: auto,
                    native: None,
                    live: true,
                    applies_after_restart: false,
                });
            }
        }
        state
    }
    /// On a resumed chat, or after a lower mode where Auto applies, the owner can enable this session's answers without
    /// changing startup settings.
    pub(crate) fn core_auto_mode(&self, mode: CanonicalMode) -> bool {
        (self.modes.resumed || self.modes.resume_answers_blocked && self.modes.auto_rule)
            && mode == CanonicalMode::Auto
            && !self.spawned_with_skip
            && !self.has_live_mode(mode)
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
    /// Persist the effective mode within the limit, independent of any choice for a future launch.
    pub(crate) fn next_mode(
        &self,
        now: Option<CanonicalMode>,
        ran_mode: Option<&str>,
    ) -> PermissionChoice {
        let mode = now.unwrap_or(CanonicalMode::Manual);
        let limit = self.effective_mode_limit().unwrap_or(mode);
        let choice = crate::caps::canonical::to_choice;
        let cap_rank =
            crate::caps::rank(crate::caps::resolve(self.last_ceiling.0, None)).unwrap_or(0);
        if limit == CanonicalMode::Auto && self.strict_ceiling_now().is_none()
            || !self.mode_unmet()
                && cap_rank >= mode_rank(CanonicalMode::Auto)
                && self.keeps_auto(ran_mode, self.modes.now())
        {
            return PermissionChoice::Auto;
        }
        crate::caps::meet(choice(mode), choice(limit))
    }
    pub(crate) fn named_by_user(&mut self, named: bool) {
        self.modes.named = named;
    }
    pub(crate) fn goes_on_at(&mut self, cap: PermissionChoice) {
        self.modes.resume = crate::caps::canonical::from_choice(cap);
        self.modes.resume_answers_blocked =
            crate::caps::rank(cap) < crate::caps::rank(PermissionChoice::Auto);
    }
    /// The mode of this start, named or stored in the settings; None: the agent's own. After `goes_on_at`.
    pub(crate) fn starts_in(&mut self, mode: Option<&str>) {
        let mode = mode.and_then(|m| crate::caps::canonical::from_native(AgentKind::Acp, m));
        self.modes.resume_answers_blocked |=
            mode.is_some_and(|mode| mode_rank(mode) < mode_rank(CanonicalMode::Auto));
    }
    pub(crate) fn resumed_from(&mut self, previous: Option<PermissionChoice>) {
        self.modes.resumed = previous.is_some();
        self.modes.previous = previous.and_then(crate::caps::canonical::from_choice);
    }
    /// Announce only the opening result. A later pick after a hold belongs to the user.
    pub(crate) fn note_resume(&mut self, now: Option<CanonicalMode>) {
        if self.mode_in_flight() || self.waiting_for_mode() {
            return;
        }
        let (Some(previous), Some(now)) = (self.modes.previous.take(), now) else {
            return;
        };
        // The choice is as high as before: only the core's answers are off, as they were (outside content).
        let kept = self.effective_mode_limit() == Some(CanonicalMode::Auto)
            && previous == CanonicalMode::Auto;
        if self.mode_unmet() || kept || mode_rank(now) >= mode_rank(previous) {
            return;
        }
        let off = if mode_rank(now) < mode_rank(CanonicalMode::Auto) {
            " Automatic answers are off."
        } else {
            ""
        };
        let label = crate::caps::canonical::label;
        self.notice(format!(
            "This chat resumed in {}. It was previously in {}.{off}",
            label(now),
            label(previous)
        ));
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
    /// Whether an effective `Auto` limit means core Auto (native `Manual` plus the three-acts rule).
    pub(super) fn core_auto(&self) -> bool {
        self.effective_mode_limit() == Some(CanonicalMode::Auto)
    }
    /// Whether this chat keeps Auto under an Auto limit: the asking mode is confirmed and Auto was chosen or the agent
    /// opened in Auto or higher.
    fn keeps_auto(&self, ran_mode: Option<&str>, confirmed: Option<CanonicalMode>) -> bool {
        let auto_or_higher = |m| mode_rank(m) >= mode_rank(CanonicalMode::Auto);
        self.core_auto()
            && confirmed == Some(CanonicalMode::Manual)
            && (self.modes.opened.is_some_and(auto_or_higher)
                || self.allowed.is_some_and(auto_or_higher)
                || ran_mode == Some(CanonicalMode::Auto.as_str()))
    }
    fn stop_own_auto(&mut self) {
        self.modes.stop_own_auto();
    }
    pub(crate) fn arm_own_auto(&mut self, on: bool) {
        self.modes.own_auto.armed = on;
        if !on {
            self.modes.own_auto.active = false;
            self.modes.own_auto.tried = true;
        }
    }
    pub(crate) fn own_auto_prepared(&self) -> bool {
        self.own_auto_prepared
    }
    pub(crate) fn own_auto_armed(&self) -> bool {
        self.modes.own_auto.armed
    }
    pub(crate) fn own_auto_active(&self) -> bool {
        self.modes.own_auto.active
    }
    pub(crate) fn own_auto_engaged(&self) -> bool {
        let own = &self.modes.own_auto;
        own.active || own.rpc != 0 || own.leave_auto
    }
    /// Once own Auto was asked for, the row is frozen: only a choice below the stored mode is kept, for the next start too.
    pub(super) fn store_choice(&self, meta: &mut crate::api::Session, choice: CanonicalMode) {
        if self.own_auto_sent() {
            let known = |mode: &str| crate::caps::canonical::from_native(AgentKind::Acp, mode);
            let next = crate::caps::canonical::to_choice(choice);
            if meta
                .next_mode
                .is_some_and(|stored| crate::caps::rank(next) < crate::caps::rank(stored))
            {
                meta.next_mode = Some(next);
            }
            let stored = meta.ran_mode.as_deref().and_then(known);
            if stored.is_none_or(|stored| mode_rank(choice) >= mode_rank(stored)) {
                return;
            }
        }
        meta.ran_mode = Some(choice.as_str().into());
    }
    pub(crate) fn own_auto_sent(&self) -> bool {
        self.modes.own_auto.sent
    }
    pub(crate) fn take_own_auto_stop(&mut self) -> bool {
        std::mem::take(&mut self.modes.own_auto.stop)
    }
    /// Pure in-memory eligibility and active-mode check; runs before any session I/O and after each pump.
    pub(crate) fn check_own_auto_right(&mut self, eligible: bool) {
        let oa = &self.modes.own_auto;
        if !oa.armed || oa.stop {
            return;
        }
        let ok = eligible && !oa.lowered;
        let in_auto = self.modes.now() == Some(CanonicalMode::Auto);
        if (!ok && (oa.active || oa.rpc != 0 || in_auto))
            || (oa.active && !in_auto)
            || (!oa.active && in_auto && oa.rpc == 0)
        {
            self.stop_own_auto();
        }
    }
    /// Checks eligibility, advertised `auto` mode, and `git remote -v`, then sends the one-way switch immediately.
    pub(crate) fn try_own_auto_switch(
        &mut self,
        eligible: bool,
        marked: bool,
        ceiling: PermissionChoice,
        cwd: &std::path::Path,
    ) -> bool {
        let oa = &self.modes.own_auto;
        if !(oa.armed
            && !oa.stop
            && eligible
            && !oa.lowered
            && marked
            && !oa.tried
            && !oa.active
            && self.session.is_some()
            && !self.prompting
            && self.asks.is_empty()
            && !self.modes.in_flight()
            && self.setting.is_none())
        {
            return false;
        }
        self.modes.own_auto.tried = true;
        if !self.has_live_mode(CanonicalMode::Auto)
            || !super::own_auto::push_remotes_blocked(cwd, &self.worker_env)
        {
            return false;
        }
        if self.send_mode_switch(CanonicalMode::Auto, ceiling) == Ok(true) {
            self.modes.own_auto.sent = true;
            self.modes.own_auto.rpc = self.modes.switch_rpc;
            return true;
        }
        false
    }
    /// The reported mode is looser than the limit allows, or not known (a turn-scoped `Plan` in `Auto` is allowed only after the asking mode was confirmed).
    pub(super) fn mode_above_limit(&self) -> bool {
        if self.modes.held || self.waiting_for_mode() || self.modes.own_auto.leave_auto {
            return true;
        }
        self.effective_mode_limit().is_some_and(|limit| {
            let native = if limit == CanonicalMode::Auto && self.modes.own_auto.active {
                CanonicalMode::Auto
            } else {
                native_mode(limit)
            };
            (self.spawned_with_skip && mode_rank(limit) < mode_rank(CanonicalMode::FullAccess))
                || (self.modes.now()).is_none_or(|now| {
                    mode_rank(now) > mode_rank(native)
                        || self.left_asking(limit, now) && !self.modes.asking_confirmed
                }) && !self.modeless()
        })
    }
    /// The agent's mode, as it last said, is looser than the owner allows, or it said none the core knows.
    /// The one question a prompt, a model set and a waiting row ask about the mode (`release`).
    pub(crate) fn mode_unmet(&self) -> bool {
        self.mode_above_limit()
            || self
                .effective_mode_limit()
                .zip(self.modes.now())
                .is_some_and(|(limit, now)| self.left_asking(limit, now))
    }
    /// In Auto the agent went into Plan: allowed for this turn, and the asking mode comes back before the next prompt.
    pub(super) fn left_asking(&self, allowed: CanonicalMode, now: CanonicalMode) -> bool {
        allowed == CanonicalMode::Auto && now == CanonicalMode::Plan && self.asks_natively()
    }
    /// Only a reported, unrecognised mode can use the approval to continue this turn. Under Auto the agent may ask to leave Plan.
    pub(super) fn mode_blocks_effects(&self) -> bool {
        let approved = self.modes.approval == Some(Approval::Current) && self.modes.now().is_none();
        self.mode_above_limit() && !approved
    }
    /// The agent has a mode in which it works and asks. The `ask` of an agent with other work modes only answers questions.
    fn asks_natively(&self) -> bool {
        let target = self.modes.live_target(CanonicalMode::Manual);
        target.is_some_and(|(id, _)| id != "ask" || !self.modes.other_modes())
    }
    /// Wait through Plan, then send the asking mode once between prompts. True while the result is pending.
    pub(super) fn ask_again(&mut self) -> bool {
        if self.modes.own_auto.active {
            return false;
        }
        let auto = self.core_auto();
        let left = self.modes.reported.is_some() && self.modes.now() != Some(CanonicalMode::Manual);
        if !(auto && left && self.asks_natively())
            || self.spawned_with_skip
            || self.modes.asked_again
        {
            return false;
        }
        if self.prompting || !self.asks.is_empty() {
            return !self.modes.held
                && self.modes.asking_confirmed
                && self.modes.now() == Some(CanonicalMode::Plan);
        }
        self.modes.asked_again = true;
        self.send_mode_switch(CanonicalMode::Manual, self.last_ceiling.0) == Ok(true)
    }
    pub(super) fn waiting_for_mode(&self) -> bool {
        self.modes.reported.is_none()
            && self.modes.error.is_none()
            && !self.modes.held
            && !self.modes.dropped_over_ceiling
            && (self.modes.under_setting || self.modes.pending_setting.is_some())
            && self.modes.advertised.iter().any(|m| m.canonical.is_some())
    }
    /// The agent is in no mode that the core knows, and only its lead limits it: there is no mode to wait for. Its start flags
    /// and the core's answers to its asks are held all the same.
    pub(super) fn modeless(&self) -> bool {
        self.modes.lead_only && self.modes.none_known()
    }
    pub(crate) fn reported_mode(&self) -> Option<&str> {
        self.modes.reported.as_deref()
    }
    pub(super) fn expire_mode_timeout(&mut self) {
        let (ceiling, allow_full) = self.last_ceiling;
        let Some((_, revert)) = self.modes.expire_in_flight(ceiling, allow_full) else {
            return;
        };
        self.client.clear_mode_setting();
        if std::mem::take(&mut self.modes.own_auto.rpc) != 0
            || std::mem::take(&mut self.modes.own_auto.leave_rpc) != 0
        {
            self.stop_own_auto();
            return;
        }
        self.modes.asking_confirmed = false;
        self.modes.held |= self.modes.reported.is_none() && self.effective_mode_limit().is_some();
        if let Some(target) = revert {
            self.send_best_effort_revert(target, ceiling);
        }
        // A seat this leaves looser than the owner allows says so itself (`judge`).
        if !self.mode_unmet() {
            self.notice("Mode change failed: mode switch timed out".into());
            self.apply_want();
        }
    }
    #[cfg(test)]
    pub(crate) fn backdate_mode_in_flight(&mut self, ago: Duration) {
        self.modes.backdate_in_flight(ago);
    }
    /// Active strict live-mode ceiling on this ACP handle, if any.
    pub fn strict_mode_ceiling(&self) -> Option<CanonicalMode> {
        self.strict_mode_ceiling
    }
    /// A mode request approved on a card cannot turn automatic answers back on.
    pub(crate) fn strict_allows_auto(&self) -> bool {
        !self.modes.resume_answers_blocked
            && self
                .strict_ceiling_now()
                .is_none_or(|strict| mode_rank(CanonicalMode::Auto) <= mode_rank(strict))
    }
    /// Monotonically enforces a strict live-mode ceiling (e.g. clamped hand-off): `require_startup_mode`
    /// never skips enforcement, and `release()` refuses delivery until live reported mode is `<= ceiling`.
    pub fn enforce_strict_mode_ceiling(&mut self, ceiling: CanonicalMode) {
        if self
            .strict_mode_ceiling
            .is_none_or(|old| mode_rank(old) > mode_rank(ceiling))
        {
            self.strict_mode_ceiling = Some(ceiling);
            self.modes.asked_again = false;
        }
        self.end_approval();
    }
    /// `enforce_strict_mode_ceiling` for a start that a lead limits.
    pub(crate) fn hold_to_lead(&mut self, cap: PermissionChoice) {
        let ceiling = crate::caps::canonical::from_choice(cap);
        if let Some(ceiling) = ceiling.filter(|c| *c != CanonicalMode::FullAccess) {
            self.modes.lead_only = self.strict_mode_ceiling.is_none();
            self.enforce_strict_mode_ceiling(ceiling);
        }
    }
    /// After an unknown opening mode, build → plan → build is still the agent's own.
    pub(super) fn apply_startup_setting(&mut self, opening: bool) {
        // Without an asking mode an agent that opens in Plan has a work mode of its own name.
        let only_plans = (CanonicalMode::Plan, CanonicalMode::Auto);
        if let Some(want) = self.modes.pending_setting
            && self.modes.advertised.iter().any(|m| m.canonical.is_some())
            && (self
                .modes
                .now()
                .is_some_and(|now| above(now, want) || opening && (now, want) != only_plans)
                || opening && self.has_live_mode(want)
                || want == CanonicalMode::Auto
                    && self.modes.reported.is_some()
                    && self.asks_natively()
                || self.modes.reported.is_none() && self.modes.dropped_over_ceiling)
        {
            self.allowed = self
                .allowed
                .filter(|limit| mode_rank(*limit) <= mode_rank(want))
                .or(self.modes.pending_setting.take());
            // The user's approval of this report is newer than the startup setting.
            if self.modes.approval == Some(Approval::Next) {
                self.modes.approval = None;
            }
            self.modes.under_setting = true;
        }
    }
    /// The user's settled choice for an ordinary start or load.
    fn startup_setting(&self, meta: &crate::api::Session) -> Option<CanonicalMode> {
        if meta.read_only
            || meta.parent.is_some()
            || meta.no_mcp
            || meta.teammate.is_some() && !self.modes.named
            || meta.schedule.is_some()
            || meta.side_chat
            || self.spawned_with_skip
        {
            return None;
        }
        crate::caps::canonical::from_native(AgentKind::Acp, meta.ran_mode.as_deref()?)
            .filter(|m| *m != CanonicalMode::FullAccess)
    }
    pub(super) fn apply_ready_modes(
        &mut self,
        meta: &crate::api::Session,
        modes: &Value,
        config: &Value,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        self.modes.own_auto.user_auto = self.startup_setting(meta) == Some(CanonicalMode::Auto);
        self.modes.apply_ready(modes, config, ceiling, allow_full);
        // Reports before this answer shut the gate too, but the user's choice was not known then.
        if self.modes.own_auto.user_auto {
            self.modes.own_auto.leave_auto = false;
        }
    }
    /// Sends one switch to `"default"` while the native-Auto gate is set (or attaches to main's in-flight `"default"`).
    pub(super) fn enforce_leave_auto(&mut self) {
        if !self.modes.own_auto.leave_auto
            || self.modes.own_auto.leave_rpc != 0
            || self.modes.own_auto.stop
            || self.session.is_none()
        {
            return;
        }
        if self.modes.in_flight_is_default() {
            self.modes.own_auto.leave_rpc = self.modes.switch_rpc;
            self.modes.own_auto.leave_own = false;
            return;
        }
        if self.modes.in_flight() {
            return;
        }
        let has_default = self
            .modes
            .live_target(CanonicalMode::Manual)
            .is_some_and(|(id, _)| id == "default");
        if has_default
            && self.send_mode_switch(CanonicalMode::Manual, self.last_ceiling.0) == Ok(true)
        {
            self.modes.own_auto.leave_rpc = self.modes.switch_rpc;
            self.modes.own_auto.leave_own = true;
        } else {
            self.stop_own_auto();
        }
    }
    /// Record the setting before deciding whether an exact startup switch is possible.
    pub(super) fn require_startup_mode(
        &mut self,
        meta: &crate::api::Session,
        ceiling: PermissionChoice,
        answers: bool,
    ) {
        self.modes.pending_setting = self.startup_setting(meta);
        let lower_only = self.modes.pending_setting.is_none() && self.modes.resume.is_some();
        self.modes.pending_setting = self.modes.pending_setting.or(self.modes.resume.take());
        // The core answers for this chat, so its choice is Auto, whoever set it.
        if self.modes.pending_setting.is_none()
            && self.effective_mode_limit().is_none()
            && answers
            && !self.spawned_with_skip
        {
            self.modes.pending_setting = Some(CanonicalMode::Auto);
        }
        self.apply_startup_setting(true);
        self.take_allowed_switch();
        let setting = self.modes.pending_setting.or(self.allowed);
        // Own and terminal resumes keep a known lower mode. An unknown opening still needs a switch.
        let now = self.modes.now();
        if lower_only
            && let (Some(current), Some(limit)) = (now, setting)
            && mode_rank(current) <= mode_rank(limit)
            && limit != CanonicalMode::Auto
        {
            return;
        }
        // A setting at or below the strict ceiling counts; a lower-only resume keeps a lower opening mode.
        let below = |strict| {
            setting.is_some_and(|want| {
                mode_rank(want) < mode_rank(strict) || !lower_only && want == strict
            })
        };
        if let Some(strict) = self.strict_mode_ceiling.filter(|strict| !below(*strict)) {
            self.enforce_strict_mode_ceiling(strict);
            let want = native_mode(strict);
            if (self.mode_unmet() || now.is_none() && (want == strict || self.asks_natively()))
                && let Some((native, _)) = self.modes.live_target(want)
                && crate::caps::check_acp_mode_option(ceiling, native).is_ok()
            {
                self.switch_at_start(want, ceiling);
            }
            return;
        }
        // An Auto that is not in force yet waits for the agent's first report.
        let set =
            |choice: &CanonicalMode| native_mode(*choice) == *choice || self.allowed == setting;
        let Some(want) = setting.filter(set).map(native_mode) else {
            return;
        };
        let Some((native, _)) = self.modes.live_target(want) else {
            return;
        };
        if now != Some(want) && crate::caps::check_acp_mode_option(ceiling, native).is_ok() {
            self.switch_at_start(want, ceiling);
        }
    }
    /// Without an opening report a bare startup reply cannot establish the agent's mode.
    fn switch_at_start(&mut self, want: CanonicalMode, ceiling: PermissionChoice) {
        self.modes.asked_again = true;
        if self.send_mode_switch(want, ceiling).is_err() && self.modes.reported.is_none() {
            self.modes.error = Some((want, "could not send the mode change".into()));
            self.modes.held = true;
        } else if let Some(flight) = self.modes.in_flight.as_mut() {
            flight.ok_is_set &= self.modes.reported.is_some();
        }
    }
    /// The answer to a mode switch: the whole config in it is what the agent runs on now, then the switch ends.
    pub(super) fn handle_mode_set(
        &mut self,
        meta: &mut crate::api::Session,
        rpc: u64,
        answer: Result<Value, String>,
        ceiling: PermissionChoice,
        allow_full: bool,
    ) {
        if let Ok(result) = &answer {
            self.config(meta, &result["configOptions"], ceiling, allow_full);
        }
        let rpc_err = answer.is_err();
        let answer = answer.map(|result| extract_set_mode_reply(&result));
        // A queued answer can outlive its switch. Keep its report without completing a later pick.
        if rpc != self.modes.switch_rpc {
            if let Ok(Some(id)) = answer {
                self.modes.set_current_checked(id, ceiling, allow_full);
            }
            return;
        }
        let picked = std::mem::take(&mut self.modes.auto_pick);
        let was_own_auto = self.modes.own_auto.rpc != 0 && rpc == self.modes.own_auto.rpc;
        let was_leave = self.modes.own_auto.leave_rpc != 0 && rpc == self.modes.own_auto.leave_rpc;
        let was_leave_own = was_leave && self.modes.own_auto.leave_own;
        let done = self.modes.finish_switch(answer, ceiling, allow_full);
        if was_own_auto {
            self.modes.own_auto.rpc = 0;
        }
        if was_leave {
            self.modes.own_auto.leave_rpc = 0;
            self.modes.own_auto.leave_own = false;
        }
        let Some((asked, outcome, revert)) = done else {
            if was_leave {
                self.stop_own_auto();
            }
            self.take_allowed_switch();
            return;
        };
        self.modes.held |= self.modes.reported.is_none() && self.effective_mode_limit().is_some();
        if was_own_auto {
            self.finish_own_auto_switch(rpc_err, &outcome, ceiling);
            return;
        }
        let left = !rpc_err && self.modes.reported.as_deref() == Some("default");
        if was_leave && (self.modes.own_auto.leave_auto || !left) {
            self.stop_own_auto();
            return;
        }
        if was_leave_own {
            self.modes.held = false;
            return;
        }
        if self.modes.own_auto.stop {
            return;
        }
        if let Some(target) = revert {
            self.send_best_effort_revert(target, ceiling);
        }
        match outcome {
            Ok(effective) => {
                if self.modes.held && (effective != asked || !self.has_live_mode(asked)) {
                    return;
                }
                self.modes.held = false;
                self.modes.under_setting |= self.modes.pending_setting.take().is_some();
                if self.modes.own_auto.sent {
                    return;
                }
                if picked && effective == CanonicalMode::Manual {
                    self.modes.own_auto.user_auto = true;
                    self.modes.resume_answers_blocked = false;
                    self.allowed = Some(CanonicalMode::Auto);
                    meta.ran_mode = Some(CanonicalMode::Auto.as_str().into());
                }
                // Keep chosen Auto/higher, and keep automatic answers when an Auto limit lowered an agent that opened in Auto/higher.
                if asked == CanonicalMode::Manual
                    && self.keeps_auto(meta.ran_mode.as_deref(), Some(effective))
                {
                    meta.ran_mode = Some(CanonicalMode::Auto.as_str().into());
                    return;
                }
                meta.ran_mode = Some(effective.as_str().into());
                // The owner's looser pick is in effect (never above any strict hand-off ceiling).
                if (self.allowed).is_some_and(|a| mode_rank(effective) > mode_rank(a))
                    && (self.strict_mode_ceiling)
                        .is_none_or(|s| mode_rank(effective) <= mode_rank(s))
                {
                    self.allowed = Some(effective);
                }
            }
            // A seat this leaves looser than the owner allows says so itself (`judge`).
            Err(error) => {
                // Keep asking_confirmed when the agent refused a pick and stayed confirmed in Manual.
                if self.modes.held
                    || self.modes.dropped_over_ceiling()
                    || self.modes.now() != Some(CanonicalMode::Manual)
                {
                    self.modes.asking_confirmed = false;
                }
                if !self.mode_unmet() {
                    self.notice(format!("Mode change failed: {error}"));
                }
            }
        }
    }
    fn finish_own_auto_switch(
        &mut self,
        rpc_err: bool,
        outcome: &Result<CanonicalMode, String>,
        ceiling: PermissionChoice,
    ) {
        let cap_rank = crate::caps::rank(crate::caps::resolve(ceiling, None)).unwrap_or(0);
        let oa = &self.modes.own_auto;
        let refused_in_manual = rpc_err
            && !self.modes.dropped_over_ceiling()
            && self.modes.now() == Some(CanonicalMode::Manual);
        if matches!(outcome, Ok(CanonicalMode::Auto))
            && oa.armed
            && !oa.lowered
            && !oa.stop
            && cap_rank >= mode_rank(CanonicalMode::Auto)
        {
            self.modes.own_auto.active = true;
            self.modes.held = false;
        } else if !refused_in_manual {
            self.stop_own_auto();
        }
    }
    pub(super) fn update_ceiling(&mut self, ceiling: PermissionChoice, allow_full: bool) {
        if self.last_ceiling != (ceiling, allow_full) {
            self.end_approval();
            self.last_ceiling = (ceiling, allow_full);
        }
    }
    /// Starts a live `session/set_mode` (or mode `session/set_config_option`) RPC for an advertised mode.
    pub fn start_live_mode_switch(
        &mut self,
        canonical: CanonicalMode,
        ceiling: PermissionChoice,
    ) -> Result<bool, String> {
        self.update_ceiling(ceiling, self.last_ceiling.1);
        self.expire_mode_timeout();
        self.session.as_ref().ok_or("agent is starting")?;
        if let Some(strict) = self.strict_mode_ceiling
            && mode_rank(canonical) > mode_rank(strict)
        {
            return Err("caps_escalation_denied: mode exceeds hand-off permission ceiling".into());
        }
        if mode_rank(canonical) < mode_rank(CanonicalMode::Auto) {
            self.modes.own_auto.lowered = true;
            self.modes.own_auto.tried = true;
            if self.modes.own_auto.active || self.modes.own_auto.rpc != 0 {
                self.stop_own_auto();
                return Ok(false);
            }
        }
        // A `want` that waits for the mode is no reason to refuse the mode.
        if self.prompting
            || !self.asks.is_empty()
            || self.modes.in_flight()
            || self.setting.is_some()
        {
            return Err("switch when the agent is idle".into());
        }
        let core_auto = self.core_auto_mode(canonical);
        if core_auto && (self.mode_unmet() || self.modes.now() == Some(CanonicalMode::FullAccess)) {
            return Err("this agent does not support that mode".into());
        }
        let native = native_mode(canonical);
        let sent = !core_auto && self.send_mode_switch(native, ceiling)?;
        self.modes.auto_pick = sent && native != canonical;
        if canonical != CanonicalMode::Auto {
            self.modes.own_auto.user_auto = false;
        } else if !sent {
            self.modes.own_auto.user_auto = true;
        }
        // A lower pick overrides the project's automatic answers.
        self.modes.resume_answers_blocked |= mode_rank(canonical) < mode_rank(CanonicalMode::Auto);
        self.modes.previous = None;
        self.modes.dirty |= self.modes.pending_restart.take().is_some();
        self.end_approval();
        if core_auto {
            self.modes.clear_error();
            self.modes.resume_answers_blocked = false;
            self.modes.asked_again = false; // the start can have used the one try
            // An unknown native mode stays usable. A later known higher report still counts.
            self.allowed = self.modes.now().map(|_| canonical);
            self.modes.pending_setting = self.allowed.is_none().then_some(canonical);
            self.modes.under_setting = self.allowed.is_some();
            self.take_allowed_switch();
            return Ok(false);
        }
        // The owner's pick is what the seat allows from now, whether or not the agent takes it; a looser one
        // than before only once it is in effect (`handle_mode_set`), so a pick that fails allows nothing new.
        if !sent || (self.allowed).is_none_or(|a| mode_rank(canonical) <= mode_rank(a)) {
            self.allowed = Some(canonical);
        }
        if !sent {
            self.modes.held = false;
            if canonical == CanonicalMode::Auto {
                self.modes.resume_answers_blocked = false;
            }
            self.modes.under_setting |= self.modes.pending_setting.take().is_some();
            self.take_allowed_switch();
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
        self.modes.switch_rpc = match source {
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
        };
        self.modes.begin_switch(canonical, native_id);
        Ok(true)
    }
}
