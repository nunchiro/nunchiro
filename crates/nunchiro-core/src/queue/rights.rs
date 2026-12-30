//! One change at a time of each file that holds rights (`crate::rights_files`): the file is kept for one edit, from the
//! hook's question until that edit is over. In memory only.
use super::{HOOK_PAYLOAD_MAX, Queue, Value};
use crate::rights_files::{CLAUDE_MATCHER, find, place};
use crate::store;
use std::path::{Path, PathBuf};

/// How long a file is kept while no card stands: from the question to the card, and from the yes to the written edit. An
/// end that never comes (a hook that was killed) gives the file back after it.
const KEPT_MS: u64 = 60_000;

#[cfg(test)]
mod tests;

/// One call of an edit tool: its session, the helper agent that made it, and its own id. A permission request of Claude
/// itself names no id.
#[derive(PartialEq)]
pub(crate) struct Edit {
    session: String,
    agent: String,
    call: String,
}
impl Edit {
    pub(crate) fn of(session: &str, payload: &Value) -> Self {
        let word = |key: &str| payload[key].as_str().unwrap_or_default().to_string();
        Self {
            session: session.into(),
            agent: word("agent_id"),
            call: word("tool_use_id"),
        }
    }
}
pub(super) struct Kept {
    file: PathBuf,
    edit: Edit,
    /// The hook event of its card. The card alone counts then: when it is gone, so is this, however it ended.
    card: Option<String>,
    until: u64,
    result: Option<String>,
    allowed: bool,
}

impl Queue {
    /// The file with rights that this call of an edit tool names. Only the core's own home counts.
    pub(crate) fn rights_file(&self, call: &Value) -> Option<PathBuf> {
        let tool = call["tool_name"].as_str()?;
        CLAUDE_MATCHER.split('|').find(|t| *t == tool)?;
        find(&self.home, &place(call)?.1)
    }
    /// Keeps `file` for this edit. False: another change of it waits.
    pub(crate) fn keep_rights(
        &mut self,
        file: PathBuf,
        edit: Edit,
        now: u64,
        result: Option<&str>,
    ) -> bool {
        let cards = || self.disk.sessions.values().flat_map(|s| &s.items);
        self.rights.retain(|kept| match &kept.card {
            Some(event) => cards().any(|card| card.hook_event_id.as_ref() == Some(event)),
            None => kept.until > now && !kept.written(),
        });
        let free = self.rights.iter().all(|kept| kept.file != file);
        if free {
            self.rights.push(Kept {
                file,
                edit,
                card: None,
                until: now + KEPT_MS,
                result: result.map(String::from),
                allowed: false,
            });
        }
        free
    }
    /// The card of `event` asks for this edit, so it takes the place of the hook's question for the same file.
    pub(super) fn rights_asked(&mut self, file: PathBuf, edit: Edit, event: &str) {
        if let Some(kept) = self
            .rights
            .iter_mut()
            .find(|kept| kept.card.is_none() && kept.file == file && kept.edit == edit)
        {
            kept.card = Some(event.into());
            kept.until = 0;
            return;
        }
        self.rights.push(Kept {
            file,
            edit,
            card: Some(event.into()),
            until: 0,
            result: None,
            allowed: false,
        });
    }
    /// The user said yes to the card of `event`: the file is kept until the edit is written.
    pub(super) fn rights_allowed(&mut self, event: &str, now: u64) {
        for kept in &mut self.rights {
            if kept.card.as_deref() == Some(event) {
                (kept.card, kept.until) = (None, now + KEPT_MS);
                kept.allowed = true;
            }
        }
    }
    /// `edit` is over and gives `file` back, never another one: its id can be missing or stand twice. No file: the turn of
    /// its agent is over, with each edit that has no card.
    pub(crate) fn rights_over(&mut self, edit: &Edit, file: Option<&Path>) {
        self.rights.retain(|kept| match file {
            Some(file) => kept.file != file || kept.edit != *edit,
            None => {
                let same = kept.edit.session == edit.session && kept.edit.agent == edit.agent;
                kept.card.is_some() || !same
            }
        });
    }
}

impl Kept {
    /// Only a yes makes the result relevant. A match releases a hold, never authorizes another edit.
    fn written(&self) -> bool {
        let Some(expected) = self.result.as_ref().filter(|_| self.allowed) else {
            return false;
        };
        let Ok(file) = store::open_regular(&self.file) else {
            return false;
        };
        // Skip large files under the registry lock. Bound the read too in case the file grows.
        file.metadata().is_ok_and(|m| m.len() <= HOOK_PAYLOAD_MAX)
            && store::read_capped(file, HOOK_PAYLOAD_MAX)
                .is_ok_and(|bytes| crate::library::scan::sha256_hex(&bytes) == *expected)
    }
}
