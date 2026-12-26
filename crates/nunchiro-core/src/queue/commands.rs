//! A command state (`State::local_command`): a slash command Claude answers itself, with no model turn and no Stop.
//! Every such state ends: at its output or a boundary (`CommandDone`), at the next prompt or assistant reply, or at
//! the tick deadline.
//! Also the prompt that opens a turn, and what is older than it.
use super::{ASYNC_SCOPE, Queue, State, waits};
use serde_json::Value;
use std::collections::BTreeSet;

/// A local command answers in seconds and /compact (the slowest, under a minute) draws its progress while it runs, so
/// a command state with no record and no output this long has ended without a record the core reads.
pub(crate) const COMMAND_DEADLINE_MS: u64 = 120_000;

/// Whether an event is from before the newest prompt of the turn that works: a record read late, or a slow hook. It says
/// nothing about that turn. The clock can go back, and a command's answer can be older than its hook, so two things prove
/// more than a time: the event names the turn, or the transcript has shown the turn's own prompt or command before it.
pub(super) fn is_older(s: &State, event: &str, p: &Value, source: &str, now: u64) -> bool {
    let written = p["at"].as_u64().filter(|_| !s.asked_read);
    let at = match (source, event) {
        // A question goes with the tool result that answers it: alone it would ask in the newer turn.
        (
            "transcript",
            "UserPromptSubmit" | "CommandSubmit" | "CommandDone" | "Stop" | "Interrupted"
            | "Question" | "ToolResult" | "BackgroundStarted",
        ) => written,
        // A subagent's Stop is not the turn's: its task ended whatever the main agent does.
        ("hook", "UserPromptSubmit" | "Stop")
            if p["agent_id"].as_str().is_none_or(str::is_empty) =>
        {
            Some(now)
        }
        _ => None,
    };
    s.attention.working && !names_open(s, p) && at.is_some_and(|at| at < s.asked_at)
}

/// The turn that an event names: a Claude hook's `prompt_id`, which is its record's `promptId`, or Codex's `turn_id`.
fn turn_of(p: &Value) -> Option<&str> {
    p["prompt_id"].as_str().or_else(|| p["turn_id"].as_str())
}
/// A name that is used up already proves nothing: a hook opened the held turn's name again, whose old records have it too.
fn names_open(s: &State, p: &Value) -> bool {
    turn_of(p).is_some_and(|turn| s.turn.as_deref() == Some(turn) && !s.finished.contains(turn))
}
/// Whether an end names a turn that is not the open one. A name that is used up can still end a turn without a name
/// (Claude went on after an end), and bring the tasks that run after the end that the records told first.
pub(super) fn of_another(s: &State, p: &Value) -> bool {
    let tasks = || p["background_tasks"].as_array().into_iter().flatten();
    turn_of(p).is_some_and(|turn| match s.turn.as_deref() {
        Some(open) => open != turn,
        None => {
            s.finished.contains(turn)
                && !s.attention.working
                && !tasks().any(|t| t["status"] == "running")
        }
    })
}

/// The transcript showed a prompt or command record: is it the one of the turn that works?
pub(super) fn shown(s: &mut State, event: &str, p: &Value) {
    s.asked_read |= matches!(event, "UserPromptSubmit" | "CommandSubmit") && names_open(s, p);
}

/// An end that names the turn it ends: no later event opens or ends that turn again. An end of no open turn retires
/// nothing: the Stop hook of a prompt that waited behind a turn can come before the record that opens its turn.
pub(super) fn retire(s: &mut State, turn: Option<&str>) {
    if let Some(turn) = turn.filter(|turn| s.turn.as_deref() == Some(*turn)) {
        s.finished.insert(turn.into());
    }
}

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
fn prompted(s: &mut State, p: &Value, now: u64, asked: u64) {
    s.said.asked = s.said.asked.max(asked);
    let slash = p["prompt"].as_str().is_some_and(is_slash_command);
    if !s.attention.working {
        start(s, now);
        s.local_command = slash;
    } else if !slash && written_since(s, p) {
        s.local_command = false;
    }
}

/// Claude's transcript record of a slash command; starts a command state only when idle (a command typed while a
/// model turn works, such as `/fast`, leaves that turn as it is). Stamped with the record's own time (`at.min(now)`),
/// so its expanded prompt body or first assistant record written milliseconds later clears `local_command`.
/// It names its turn, so the record of /compact, which Claude writes after the boundary that ended it, opens nothing.
pub(super) fn submitted(s: &mut State, p: &Value, at: u64) {
    s.said.asked = s.said.asked.max(at);
    let turn = turn_of(p);
    if !s.attention.working && !turn.is_some_and(|t| s.finished.contains(t)) {
        s.turn = turn.map(Into::into);
        newest(s, p, "transcript", at);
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

/// The prompt that all later events are measured by. A record without a time gives none; `written` is the time of one
/// that `apply` reads behind a newer card.
fn newest(s: &mut State, p: &Value, source: &str, asked: u64) {
    s.asked_read = source == "transcript";
    let written = p["at"].as_u64().or(p["written"].as_u64());
    s.asked_at = if s.asked_read {
        written.map_or(0, |at| at.min(asked))
    } else {
        asked
    };
}

fn start(s: &mut State, at: u64) {
    s.attention.working = true;
    s.attention.working_since = at;
    s.attention.background = 0;
}

impl Queue {
    /// A main prompt. `now`: when the core read it; `asked`: its own time.
    pub(super) fn prompt(s: &mut State, p: &Value, source: &str, now: u64, asked: u64) {
        let turn = turn_of(p);
        // The record of a turn whose Stop is held already opens nothing either: the hold goes on.
        let held = s.stop_pending && source == "transcript" && names_open(s, p);
        // Only a hook goes on under a name that is used up: the held turn's.
        let goes_on = source == "hook" && s.turn.as_deref() == turn;
        if held || !goes_on && turn.is_some_and(|t| s.finished.contains(t)) {
            return;
        }
        // Ticket 1094: a Stop held for background work, then a new prompt: Claude took the prompt at its input
        // box, so the held turn ended. Kept working, the turn never ended for the queue: every later Stop was
        // held again behind a task whose end was never seen.
        if s.stop_pending {
            Self::finish(s, s.stop_at);
        }
        // Not newer: a prompt typed while the turn runs, whose hook names that turn, and a record that names none.
        if !s.attention.working || !(names_open(s, p) || source == "transcript" && turn.is_none()) {
            newest(s, p, source, asked);
        }
        if let Some(turn) = turn {
            s.turn = Some(turn.into());
        }
        prompted(s, p, now, asked);
        s.items
            .retain(|i| i.scope != "main" && !i.scope.starts_with(ASYNC_SCOPE));
    }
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
