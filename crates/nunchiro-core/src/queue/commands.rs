//! A command state (`State::local_command`): a slash command Claude answers itself, with no model turn and no Stop.
//! Every such state ends: at its output or a boundary (`CommandDone`), at the next prompt or assistant reply, or at
//! the tick deadline.
use super::{Queue, State, waits};
use serde_json::Value;
use std::collections::BTreeSet;

/// A local command answers in seconds and /compact (the slowest, under a minute) draws its progress while it runs, so
/// a command state with no record and no output this long has ended without a record the core reads.
pub(crate) const COMMAND_DEADLINE_MS: u64 = 120_000;

/// Whether a hook prompt begins with a slash command (`/clear`, `/plugin:skill`) rather than a file path (`/tmp/a.txt`).
fn is_slash_command(prompt: &str) -> bool {
    let Some(word) = prompt.split_whitespace().next() else {
        return false;
    };
    let Some(name) = word.strip_prefix('/') else {
        return false;
    };
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'))
}

/// A prompt (`p["prompt"]` from a hook; a transcript prompt has none and is never a command). One that starts a turn
/// may be a slash command Claude answers locally; one that comes while a command runs ends that command state, and
/// the turn is the prompt's model turn from then on. A transcript record written before the turn began says nothing.
/// `asked`: the prompt's own time; a transcript prompt is read later, at `now`.
pub(super) fn prompted(s: &mut State, p: &Value, now: u64, asked: u64) {
    s.said.asked = s.said.asked.max(asked);
    let slash = p["prompt"].as_str().is_some_and(is_slash_command);
    if !s.attention.working {
        start(s, now);
        s.worked.begin(asked, s.said.stopped);
        s.local_command = slash;
    } else if !slash && written_since(s, p) {
        s.local_command = false;
    }
}

/// Claude's transcript record of a slash command; starts a command state only when idle (a command typed while a
/// model turn works, such as `/fast`, leaves that turn as it is). Stamped with the record's own time (`at.min(now)`),
/// so its expanded prompt body or first assistant record written milliseconds later clears `local_command`.
pub(super) fn submitted(s: &mut State, at: u64) {
    s.said.asked = s.said.asked.max(at);
    if !s.attention.working {
        start(s, at);
        s.local_command = true;
    }
}

/// An assistant record written after the turn began: a slash command that started it went on to a model turn (not a
/// local command), so neither a compaction nor the command deadline ends it.
pub(super) fn replied(s: &mut State, p: &Value) {
    if s.attention.working && written_since(s, p) {
        s.local_command = false;
    }
}

fn written_since(s: &State, p: &Value) -> bool {
    p["at"]
        .as_u64()
        .is_none_or(|at| at >= s.attention.working_since)
}

fn start(s: &mut State, at: u64) {
    s.attention.working = true;
    s.attention.working_since = at;
    s.attention.background = 0;
}

impl Queue {
    /// A command state that showed no record and no output for `COMMAND_DEADLINE_MS` ends as its answer would have
    /// ended it. A session that asks something waits for the answer.
    pub(super) fn end_commands(&mut self, now: u64, live: &BTreeSet<String>) -> Result<(), String> {
        let due: Vec<_> = self
            .disk
            .sessions
            .iter()
            .filter(|(id, s)| {
                live.contains(*id)
                    && s.attention.working
                    && s.local_command
                    && !waits(&s.items)
                    && now.saturating_sub(
                        self.activity
                            .get(*id)
                            .copied()
                            .unwrap_or(0)
                            .max(s.attention.last_activity),
                    ) >= COMMAND_DEADLINE_MS
            })
            .map(|(id, _)| id.clone())
            .collect();
        if due.is_empty() {
            return Ok(());
        }
        self.change(|q| {
            for id in &due {
                if let Some(s) = q.disk.sessions.get_mut(id) {
                    Self::finish(s, now);
                    super::worked::set_waiting(s, now);
                }
            }
            Ok(())
        })
    }
}
