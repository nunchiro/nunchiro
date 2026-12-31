//! ACP model and thinking-level config option switching (UX-MID-01 §5.3).
use super::{Acp, ModelOption};
use crate::api::Session;
use serde_json::{Value, json};
use std::sync::atomic::Ordering::Release;
use std::time::Instant;

/// The `session/set_config_option` in flight: the thinking level, or the model.
pub(super) struct Setting {
    pub(super) effort: bool,
    pub(super) value: String,
    pub(super) since: Instant,
    /// The agent answered Ok without saying what it runs on: the set ends once it does (or in 15 s).
    pub(super) acked: bool,
}

/// A hand-off's row that waits in this seat's queue, and the model, level, and strict permission
/// ceiling it must go in on (`None`: any).
pub(super) struct Handoff {
    pub(super) row: String,
    model: Option<String>,
    effort: Option<String>,
    pub(super) strict_ceiling: Option<crate::api::CanonicalMode>,
}

/// Why a set counts as not applied after 15 s.
pub(super) fn no_report(acked: bool) -> &'static str {
    if acked {
        "the agent did not report it in 15 s"
    } else {
        "no answer in 15 s"
    }
}

impl Acp {
    pub fn validate_switch(&self, model: Option<&str>, effort: Option<&str>) -> Result<(), String> {
        self.session.as_ref().ok_or("agent is starting")?;
        self.mode_first()?;
        if let Some(m) = model {
            self.listed(false, m)?;
        }
        if let Some(e) = effort {
            self.listed(true, e)?;
        }
        Ok(())
    }

    /// No model or level is taken while the seat's permission mode is not in effect, so neither waits for
    /// the other.
    fn mode_first(&self) -> Result<(), String> {
        match &self.mode_blocked {
            Some(why) if self.mode_unmet() => {
                Err(format!("set this chat's permission mode first: {why}"))
            }
            _ => Ok(()),
        }
    }

    pub fn switch_in_flight(&self) -> bool {
        self.setting.is_some() || self.want.is_some() && !self.mode_unmet()
    }

    pub fn mode_in_flight(&self) -> bool {
        self.modes.in_flight()
    }

    pub fn take_switch_error(&mut self) -> Option<String> {
        self.switch_error.take()
    }

    pub fn take_switch_dirty(&mut self) -> bool {
        std::mem::take(&mut self.switch_dirty)
    }

    /// Strictest live-mode ceiling across this handle and all queued hand-off rows.
    pub(super) fn strict_ceiling_now(&self) -> Option<crate::api::CanonicalMode> {
        self.strict_mode_ceiling
            .into_iter()
            .chain(self.handoffs.iter().filter_map(|h| h.strict_ceiling))
            .min_by_key(|m| super::modes::mode_rank(*m))
    }

    /// Strictest mode limit across `allowed`, `strict_mode_ceiling`, and queued hand-offs.
    pub(super) fn effective_mode_limit(&self) -> Option<crate::api::CanonicalMode> {
        self.allowed
            .into_iter()
            .chain(self.strict_ceiling_now())
            .min_by_key(|m| super::modes::mode_rank(*m))
    }

    /// The one check before anything goes into the seat, for a waiting row (`ready`) and for the prompt itself:
    /// nothing is being changed, and each value the seat requires (the owner's permission mode, any strict hand-off
    /// permission ceiling, and a hand-off's model and level) is the one the agent last reported in effect.
    pub(super) fn release(&self) -> Result<(), String> {
        self.session.as_ref().ok_or("agent is starting")?;
        if self.prompting || self.modes.in_flight() || self.setting.is_some() {
            return Err("agent is busy".into());
        }
        if self.mode_unmet() {
            let why = self.mode_blocked.as_deref();
            return Err(why.unwrap_or("its permission mode is not set yet").into());
        }
        if let Some(strict) = self.strict_ceiling_now()
            && ((self.spawned_with_skip
                && super::modes::mode_rank(strict)
                    < super::modes::mode_rank(crate::api::CanonicalMode::FullAccess))
                || self.modes.now().is_none_or(|now| {
                    super::modes::mode_rank(now) > super::modes::mode_rank(strict)
                }) && !self.modeless())
        {
            return Err("its permission mode exceeds hand-off ceiling".into());
        }
        if self.want.is_some() || self.handoffs.iter().any(|h| self.unmet(h).is_some()) {
            return Err("its model or thinking level is not set yet".into());
        }
        Ok(())
    }

    /// The first part of a hand-off's pick that is not in effect: whether it is the level, and its value.
    fn unmet<'a>(&self, handoff: &'a Handoff) -> Option<(bool, &'a str)> {
        [(false, &handoff.model), (true, &handoff.effort)]
            .into_iter()
            .filter_map(|(effort, pick)| Some((effort, pick.as_deref()?)))
            .find(|(effort, value)| !self.in_effect.is(*effort, value))
    }

    /// The hand-off queued as `row` goes in only on this model, level, and optional strict ceiling.
    pub fn hold_handoff(
        &mut self,
        row: String,
        model: Option<String>,
        effort: Option<String>,
        strict_ceiling: Option<crate::api::CanonicalMode>,
    ) {
        if let Some(ceiling) = strict_ceiling {
            self.modes.lead_only = false;
            self.enforce_strict_mode_ceiling(ceiling);
        } else {
            self.end_approval();
        }
        self.handoffs.push(Handoff {
            row,
            model,
            effort,
            strict_ceiling,
        });
    }

    /// The hand-off rows that will not go in (`Sessions::refresh` shows them stopped).
    pub fn take_stopped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.stopped)
    }

    /// The model and level this agent runs on once what is being set is set, and whether anything is.
    pub fn heading(&self) -> ((Option<&str>, Option<&str>), bool) {
        let part = |effort: bool| {
            let want =
                (self.want.as_ref()).and_then(|(m, e)| if effort { e } else { m }.as_deref());
            let set = self.setting.as_ref().filter(|s| s.effort == effort);
            let now = if effort {
                &self.in_effect.effort
            } else {
                &self.in_effect.model
            };
            want.or(set.map(|s| s.value.as_str())).or(now.as_deref())
        };
        let switching = self.session.is_none()
            || self.setting.is_some()
            || self.want.is_some()
            || self.modes.in_flight();
        ((part(false), part(true)), switching)
    }

    /// After each pass, with nothing left to wait for, what the seat requires and the agent does not report
    /// in effect will not come by itself: the chat says so, and the hand-offs waiting on it are stopped. The one place
    /// a seat is blocked on its mode, and where it is let go again.
    pub(super) fn judge(&mut self) {
        if self.session.is_none() {
            return;
        }
        self.enforce_leave_auto();
        if self.modes.in_flight() || self.setting.is_some() {
            return;
        }
        self.take_allowed_switch();
        if self.waiting_for_mode() || self.ask_again() {
            return;
        }
        if let Some(allowed) = self.effective_mode_limit().filter(|_| self.mode_unmet()) {
            if self.mode_blocked.is_none() || !self.handoffs.is_empty() {
                self.block_mode(allowed);
            }
            return;
        }
        self.mode_blocked = None;
        self.apply_want(); // one that waited for the mode
        // A turn that runs may still change it; the pick counts when its text can go in.
        if self.want.is_none() && self.setting.is_none() && !self.prompting {
            self.fail_picks(None, "the agent runs on another one");
        }
    }

    /// Stops the hand-offs whose pick is not in effect (`part`: only those waiting on the level, or on the model) and
    /// what was still to be set for them, so no level goes onto the wrong model; the chat names the pick. True when
    /// one was.
    fn fail_picks(&mut self, part: Option<bool>, why: &str) -> bool {
        let mut named = None;
        let (mut kept, mut failed) = (vec![], vec![]);
        for handoff in std::mem::take(&mut self.handoffs) {
            match self.unmet(&handoff) {
                Some((effort, value)) if part.is_none_or(|p| p == effort) => {
                    named.get_or_insert((effort, value.to_string()));
                    failed.push(handoff.row);
                }
                _ => kept.push(handoff),
            }
        }
        self.handoffs = kept;
        self.stopped.extend(failed);
        let Some((effort, value)) = named else {
            return false;
        };
        self.want = None;
        let what = if effort { "thinking level" } else { "model" };
        self.notice(format!("The {what} {value} picked for this chat could not be set ({why}). Your message was not sent; Cancel send puts it back in the box."));
        true
    }

    /// The seat takes no prompt (`release`) and no model until the agent is in a mode the owner allows.
    fn block_mode(&mut self, allowed: crate::api::CanonicalMode) {
        let native = super::modes::native_mode(allowed);
        let why = if native != allowed && !self.has_live_mode(native) {
            "Auto needs a mode that asks for permission, and this agent offers none".into()
        } else {
            format!(
                "the permission mode {} is not in effect ({})",
                native.as_str(),
                self.modes.why_not(native)
            )
        };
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

    pub(super) fn end_approval(&mut self) {
        self.modes.approval = None;
        self.client
            .gate
            .blocked
            .fetch_or(self.mode_unmet(), Release);
    }

    pub(super) fn take_allowed_switch(&mut self) {
        use super::modes::{Approval, above, mode_rank};
        let (ceiling, allow_full) = self.last_ceiling;
        self.apply_startup_setting(false);
        if self.modes.approval == Some(Approval::Current)
            && !self.modes.held
            && !self.modes.in_flight()
            && self.allowed.is_some()
            && let Some(now) = self.modes.now_within(ceiling, allow_full)
            && (self.strict_mode_ceiling).is_none_or(|s| mode_rank(now) <= mode_rank(s))
        {
            // Plan and the asking mode are both within Auto: the choice stays. Its own auto mode is no mode of the agent here.
            if now != crate::api::CanonicalMode::Auto {
                if self.allowed != Some(crate::api::CanonicalMode::Auto) {
                    self.allowed = Some(now);
                } else if mode_rank(now) > 0 {
                    // The user's yes to another mode is a new choice: the core's answers end with Auto.
                    (self.allowed, self.modes.chosen) = (Some(now), Some(now));
                    (self.modes.answers, self.modes.resume_answers_blocked) = (false, true);
                    self.modes.clear_user_auto();
                }
            }
            self.modes.approval = None;
        }
        // Observe each report, including consecutive changes in a single pump pass.
        if self.modes.under_setting
            && let (Some(limit), Some(now)) = (self.allowed, self.modes.now())
            && above(now, limit)
            && !(self.own_auto_active()
                && limit == crate::api::CanonicalMode::Auto
                && now == crate::api::CanonicalMode::Auto)
        {
            self.modes.held = true;
            self.modes.approval = None;
        }
        self.modes.note_asking();
        let blocked = self.session.is_none() || self.mode_blocks_effects();
        self.client.gate.blocked.store(blocked, Release);
        self.client
            .gate
            .auto
            .store(self.terminal_in_auto(), Release);
    }

    pub(super) fn notice(&mut self, text: String) {
        self.flush();
        self.push(json!({"kind":"message","role":"assistant","notice":true,"text":text}));
    }

    /// §5.3: for an owner pick, a failed model step must not continue to the effort step.
    pub(super) fn end_owner_switch(&mut self, error: String) {
        self.want = None;
        self.owner_switch = false;
        self.switch_error = Some(error);
        self.switch_dirty = true;
    }

    /// The answer to a model or level set: the whole config in it is what the agent runs on now. An Ok that does not
    /// say what the set part is leaves it unknown, and the set waits for the agent's next report.
    pub(super) fn handle_config_set(
        &mut self,
        meta: &mut Session,
        answer: Result<Value, String>,
        ceiling: crate::api::PermissionChoice,
        allow_full: bool,
    ) {
        let Some(set) = self.setting.take() else {
            // The set ended at its 15 s with this answer still unread: what it says the agent runs on (its
            // mode too) counts all the same.
            if let Ok(result) = &answer {
                let has_cfg = result["configOptions"].is_array();
                let mode = super::modes::unforwarded_mode_reply(result, has_cfg);
                self.apply_late_reply(
                    meta,
                    has_cfg.then_some(&result["configOptions"]),
                    mode.as_deref(),
                    ceiling,
                    allow_full,
                );
            }
            return;
        };
        match answer {
            Ok(result) => {
                if !self.in_effect.is(set.effort, &set.value) {
                    *self.in_effect.part(set.effort) = None;
                }
                let has_cfg = result["configOptions"].is_array();
                let mode = super::modes::unforwarded_mode_reply(&result, has_cfg);
                self.config(meta, &result["configOptions"], ceiling, allow_full);
                if let Some(mode_id) = mode {
                    self.apply_late_reply(meta, None, Some(&mode_id), ceiling, allow_full);
                }
                if self.in_effect.part(set.effort).is_none() {
                    self.setting = Some(Setting { acked: true, ..set });
                    return;
                }
                self.finish_setting(&set);
            }
            Err(error) => {
                if !self.fail_picks(Some(set.effort), &error) {
                    let what = if set.effort {
                        "Thinking level"
                    } else {
                        "Model"
                    };
                    self.notice(format!("{what} change failed: {error}"));
                }
                if self.owner_switch {
                    return self.end_owner_switch(error);
                }
                self.apply_want();
            }
        }
    }

    /// An update said what the agent runs on: ends a set it had answered without saying so.
    pub(super) fn config_reported(&mut self) {
        let told = |s: &mut Setting| s.acked && self.in_effect.is(s.effort, &s.value);
        if let Some(set) = self.setting.take_if(told) {
            self.finish_setting(&set);
        }
    }

    /// The agent said what it runs on after `set`: the next part, when it is what was asked for or nobody needs it.
    fn finish_setting(&mut self, set: &Setting) {
        if !self.in_effect.is(set.effort, &set.value) {
            self.fail_picks(Some(set.effort), "the agent kept another one");
        }
        self.apply_want();
        if self.owner_switch && self.setting.is_none() && self.want.is_none() {
            self.owner_switch = false;
            self.switch_dirty = true;
        }
    }

    /// A model or level set with no answer, or none that says what the agent runs on, ends after 15 s: not applied,
    /// and what it runs on is unknown until it says so.
    pub(super) fn expire_setting(&mut self, meta: &mut Session) {
        let old = |s: &mut Setting| s.since.elapsed() >= super::modes::MODE_SWITCH_TIMEOUT;
        let Some(set) = self.setting.take_if(old) else {
            return;
        };
        self.client.clear_setting();
        *self.in_effect.part(set.effort) = None;
        self.show_in_effect(meta);
        self.fail_picks(Some(set.effort), no_report(set.acked));
        self.want = None;
        if self.owner_switch {
            self.end_owner_switch(no_report(set.acked).into());
        }
    }

    #[cfg(test)]
    pub(crate) fn backdate_setting(&mut self, ago: std::time::Duration) {
        if let Some(set) = self.setting.as_mut() {
            set.since = Instant::now().checked_sub(ago).unwrap_or(set.since);
        }
    }

    /// The agent's option for the model (ticket 358) or the thinking level (ticket 994), when it listed `value` in it:
    /// only a value the agent itself listed is ever sent back.
    pub(super) fn listed(&self, effort: bool, value: &str) -> Result<&ModelOption, String> {
        let has = |o: &&ModelOption| o.models.iter().any(|m| m.value == value);
        if effort {
            // The refusal an ACP effort always got stays for what the agent did not list.
            return self
                .efforts
                .as_ref()
                .filter(has)
                .ok_or_else(|| "an ACP agent's effort is set in the agent".to_string());
        }
        let option = self.models.as_ref().ok_or("this agent reports no models")?;
        if !has(&option) {
            return Err("this agent did not report that model".into());
        }
        Ok(option)
    }

    /// Ticket 358: asks the agent to run `model`, which must be one it reported; ticket 994: and at `effort`, which
    /// must be a thinking level it listed. Refused before anything is sent; the session's model and effort change when
    /// the agent answers.
    pub fn switch(&mut self, model: Option<String>, effort: Option<String>) -> Result<(), String> {
        self.expire_mode_timeout();
        self.session.as_ref().ok_or("agent is starting")?;
        self.mode_first()?;
        if self.prompting
            || !self.asks.is_empty()
            || self.setting.is_some()
            || self.want.is_some()
            || self.modes.in_flight()
        {
            return Err("switch when the agent is idle".into());
        }
        for (effort, value) in [(false, &model), (true, &effort)] {
            if let Some(value) = value {
                self.listed(effort, value)?;
            }
        }
        self.owner_switch = true;
        self.switch_error = None;
        self.want_inner(model, effort, true);
        Ok(())
    }

    /// Ticket 994: a seat's level slot, set once the agent has listed its options (`apply_want`): at its handshake, or
    /// at once when the handshake already ended (a fast agent answers before the seat's start asks), so no prompt
    /// waits on a want nothing would apply.
    pub fn want(&mut self, model: Option<String>, effort: Option<String>) {
        self.want_inner(model, effort, false);
    }

    fn want_inner(&mut self, model: Option<String>, effort: Option<String>, owner: bool) {
        self.owner_switch = owner;
        self.want = (model.is_some() || effort.is_some()).then_some((model, effort));
        self.apply_want();
        if self.owner_switch && self.setting.is_none() && self.want.is_none() {
            self.owner_switch = false;
        }
    }

    /// Sends the next part of `want`, the model first (an agent's thinking levels may follow its model), each after the
    /// answer to the one before. A part the agent does not list, or cannot take now, is said in the chat and left as
    /// the agent has it.
    pub(super) fn apply_want(&mut self) {
        // The permission mode first; nothing is set on a seat whose mode is not in effect.
        if self.modes.in_flight() || self.mode_unmet() {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        while self.setting.is_none() {
            let Some((model, effort)) = self.want.as_mut() else {
                return;
            };
            let Some((effort, value)) = model
                .take()
                .map(|m| (false, m))
                .or_else(|| effort.take().map(|e| (true, e)))
            else {
                self.want = None;
                return;
            };
            if self.in_effect.is(effort, &value) {
                continue;
            }
            let sent = self
                .listed(effort, &value)
                .map(|o| o.id.clone())
                .and_then(|option| self.client.set_config_option(&session, &option, &value));
            match sent {
                Ok(()) => {
                    self.setting = Some(Setting {
                        effort,
                        value,
                        since: Instant::now(),
                        acked: false,
                    })
                }
                Err(error) => {
                    if !self.fail_picks(Some(effort), &error) {
                        let what = if effort { "thinking level" } else { "model" };
                        self.notice(format!("The {what} {value} was not set ({error}); this agent runs on its own choice."));
                    }
                    if self.owner_switch {
                        return self.end_owner_switch(error);
                    }
                }
            }
        }
    }
}
