//! Hook waits: live hook requests held for a card's answer, and the answers sent through them.
use super::*;

/// Ticket 1030: the label of a hook item's session allow when the screen shows no option 2 to name it.
pub const SESSION_ALLOW: &str = "Yes, allow for this session";

/// Ticket 991 B3: see `Queue::hold_hook`.
/// Look 11-17 v4f Home S2-8: 30 minutes. A Write card answered after the 5 minutes this was before went through the
/// screen, whose proof fails for a long body, and was refused. The hook names its own request, so the card answers
/// it however long it waited; the screen never has to prove a file prompt (rather than widening what the screen may
/// answer). The hold still ends when the window goes (`hook_waits`) or the terminal answers (`peer_gone`).
pub const HOLD_MS: u64 = 1_800_000;
const HOLDS: usize = 8;

impl Queue {
    pub fn connect(&mut self, now: u64) {
        self.client_until = now + 3000;
    }
    pub fn begin_hook(&mut self, event_id: &str, now: u64) -> bool {
        if self.client_until <= now {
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
    pub fn hold_hook(&mut self, event_id: &str, now: u64) -> bool {
        let live = &self.hook_until;
        self.long
            .retain(|e| live.get(e).is_some_and(|until| *until > now));
        if self.long.len() >= HOLDS
            || self.long.contains(event_id)
            || !self.hook_until.contains_key(event_id)
        {
            return false;
        }
        self.long.insert(event_id.into());
        self.hook_until.insert(event_id.into(), now + HOLD_MS);
        true
    }
    /// Whether another caller is the event's long waiter (a short waiter then leaves the event as it is).
    pub fn long_held(&self, event_id: &str) -> bool {
        self.long.contains(event_id)
    }
    /// Whether the hook still waits: inside its time, and a window is still there to answer it.
    pub fn hook_waits(&self, event_id: &str, now: u64) -> bool {
        self.client_until > now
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
    /// with the Home seat lock (`SessionMeta::home_lock`).
    pub fn annotate(&self, item: &mut Decision, cwd: &Path, home_lock: bool) {
        if item.kind != Kind::Permission {
            return;
        }
        let acp = item.sources.contains("acp");
        let tool = self.tools.get(&item.id).filter(|t| !t.is_empty() && !acp);
        item.tool = tool.filter(|t| t.starts_with("mcp__")).cloned();
        // A Codex approval prompt is known from the screen only (no hook), so it stays risky: the agent writes the
        // command, and a command can draw rows that read as a harmless prompt (Codex look, wave 10).
        // Look v31 a S2-1: a locked seat's call of a tool on the lock's read list (the owner's mail and calendar; its
        // hook refuses every other MCP tool) only reads. The window says "read only" of a safe MCP tool, so nothing
        // else may make one safe. Without the lock the name proves nothing: a project's own server may carry it.
        let read = home_lock && tool.is_some_and(|t| crate::home_lock::reads(t));
        let input = serde_json::from_str::<Value>(&item.text).unwrap_or_default();
        // Ticket 1149: an ACP card's text is the command it asks to run (`terminal/create`) or the agent's own title.
        item.outward = match acp {
            true => crate::outward::kind("Bash", &json!({"command": item.text})),
            false => tool.and_then(|t| crate::outward::kind(t, &input)),
        }
        .map(|k| k.name().to_string());
        // Ticket 1130 S1: an outward call is never one "allow always" may cover.
        item.risky = item.outward.is_some()
            || (!read && risk::risky(tool.map(String::as_str), &item.text, cwd));
        item.deny_note = item.actionable;
        let (rules, scope) = self.session_scope(item, cwd);
        item.allow_scope = (!rules.is_empty()).then(|| scope.join(", "));
        item.allow_always = (!item.risky && !acp && item.actionable)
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
