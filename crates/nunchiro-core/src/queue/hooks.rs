//! Hook waits: live hook requests held for a card's answer, and the answers sent through them.
use super::*;

/// Ticket 1030: the label of a hook item's session allow when the screen shows no option 2 to name it.
pub const SESSION_ALLOW: &str = "Yes, allow for this session";

/// The stored `tool` mark of an ACP elicitation (a question or a sign-in the agent asks a person): never a tool
/// permission U3 may deny (K1). Not an MCP name, so the window shows no tool for it.
pub const ELICITATION: &str = "acp:elicitation";

/// Hold cap (30 minutes) used by cores built before `HOLD-CAP-01`. Reattached sessions that started under an older
/// core keep this cap so the core ends their hold before an older Codex process's 1,810 s hook timeout lets an
/// unanswered outward call run.
pub const LEGACY_HOLD_MS: u64 = 30 * 60 * 1_000;
/// Ticket 991 B3: see `Queue::hold_hook`.
/// 12 hours (`43_200_000` ms). A permission card answered after the previous 30-minute hold expired went through the
/// screen, whose proof fails for long or multi-line prompts (`v1b-30`), leaving an unanswerable card. The hook names
/// its own request, so the card answers it however long it waited; the screen never has to prove a prompt (rather than
/// widening what the screen may answer). The hold still ends when the window goes (`hook_waits`) or the terminal
/// answers (`peer_gone`).
pub const HOLD_MS: u64 = 12 * 60 * 60 * 1_000;
/// Agent-side hook command timeout in seconds for `--hold` / Codex outward hooks (`HOLD_MS` + 10 s margin).
/// Verified against Claude Code 2.1.346 (`PermissionRequest`) and Codex CLI 0.174.0 (`PreToolUse`): both accept 43210 s.
pub const HOLD_HOOK_TIMEOUT_SECS: u64 = HOLD_MS / 1_000 + 10;
/// How long `nunchiro hook` waits for the core without `--hold`. An agent's timeout on such a hook must leave room
/// above it for process start and the stdin read under load: an agent that kills the hook first refuses the tool call.
pub const HOOK_BOUND_MS: u64 = 1_800;
const HOLDS: usize = 8;
/// The most that wait without a window (`windowless`). They take none of the `HOLDS` places.
const WINDOWLESS: usize = 4;

/// Whether a screen frame still shows the same hooked MCP tool (`mcp__<server>__<op>`), both zero-arg
/// (`<server> - <op> (MCP)`) and argument-bearing (`<server> - <op>(<args...>) (MCP)`), even when a narrow
/// terminal wraps across lines or draws box gutters (`│`).
fn same_mcp_on_screen(tool: Option<&str>, text: &str) -> bool {
    let Some((server, op)) = tool
        .and_then(|t| t.strip_prefix("mcp__"))
        .and_then(|rest| rest.split_once("__"))
    else {
        return false;
    };
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{2502}')
        .collect();
    let prefix = format!("{server}-{op}(");
    compact.find(&prefix).is_some_and(|at| {
        let rest = &compact[at + prefix.len()..];
        rest.starts_with("MCP)") || rest.contains("(MCP)")
    })
}

/// R2-SF-1 / R3-MF-2: resets an in-place superseded `Decision` slot, retaining persisted `tool`/`outward` marks only
/// when re-proving the same hooked prompt on screen (including live windowless and post-restart wrapped MCP prompts).
pub(super) fn reset_replaced_item(
    item: &mut Decision,
    agent: crate::api::AgentKind,
    source: &str,
    kind: &Kind,
    text: &str,
    now: u64,
) -> Result<(), String> {
    let asked = (source == "screen" && super::asked_on_screen(kind, &item.text, text))
        .then(|| item.text.clone());
    let keep_marks = source == "screen"
        && *kind == Kind::Permission
        && ((item.sources.contains("hook") && super::own_request(agent, text, &item.text))
            || same_mcp_on_screen(item.tool.as_deref(), text));
    if !keep_marks {
        (item.tool, item.outward) = (None, None);
    }
    item.id = store::new_id()?;
    item.screen_text = None;
    item.hook_event_id = None;
    item.sources.clear();
    item.choices.clear();
    item.kind = kind.clone();
    item.text = asked.unwrap_or_else(|| text.to_string());
    item.observed_at = now;
    Ok(())
}

/// What the wake line may show of a session's last turn (`Queue::finish_said`). Its times are the events' own: a hook's
/// stamp or a record's `timestamp`, never when the core read them. Memory only.
#[derive(Clone, Default)]
pub(super) struct Said {
    /// The newest prompt or command.
    pub(super) asked: u64,
    /// The newest end of a turn, or this core's start: it did not see what came before.
    pub(super) stopped: u64,
    /// The last transcript message that ended a turn, and the only turn that it may give words to (0: none).
    by: (String, u64),
    /// The last words, and their turn.
    words: (u64, String),
}
/// Always equal: a change of these alone writes no file (`Queue::change`).
impl PartialEq for Said {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Queue {
    pub(super) fn from_disk(home: PathBuf, mut disk: Disk, foreign_owner: Vec<Value>) -> Self {
        for s in disk.sessions.values_mut() {
            // The clock can have moved back since the last event.
            s.said.stopped = now_ms().max(s.attention.last_activity);
        }
        let receipts = receipt::ReceiptRing::open(&home);
        Self {
            home,
            disk,
            activity: BTreeMap::new(),
            checkpointed: 0,
            client_until: 0,
            hook_until: BTreeMap::new(),
            long: BTreeSet::new(),
            windowless: BTreeSet::new(),
            responses: BTreeMap::new(),
            stacked: BTreeSet::new(),
            tools: BTreeMap::new(),
            hook_expected: BTreeMap::new(),
            hook_hidden: BTreeMap::new(),
            session_rules: BTreeMap::new(),
            resized: BTreeMap::new(),
            graced: BTreeSet::new(),
            outbox_yes: BTreeMap::new(),
            effects_seen: None,
            outbox_approved: vec![],
            foreign_owner,
            looked: None,
            revision: Default::default(),
            compacting: BTreeMap::new(),
            live_activity: BTreeMap::new(),
            subagents: BTreeMap::new(),
            hook_subagents: BTreeMap::new(),
            hold_caps: BTreeMap::new(),
            rights: vec![],
            receipts,
        }
    }
    /// Tracks shown-only compaction state from main-session hooks and clearing signals without touching turn state or disk.
    pub(super) fn note_compacting(
        &mut self,
        id: &str,
        event: &str,
        p: &Value,
        source: &str,
        now: u64,
    ) {
        if !p.get("agent_id").is_none_or(|v| v.is_null() || v == "") {
            return;
        }
        let next = match event {
            "PreCompact" if source == "hook" => Some(true),
            "PostCompact" if source == "hook" => Some(false),
            "SessionEnd" | "Stop" | "UserPromptSubmit" | "Interrupted" | "CommandDone" => {
                Some(false)
            }
            "SessionStart"
                if source == "hook"
                    && matches!(
                        p["source"].as_str(),
                        Some("compact" | "clear" | "startup" | "resume")
                    ) =>
            {
                Some(false)
            }
            _ => None,
        };
        let Some(on) = next else {
            return;
        };
        let at = if source == "transcript" {
            p["at"].as_u64().unwrap_or(now)
        } else {
            now
        }
        .min(now_ms());
        let prev = self.compacting.get(id).copied();
        if prev.is_some_and(|(_, prev_at)| at < prev_at) {
            return;
        }
        let was = prev.is_some_and(|(w, _)| w);
        self.compacting.insert(id.into(), (on, at));
        if was != on {
            self.revision
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    /// Applies a transcript batch, updating the cursor and clearing `compacting` for applied transcript events.
    pub(super) fn apply_transcript_batch(
        &mut self,
        id: &str,
        batch: crate::waiting::transcript::Batch,
        now: u64,
    ) -> Result<(), String> {
        let crate::waiting::transcript::Batch {
            key,
            end,
            records,
            skipped,
            discarding,
        } = batch;
        let mut applied = Vec::new();
        let mut kind_seen = None;
        self.change(|q| {
            let kind = q.disk.sessions.get(id).ok_or("queue session missing")?.kind;
            kind_seen = Some(kind);
            let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            // Read from its start (another file, or a shorter one): it has not shown the turn's prompt yet.
            s.asked_read &= s.transcript_key == key && s.transcript_offset <= end;
            for record in &records {
                let events = crate::waiting::transcript::events(kind, record);
                if events.is_empty() {
                    continue;
                }
                // Q9 pin-J7-1: a record the queue refuses (an over-limit question) is skipped whole, not retried
                // every tick: failing the batch would hold the cursor before it and no later Stop would arrive.
                let before = q.disk.sessions.get(id).cloned();
                let mut ok = true;
                for (event, payload) in &events {
                    if let Some(s) = q.disk.sessions.get_mut(id) {
                        commands::shown(s, event, payload);
                    }
                    if let Err(error) = q.apply(id, event, payload, "transcript", now) {
                        eprintln!("transcript record skipped for {id}: {error}");
                        if let Some(before) = before {
                            q.disk.sessions.insert(id.into(), before);
                        }
                        ok = false;
                        break;
                    }
                }
                if ok {
                    applied.extend(events);
                }
            }
            let state = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            state.transcript_key = key;
            state.transcript_offset = end;
            state.transcript_discarding = discarding;
            state.attention.skipped_transcript_lines = state
                .attention
                .skipped_transcript_lines
                .saturating_add(skipped);
            Ok(())
        })?;
        for (event, payload) in &applied {
            self.note_compacting(id, event, payload, "transcript", now);
            self.note_live_activity(id, event, payload, now);
        }
        if let Some(kind) = kind_seen {
            self.note_transcript_subagents(id, kind, &records);
        }
        Ok(())
    }
    /// Ends the turn at the main agent's Stop, at `at`. It has words only when the times say that it ended this turn: the
    /// newest prompt came after every end so far, and this end after that prompt. A record without the hook's id, or one read
    /// before its slow hook, can open a turn that never was, which ends with the words of the turn before. Claude writes a
    /// message as several records, and its thinking, which comes first, already ends the turn: a later record with the
    /// same message id fills in that turn's missing words, and gives none to another turn. A text that `first_words`
    /// refuses, from a hook too, ends that: the next record can be the bare secret. Last, the same words never come twice
    /// in a row, for an order of events that these rules do not know.
    pub(super) fn finish_hook(s: &mut State, stop: &Value, source: &str, at: u64) {
        let timed = source != "transcript" || stop["at"].is_u64();
        let own = timed && s.said.stopped < s.said.asked && s.said.asked <= at;
        let id = stop["message_id"].as_str().unwrap_or("");
        Self::finish_said(s, at, own, id, stop["last_assistant_message"].as_str());
    }
    /// ACP establishes turn ownership by prompt id. Hooks and transcripts use their event times.
    pub(super) fn finish_said(s: &mut State, at: u64, own: bool, id: &str, text: Option<&str>) {
        let before = s.attention.completion_seq;
        Self::finish(s, at);
        let turn = s.attention.completion_seq;
        let said = &mut s.said;
        let mut of = if own && turn > before { turn } else { 0 };
        if !id.is_empty() && said.by.0 == id {
            of = said.by.1;
        } else if !id.is_empty() && turn > before {
            said.by = (id.into(), of);
        }
        // An empty text is a thinking record's: it refuses nothing.
        if (of == turn || said.by.1 == turn)
            && said.words.0 != turn
            && let Some(text) = text
            && !text.is_empty()
        {
            match crate::ledger::redact::first_words(text) {
                None => said.by.1 = 0,
                Some(words) if of == turn && words != said.words.1 => said.words = (turn, words),
                _ => {}
            }
        }
    }
    /// The words that ended turn `turn`, while no other turn's took their place.
    pub(crate) fn said(&self, id: &str, turn: u64) -> Option<&str> {
        let (of, words) = &self.disk.sessions.get(id)?.said.words;
        (*of == turn && turn > 0).then_some(words)
    }
    /// Expires stale `compacting` flags after `REPLAY_PROMPT_STALE_MS` so a dropped `PostCompact` never pins it.
    pub(super) fn expire_compacting(&mut self, now: u64) {
        let stamp = now.min(now_ms());
        let mut changed = false;
        for (on, at) in self.compacting.values_mut() {
            if *on && now.saturating_sub(*at) >= REPLAY_PROMPT_STALE_MS {
                *on = false;
                *at = (*at).max(stamp);
                changed = true;
            }
        }
        if changed {
            self.revision
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    /// `acp_ask_with` with no marks.
    pub fn acp_ask(&mut self, id: &str, kind: Kind, text: String) -> Result<String, String> {
        self.acp_ask_with(id, kind, text, (None, None))
    }
    /// V2-4a: a request an ACP agent made of a person (`session/request_permission`, an elicitation), one item each,
    /// whether or not a prompt is in flight; its id is the answer's key. Scope `acp`, so a turn's end never drops it.
    /// The request's own marks (`tool`, `outward`) stay on the stored item, so a restart keeps them (U3, K1).
    pub fn acp_ask_with(
        &mut self,
        id: &str,
        kind: Kind,
        text: String,
        (tool, outward): (Option<String>, Option<String>),
    ) -> Result<String, String> {
        let item = store::new_id()?;
        let now = now_ms();
        let key = item.clone();
        self.change(|q| {
            let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            if s.items.len() >= 64 {
                return Err("too many waiting items".into());
            }
            s.attention.last_activity = s.attention.last_activity.max(now);
            s.attention.stale = false;
            s.items.retain(|i| i.kind != Kind::Stale);
            s.items.push(Decision {
                id: key,
                session_id: id.into(),
                scope: "acp".into(),
                kind,
                text,
                choices: vec![],
                sources: BTreeSet::from(["acp".into()]),
                observed_at: now,
                actionable: true,
                reconciled: false,
                hook_event_id: None,
                screen_text: None,
                owner: None,
                risky: true,
                deny_note: false,
                allow_always: None,
                allow_scope: None,
                tool,
                outward,
                after_reading: None,
                terminal_only: false,
            });
            worked::set_waiting(s, now);
            Ok(())
        })?;
        Ok(item)
    }
    /// V2-4a: an ACP turn started (`working`) or is done (the prompt answered and none of its requests open).
    pub fn acp_turn(&mut self, id: &str, working: bool) -> Result<(), String> {
        self.acp_turn_with_words(id, working, None)
    }
    pub(crate) fn acp_turn_with_words(
        &mut self,
        id: &str,
        working: bool,
        words: Option<String>,
    ) -> Result<(), String> {
        let now = now_ms();
        self.change(|q| {
            let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            s.attention.last_activity = s.attention.last_activity.max(now);
            s.attention.stale = false;
            s.items.retain(|i| i.kind != Kind::Stale);
            if working {
                if !s.attention.working {
                    s.attention.working_since = now;
                }
                s.attention.working = true;
            } else {
                Self::finish_said(s, now, true, "", words.as_deref());
            }
            worked::set_waiting(s, now);
            Ok(())
        })
    }
    /// The hook's tool for the item its `PermissionRequest` made: in memory (`tools`, v1b-32 r2), and on the stored
    /// item as an MCP name only (as the card shows it) with its outward kind, since `tools` is memory only and a
    /// restart must not make an outward call read as an ordinary prompt (U3, K1).
    pub(super) fn stamp_tool(&mut self, id: &str, p: &Value) {
        let Some(event) = p["nunchiro_event_id"].as_str() else {
            return;
        };
        let tool = p["tool_name"].as_str().unwrap_or("");
        let input = p.get("tool_input").unwrap_or(&Value::Null);
        let outward = crate::outward::kind(tool, input).map(|k| k.name().to_string());
        // By the core's own look at the path; a mark in the hook's words is not read.
        let rights = self.rights_file(p);
        let mark = rights
            .as_ref()
            .map(|_| crate::rights_files::MARK.to_string());
        let outward = outward.or(mark);
        let Some(s) = self.disk.sessions.get_mut(id) else {
            return;
        };
        if let Some(item) = s
            .items
            .iter_mut()
            .find(|i| i.hook_event_id.as_deref() == Some(event))
        {
            self.tools.insert(item.id.clone(), tool.into());
            item.tool = tool.starts_with("mcp__").then(|| tool.to_string());
            item.outward = outward;
            if let Some(file) = rights {
                self.rights_asked(file, super::rights::Edit::of(id, p), event);
            }
        }
    }
    pub fn connect(&mut self, now: u64) {
        self.client_until = now + 3000;
    }
    /// Lets the hook of `event` wait without a window, while there is a place for it (`WINDOWLESS`).
    pub(crate) fn wait_windowless(&mut self, event: Option<String>) {
        if self.windowless.len() < WINDOWLESS {
            self.windowless.extend(event);
        }
    }
    pub fn begin_hook(&mut self, event_id: &str, now: u64) -> bool {
        if self.client_until <= now && !self.windowless.contains(event_id) {
            return false;
        }
        // A second request for an event that has a long waiter (a replay) does not cut that waiter's time.
        if !self.long.contains(event_id) {
            self.hook_until.insert(event_id.into(), now + 1400);
        }
        true
    }
    /// Ticket 991 B3: a hook that can wait (`nunchiro hook --hold`, Claude's permission hook) is held for a present
    /// window up to `HOLD_MS`, not 1.4 s. The card's answer then goes through the hook, which names its own request,
    /// so nothing depends on the screen proof (a narrow terminal wraps Claude's prompt and the proof fails). Claude
    /// 2.1.325 draws its own dialog while the hook runs, so the terminal can answer too: Claude then ends the hook's
    /// client and the server's wait ends with it (`peer_gone`). One long
    /// waiter per event and at most `HOLDS` at once: each takes one of the server's connections. False: this caller
    /// waits its 1.4 s only.
    pub fn set_hold_cap(&mut self, id: &str, cap_ms: u64) {
        self.hold_caps.insert(id.into(), cap_ms.min(HOLD_MS));
    }
    pub fn hold_cap(&self, id: &str) -> u64 {
        self.hold_caps
            .get(id)
            .copied()
            .unwrap_or(LEGACY_HOLD_MS)
            .min(HOLD_MS)
    }
    pub fn hold_hook_for(&mut self, session_id: Option<&str>, event_id: &str, now: u64) -> bool {
        let cap = session_id.map_or(LEGACY_HOLD_MS, |id| self.hold_cap(id));
        self.hold_hook_capped(event_id, now, cap)
    }
    pub fn hold_hook(&mut self, event_id: &str, now: u64) -> bool {
        self.hold_hook_capped(event_id, now, HOLD_MS)
    }
    /// Like `hold_hook`, clamped to `cap_ms.min(HOLD_MS)` so a session started by an older core keeps its launch-time
    /// hold budget across a hot-swap.
    pub fn hold_hook_capped(&mut self, event_id: &str, now: u64, cap_ms: u64) -> bool {
        let live = &self.hook_until;
        self.long
            .retain(|e| live.get(e).is_some_and(|until| *until > now));
        let others = self.long.difference(&self.windowless).count();
        if others >= HOLDS && !self.windowless.contains(event_id)
            || self.long.len() >= HOLDS + WINDOWLESS
            || self.long.contains(event_id)
            || !self.hook_until.contains_key(event_id)
        {
            return false;
        }
        self.long.insert(event_id.into());
        self.hook_until
            .insert(event_id.into(), now.saturating_add(cap_ms.min(HOLD_MS)));
        true
    }
    /// Whether another caller is the event's long waiter (a short waiter then leaves the event as it is).
    pub fn long_held(&self, event_id: &str) -> bool {
        self.long.contains(event_id)
    }
    /// Whether the hook still waits: inside its time, and a window is still there to answer it (or `windowless`).
    pub fn hook_waits(&self, event_id: &str, now: u64) -> bool {
        (self.client_until > now || self.windowless.contains(event_id))
            && self
                .hook_until
                .get(event_id)
                .is_some_and(|until| *until > now)
    }
    pub fn hook_response(&mut self, event_id: &str) -> Option<Value> {
        self.responses.remove(event_id)
    }
    pub fn end_hook(&mut self, event_id: &str) {
        self.hook_until.remove(event_id);
        self.long.remove(event_id);
        self.windowless.remove(event_id);
        self.responses.remove(event_id);
    }
    /// Release any held hook whose card was replaced, cleared, or removed so parallel permission hooks neither block
    /// the agent for HOLD_MS without a card nor exhaust the global HOLDS cap.
    pub(super) fn end_orphaned_hooks(&mut self, old: &Disk) {
        let displaced: Vec<String> = old
            .sessions
            .values()
            .flat_map(|s| s.items.iter())
            .filter_map(|i| i.hook_event_id.as_ref())
            .filter(|ev| {
                !self.responses.contains_key(ev.as_str())
                    && !self.disk.sessions.values().any(|s| {
                        s.items
                            .iter()
                            .any(|i| i.hook_event_id.as_deref() == Some(ev.as_str()))
                    })
            })
            .cloned()
            .collect();
        for ev in displaced {
            self.end_hook(&ev);
        }
    }
    pub fn answer_hook(&mut self, item: &Decision, allow: bool, now: u64) -> Result<bool, String> {
        self.answer_hook_with(item, allow, None, false, now)
    }
    /// `note`: V2-8e, a deny's instruction, sent as the hook's own `message` (what Claude reads as why it was denied).
    /// `interrupt`: a deny also stops the agent's turn (look 11-17 B13).
    pub fn answer_hook_with(
        &mut self,
        item: &Decision,
        allow: bool,
        note: Option<&str>,
        interrupt: bool,
        now: u64,
    ) -> Result<bool, String> {
        if !self.hook_live(item, now) {
            return Ok(false);
        }
        let event = item.hook_event_id.as_ref().expect("live hook");
        self.remove(&item.id)?;
        if allow {
            self.rights_allowed(event, now);
        }
        let mut decision = json!({"behavior":if allow {"allow"} else {"deny"}});
        // Look 11-17 N18: a plain deny names the user too. With no message Claude read it as "a permission hook denied
        // it", and the chat's turn summary could not tell the refused command from one that ran.
        if !allow {
            decision["message"] = json!(note.unwrap_or(DENY_PLAIN));
        }
        if !allow && interrupt {
            decision["interrupt"] = json!(true);
        }
        self.responses.insert(
            event.clone(),
            json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":decision}}),
        );
        Ok(true)
    }
    /// Whether the item's hook is still waiting for an answer.
    pub fn hook_live(&self, item: &Decision, now: u64) -> bool {
        item.hook_event_id
            .as_ref()
            .is_some_and(|e| self.hook_until.get(e).is_some_and(|until| *until > now))
    }
    /// V2-8e: the window's copy of an item: whether it is risky (`risk::risky`, from the hook's tool and input; an item
    /// with no hook tool, or from an ACP agent, stays risky), whether its deny may carry an instruction, and the
    /// session-only "don't ask again" option it offers, if any (never on a risky item). `home_lock`: the session runs
    /// with the Home seat lock (`SessionMeta::home_lock`), so its desktop words are outward too (`outward::kind_in_home`).
    /// `after_reading`: what the session read from outside (`Sessions::read_outside`), given by every caller.
    pub fn annotate(
        &self,
        item: &mut Decision,
        cwd: &Path,
        home_lock: bool,
        after_reading: Option<crate::team::Source>,
    ) {
        item.after_reading = after_reading;
        if item.kind != Kind::Permission {
            return;
        }
        let acp = item.sources.contains("acp");
        // v1b-30: the answer path refuses an item with no live hook and no screen proof ("answer in the terminal"), so
        // the card must not offer a button that can only fail. An ACP request is answered over ACP. An item that is not
        // actionable, or still waits on reconciliation, is refused for that reason (`sessions/answer.rs`), not this one.
        item.terminal_only = item.actionable
            && !item.reconciled
            && !acp
            && item.screen_text.is_none()
            && !self.hook_live(item, now_ms());
        let tool = self.tools.get(&item.id).filter(|t| !t.is_empty() && !acp);
        // The stored marks (`stamp_tool`, `acp_ask_with`) outlive the memory-only `tools`: an outward mark is never lost.
        let (kept_tool, kept_outward) = (item.tool.take(), item.outward.take());
        item.tool = tool
            .filter(|t| t.starts_with("mcp__"))
            .cloned()
            .or(kept_tool);
        // A Codex approval prompt is known from the screen only (no hook), so it stays risky: the agent writes the
        // command, and a command can draw rows that read as a harmless prompt (Codex look, wave 10).
        // Look v31 a S2-1: a locked seat's call of a tool on the lock's read list (the owner's mail and calendar; its
        // hook refuses every other MCP tool) only reads. The window says "read only" of a safe MCP tool, so nothing
        // else may make one safe. Without the lock the name proves nothing: a project's own server may carry it.
        let read = home_lock && tool.is_some_and(|t| crate::home_lock::reads(t));
        let input = serde_json::from_str::<Value>(&item.text).unwrap_or_default();
        // Ticket 1149: an ACP card's text is the command it asks to run (`terminal/create`) or the agent's own title.
        let outward = match home_lock {
            true => crate::outward::kind_in_home,
            false => crate::outward::kind,
        };
        item.outward = match acp {
            true => outward("Bash", &json!({"command": item.text})),
            false => tool.and_then(|t| outward(t, &input)),
        }
        .map(|k| k.name().to_string())
        .or(kept_outward);
        // Ticket 1130 S1: an outward call is never one "allow always" may cover.
        item.risky = item.outward.is_some()
            || (!read && risk::risky(tool.map(String::as_str), &item.text, cwd));
        item.deny_note = item.actionable;
        let (rules, scope) = self.session_scope(item, cwd);
        item.allow_scope = (!rules.is_empty()).then(|| scope.join(", "));
        // A session that read outside content adds no rule: each later request asks again.
        item.allow_always =
            (!item.risky && !acp && item.actionable && item.after_reading.is_none())
                .then(|| {
                    item.choices
                        .iter()
                        .find(|c| c.session_only())
                        .map(|c| c.label.clone())
                        // Ticket 1030: Claude's option 2 ("Yes, and always allow access to …", "… don't ask again …")
                        // writes to its settings, so it is never typed; its hook takes the same rules for this session.
                        .or_else(|| {
                            item.allow_scope.is_some().then(|| {
                                item.choices
                                    .iter()
                                    .find(|c| c.option_two())
                                    .map_or_else(|| SESSION_ALLOW.into(), |c| c.label.clone())
                            })
                        })
                })
                .flatten();
        if item.allow_always.is_none() {
            item.allow_scope = None; // the scope names only what the button adds
        }
    }
    /// Ticket 1030: the suggested rules "Allow for this session" may forward for this item and the words for them;
    /// empty when none is no broader than the request (`session_scope::scoped`).
    fn session_scope(&self, item: &Decision, cwd: &Path) -> (Vec<Value>, Vec<String>) {
        self.session_rules
            .get(&item.id)
            .map(|(tool, input, all)| session_scope::scoped(all, tool, input, cwd))
            .unwrap_or_default()
    }
    /// Ticket 1030: "Allow for this session" through the item's live hook: allow, with only the suggested rules no
    /// broader than the request, each kept to this session. False when the hook is gone or no rule is valid (nothing
    /// is sent).
    pub fn answer_hook_session(
        &mut self,
        item: &Decision,
        cwd: &Path,
        now: u64,
    ) -> Result<bool, String> {
        let (rules, _) = self.session_scope(item, cwd);
        if rules.is_empty() || !self.hook_live(item, now) {
            return Ok(false);
        }
        let event = item.hook_event_id.clone().expect("live hook");
        self.remove(&item.id)?;
        self.responses.insert(
            event,
            json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow","updatedPermissions":rules}}}),
        );
        Ok(true)
    }
}
