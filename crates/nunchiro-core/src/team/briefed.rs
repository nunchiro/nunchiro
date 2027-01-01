//! The Home seat mode a seat was last briefed under, so a resumed conversation (which keeps the brief it read) hears
//! the current mode's send rule again when the mode changed.
use super::Team;
use crate::api::AgentKind;
use std::fs;

impl Team {
    /// The Home seat mode `id` was last briefed (or told the send rule) under, kept in the team folder.
    pub(crate) fn briefed(&self, id: &str, mode: crate::home_lock::Mode) {
        let file = self.dir.join("briefed-modes.json");
        let mut all: std::collections::BTreeMap<String, String> = fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        all.insert(id.to_string(), crate::home_lock::name(mode).to_string());
        if let Err(e) = serde_json::to_vec(&all)
            .map_err(|e| e.to_string())
            .and_then(|b| crate::store::atomic_write(&file, &b))
        {
            crate::digest::faults::record(
                self.dir.parent().unwrap_or(&self.dir),
                crate::digest::faults::Place::Team,
                format_args!("team: the briefed mode was not kept: {e}"),
            );
        }
    }
    /// Hands seat `session` its brief (`brief`), or on a resume (`None`) the changed mode's send rule
    /// (`resume_note`), and keeps `mode` once it was handed over.
    pub(crate) fn tell_mode(
        &self,
        sessions: &mut crate::sessions::Sessions,
        session: &str,
        id: &str,
        mode: crate::home_lock::Mode,
        brief: Option<String>,
    ) -> Result<Option<String>, String> {
        if let Some(text) = brief.or_else(|| self.resume_note(id, mode)) {
            let send = sessions.prompt_as_user(session, text)?;
            self.briefed(id, mode);
            return Ok(Some(send));
        }
        Ok(None)
    }
    /// On a resume: a resumed conversation keeps the brief it read, so when the Home seat mode changed since then, the
    /// current mode's send rule as one line; the caller keeps that mode (`briefed`) once the line was delivered. Only
    /// the Home lead's Claude brief has the rule.
    pub(crate) fn resume_note(&self, id: &str, mode: crate::home_lock::Mode) -> Option<String> {
        let mate = self.list().ok()?.into_iter().find(|t| t.id == id)?;
        if !(mate.lead && mate.project.is_none() && mate.kind == AgentKind::Claude) {
            return None;
        }
        let file = self.dir.join("briefed-modes.json");
        let last = fs::read(&file)
            .ok()
            .and_then(|b| {
                serde_json::from_slice::<std::collections::BTreeMap<String, String>>(&b).ok()
            })
            .and_then(|all| all.get(id).cloned());
        if last.as_deref() == Some(crate::home_lock::name(mode)) {
            return None;
        }
        Some(format!(
            "The Home seat mode is now {}. The send rule for it: {}",
            crate::home_lock::name(mode),
            send_rule(mode == crate::home_lock::Mode::FullShell)
        ))
    }
}

/// The Home lead's send rule for its mode: with a card for every send, the card is the user's yes; in Full access, shell
/// included no card can show, so the chat ask stays before a send command.
pub(super) fn send_rule(shell_unasked: bool) -> &'static str {
    if shell_unasked {
        "In your current mode shell commands run without a card, so before a send command ask the user with your question tool and wait for their yes before you run it."
    } else {
        "Never ask in chat before sending. The Outbox card is the user's approval step. When the user wants something sent, including 'only with my approval', call the send tool as soon as the draft is ready, and the card asks them. A send command the user names goes on a card the same way: stage its line with `--command` as soon as the draft is ready; never ask in chat first. Run without its card it is refused, and any other way of sending goes to Claude's own permission prompt."
    }
}
