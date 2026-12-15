//! ACP model and thinking-level config option switching.
use super::{Acp, ModelOption};
use crate::api::Session;
use serde_json::{Value, json};

impl Acp {
    pub(super) fn handle_config_set(
        &mut self,
        meta: &mut Session,
        answer: Result<Value, String>,
        ceiling: crate::api::PermissionChoice,
        allow_full: bool,
    ) {
        let set = self.setting.take();
        let effort = set.as_ref().is_some_and(|(effort, _, _)| *effort);
        match answer {
            Ok(config) if config.is_array() => self.config(meta, &config, ceiling, allow_full),
            Ok(_) => match set {
                Some((true, value, _)) => meta.effort = Some(value),
                Some((false, value, _)) => meta.model = Some(value),
                None => {}
            },
            Err(error) => {
                let what = if effort { "Thinking level" } else { "Model" };
                self.flush();
                self.push(json!({"kind":"message","role":"assistant","notice":true,
                    "text":format!("{what} change failed: {error}")}));
            }
        }
        self.apply_want(meta);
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
        self.want(meta, model, effort);
        Ok(())
    }

    /// Ticket 994: a seat's level slot, set once the agent has listed its options (`apply_want`): at its handshake, or
    /// at once when the handshake already ended (a fast agent answers before the seat's start asks), so no prompt
    /// waits on a want nothing would apply.
    pub fn want(&mut self, meta: &Session, model: Option<String>, effort: Option<String>) {
        self.want = (model.is_some() || effort.is_some()).then_some((model, effort));
        self.apply_want(meta);
    }

    /// Sends the next part of `want`, the model first (an agent's thinking levels may follow its model), each after the
    /// answer to the one before. A part the agent does not list, or cannot take now, is said in the chat and left as
    /// the agent has it.
    pub(super) fn apply_want(&mut self, meta: &Session) {
        if self.modes.in_flight() {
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
                Err(error) => {
                    let what = if effort { "thinking level" } else { "model" };
                    self.flush();
                    self.push(json!({"kind":"message","role":"assistant","notice":true,
                        "text":format!("The {what} {value} was not set ({error}); this agent runs on its own choice.")}));
                }
            }
        }
    }
}
