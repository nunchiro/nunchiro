//! The Mac's line for heavy work (`crate::governor`) as the registry sees it: a seat's `nunchiro hook mac` asks here
//! before a `Bash` call and waits while it is told to, its PostToolUse hook frees the slot, and the user's Run now lets
//! a waiting call go at once. Also the status line's usage record, kept out of `Sessions::handle`.
use super::*;

impl Sessions {
    /// Ticket 1036: the status line's `rate_limits` (hook.rs `statusline`), kept for the session's account only; not an
    /// event of the session's state, so the queue never sees it.
    pub(super) fn status_line(&mut self, id: &str, payload: &serde_json::Value) -> Response {
        let entry = self.entry(id)?;
        if entry.meta.kind == AgentKind::Claude {
            let now = queue::now_ms() as i64 / 1000;
            let dir = entry.meta.config_dir.clone();
            // Ticket 1126: the moment a weekly share changes, so the card shows without waiting for a start.
            if crate::usage::observe_status(
                &self.home,
                dir.as_deref(),
                &payload["rate_limits"],
                now,
            ) {
                let (home, weekly) = (
                    self.home.clone(),
                    crate::account_near::claude_weekly(&self.home),
                );
                crate::account_near::check(
                    self,
                    &home,
                    crate::accounts::Agent::Claude,
                    &weekly,
                    now,
                );
            }
            crate::session_context::observe(id, &payload["context_window"]); // ticket 1048
        }
        Ok(Reply::Ack)
    }

    /// `MacWait` (a `Bash` call asks to run; `{"mac": "go"}` or `{"mac": "wait", "place": n}`) and `MacDone` (it
    /// ended), from the session's own `nunchiro hook mac`. The user's Run now is `Request::MacRunNow`, which
    /// `check_agent` refuses a session.
    pub(super) fn mac_hook(
        &mut self,
        id: &str,
        event: &str,
        payload: &serde_json::Value,
    ) -> Response {
        let now = queue::now_ms();
        match event {
            "MacWait" => {
                let entry = self.entry(id)?;
                let place = fs::canonicalize(&entry.meta.project)
                    .unwrap_or_else(|_| entry.meta.project.clone());
                let ledger = crate::ledger::Ledger::open(&self.home);
                let ask = crate::governor::Ask {
                    home: &self.home,
                    session: id,
                    agent: payload["agent_id"].as_str().unwrap_or_default(),
                    call: payload["tool_use_id"].as_str().unwrap_or_default(),
                    command: payload["tool_input"]["command"]
                        .as_str()
                        .unwrap_or_default(),
                    place: &place,
                    slots: &|| crate::machines::heavy::slots(&self.home),
                    now,
                };
                // A turn that ended holds no slot: a call refused after its wait never sends its release.
                let live = |s: &str| {
                    self.entries.get(s).is_some_and(|e| e.agent_live())
                        && self.queue.attention(s).working
                };
                let one = |p: &Path| ledger.place(p).one_heavy;
                let decision = match crate::governor::ask(&ask, &live, &one) {
                    crate::governor::Turn::Go => serde_json::json!({"mac": "go"}),
                    crate::governor::Turn::Wait(n) => {
                        // Waiting for the Mac is not a quiet turn: no stall card while it lasts.
                        let _ = self.queue.activity(id, now);
                        serde_json::json!({"mac": "wait", "place": n})
                    }
                };
                Ok(Reply::HookDecision {
                    decision: Some(decision),
                })
            }
            "MacDone" => {
                let call = payload["tool_use_id"].as_str().unwrap_or_default();
                crate::governor::done(&self.home, id, call, now);
                Ok(Reply::Ack)
            }
            _ => Err("unknown Mac event".into()),
        }
    }

    /// The user's Run now (`Request::MacRunNow`): the session's waiting heavy work runs at once. A session that no
    /// longer waits (it just got its slot) leaves nothing to do.
    pub(super) fn mac_run_now(&mut self, id: &str) -> Reply {
        crate::governor::run_now(&self.home, id);
        Reply::Ack
    }

    /// A session's attention as the window sees it: the queue's, and its place in the Mac's line while it waits there.
    pub(super) fn attention_of(&self, id: &str) -> queue::Attention {
        let mut a = self.queue.attention(id);
        // A hook that ended (Esc, a crash, a stopped seat) stops asking: its seat no longer reads as waiting.
        let agent_live = self.entries.get(id).is_some_and(|e| e.agent_live());
        let live = agent_live && a.working;
        a.compacting = a.compacting && agent_live;
        a.activity = a.activity.filter(|_| live);
        a.mac_wait = (crate::governor::waiting(&self.home, id, queue::now_ms()))
            .filter(|_| live)
            .map(|(n, _)| n as u32);
        a.stuck = self.seat_stuck(id); // ticket 1191: shown only, as `mac_wait`
        a
    }
}
