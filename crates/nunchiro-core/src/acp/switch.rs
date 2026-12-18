//! ACP model and thinking-level config option switching (UX-MID-01 §5.3).
use super::{Acp, ModelOption};
use crate::api::Session;
use serde_json::{Value, json};

impl Acp {
    pub fn validate_switch(&self, model: Option<&str>, effort: Option<&str>) -> Result<(), String> {
        self.session.as_ref().ok_or("agent is starting")?;
        if let Some(m) = model {
            self.listed(false, m)?;
        }
        if let Some(e) = effort {
            self.listed(true, e)?;
        }
        Ok(())
    }

    pub fn switch_in_flight(&self) -> bool {
        self.setting.is_some() || self.want.is_some()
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

    /// OD28-01i: true once when the start pick or the startup mode did not apply; the registry then stops the rows
    /// queued for this start (`Sessions::refresh`).
    pub fn take_start_failed(&mut self) -> bool {
        std::mem::take(&mut self.start_failed)
    }

    /// OD28-01i: the model and level the start is still setting: what this target runs on for a hand-off that meets
    /// it meanwhile (the agent reports its own default until the pick is set).
    pub fn pick_in_flight(&self) -> Option<(Option<&str>, Option<&str>)> {
        self.start_pick
            .as_ref()
            .map(|(m, e)| (m.as_deref(), e.as_deref()))
    }

    /// OD28-01i: the model and level this start still has to set are a hand-off's pick: unlike a plain start's or a
    /// seat's level slot, they must apply exactly, or the rows queued for the start never go in.
    pub fn strict_start_pick(&mut self) {
        self.start_pick = self.want.clone();
    }

    /// OD28-01i: a part of the start pick that did not apply stops the rest (no level onto the wrong model) and the
    /// rows queued for the start (`take_start_failed`); the chat names the pick.
    pub(super) fn fail_start_pick(&mut self, effort: bool, value: &str, why: &str) {
        let what = if effort { "thinking level" } else { "model" };
        self.want = None;
        self.start_pick = None;
        self.start_failed = true;
        self.flush();
        self.push(json!({"kind":"message","role":"assistant","notice":true,
            "text":format!("The {what} {value} picked for this chat could not be set ({why}). Your message was not sent; Cancel send puts it back in the box.")}));
    }

    pub(super) fn handle_config_set(
        &mut self,
        meta: &mut Session,
        answer: Result<Value, String>,
        ceiling: crate::api::PermissionChoice,
        allow_full: bool,
    ) {
        let set = self.setting.take();
        let effort = set.as_ref().is_some_and(|(effort, _, _)| *effort);
        if let (Err(error), Some((effort, value, _))) = (&answer, &set)
            && self.start_pick.is_some()
        {
            self.fail_start_pick(*effort, value, error);
            return;
        }
        match answer {
            Ok(config) if config.is_array() => self.config(meta, &config, ceiling, allow_full),
            Ok(_) => match &set {
                Some((true, value, _)) => meta.effort = Some(value.clone()),
                Some((false, value, _)) => meta.model = Some(value.clone()),
                None => {}
            },
            Err(error) => {
                let what = if effort { "Thinking level" } else { "Model" };
                self.flush();
                self.push(json!({"kind":"message","role":"assistant","notice":true,
                    "text":format!("{what} change failed: {error}")}));
                if self.owner_switch {
                    // §5.3: for an owner pick, a failed model step must not continue to the effort step.
                    self.want = None;
                    self.owner_switch = false;
                    self.switch_error = Some(error);
                    self.switch_dirty = true;
                    self.apply_startup_mode_if_idle(meta, ceiling);
                    return;
                }
            }
        }
        // OD28-01i: an Ok answer that left the agent on another value did not apply the pick.
        if let Some((effort, value, _)) = &set
            && self.start_pick.is_some()
            && (if *effort { &meta.effort } else { &meta.model }).as_deref() != Some(value.as_str())
        {
            self.fail_start_pick(*effort, value, "the agent kept another one");
            return;
        }
        self.apply_want(meta);
        if self.owner_switch && self.setting.is_none() && self.want.is_none() {
            self.owner_switch = false;
            self.switch_dirty = true;
        }
        self.apply_startup_mode_if_idle(meta, ceiling);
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
    pub fn switch(
        &mut self,
        meta: &Session,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<(), String> {
        self.expire_startup_mode_timeout();
        self.expire_mode_timeout(Some(meta));
        self.session.as_ref().ok_or("agent is starting")?;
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
        self.want_inner(meta, model, effort, true);
        Ok(())
    }

    /// Ticket 994: a seat's level slot, set once the agent has listed its options (`apply_want`): at its handshake, or
    /// at once when the handshake already ended (a fast agent answers before the seat's start asks), so no prompt
    /// waits on a want nothing would apply.
    pub fn want(&mut self, meta: &Session, model: Option<String>, effort: Option<String>) {
        self.want_inner(meta, model, effort, false);
    }

    fn want_inner(
        &mut self,
        meta: &Session,
        model: Option<String>,
        effort: Option<String>,
        owner: bool,
    ) {
        self.owner_switch = owner;
        self.want = (model.is_some() || effort.is_some()).then_some((model, effort));
        self.apply_want(meta);
        if self.owner_switch && self.setting.is_none() && self.want.is_none() {
            self.owner_switch = false;
        }
    }

    /// Sends the next part of `want`, the model first (an agent's thinking levels may follow its model), each after the
    /// answer to the one before. A part the agent does not list, or cannot take now, is said in the chat and left as
    /// the agent has it.
    pub(super) fn apply_want(&mut self, meta: &Session) {
        // OD28-01i: the startup mode first; nothing is set on a seat whose mode could not be.
        if self.modes.in_flight()
            || self.pending_startup_mode.is_some()
            || self.mode_blocked.is_some()
        {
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
                self.start_pick = None;
                return;
            };
            let now = if effort { &meta.effort } else { &meta.model };
            if now.as_deref() == Some(value.as_str()) {
                continue;
            }
            let sent = self
                .listed(effort, &value)
                .map(|o| o.id.clone())
                .and_then(|option| self.client.set_config_option(&session, &option, &value));
            match sent {
                Ok(()) => self.setting = Some((effort, value, std::time::Instant::now())),
                Err(error) if self.start_pick.is_some() => {
                    self.fail_start_pick(effort, &value, &error);
                    return;
                }
                Err(error) => {
                    let what = if effort { "thinking level" } else { "model" };
                    self.flush();
                    self.push(json!({"kind":"message","role":"assistant","notice":true,
                        "text":format!("The {what} {value} was not set ({error}); this agent runs on its own choice.")}));
                    if self.owner_switch {
                        self.want = None;
                        self.owner_switch = false;
                        self.switch_error = Some(error);
                        self.switch_dirty = true;
                        return;
                    }
                }
            }
        }
    }
}
