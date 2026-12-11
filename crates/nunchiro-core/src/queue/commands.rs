//! A command state (`State::local_command`): a slash command Claude answers itself, with no model turn and no Stop.
//! Every such state ends: at its output or a boundary (`CommandDone`), at the next prompt, or at the tick deadline.
use super::{Queue, State, waits};
use serde_json::Value;
use std::collections::BTreeSet;

/// A local command answers in seconds and /compact (the slowest, under a minute) draws its progress while it runs, so
/// a command state with no record and no output this long has ended without a record the core reads.
pub(crate) const COMMAND_DEADLINE_MS: u64 = 120_000;

/// A prompt (`p["prompt"]` from a hook; a transcript prompt has none and is never a command). One that starts a turn
/// may be a slash command Claude answers locally; one that comes while a command runs ends that command state, and
/// the turn is the prompt's model turn from then on. A transcript record written before the turn began says nothing.
pub(super) fn prompted(s: &mut State, p: &Value, now: u64) {
    let slash = p["prompt"]
        .as_str()
        .is_some_and(|t| t.trim_start().starts_with('/'));
    if !s.attention.working {
        start(s, now);
        s.local_command = slash;
    } else if !slash
        && p["at"]
            .as_u64()
            .is_none_or(|at| at >= s.attention.working_since)
    {
        s.local_command = false;
    }
}

/// W35 look v23 S2-1: Claude's transcript record of a slash command; a turn only when none runs (a command typed while
/// a model turn works, `/fast`, leaves that turn as it is).
pub(super) fn submitted(s: &mut State, now: u64) {
    if !s.attention.working {
        start(s, now);
        s.local_command = true;
    }
}

fn start(s: &mut State, now: u64) {
    s.attention.working = true;
    s.attention.working_since = now;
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
                    Self::finish(s);
                    s.attention.waiting = waits(&s.items);
                }
            }
            Ok(())
        })
    }
}
