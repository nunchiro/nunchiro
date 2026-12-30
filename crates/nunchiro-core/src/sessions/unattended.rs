//! ORCH-2 §4.2 (`policy.rs`): what the policy pass reads from the registry, U3's deny of a tool permission prompt no
//! one answered in the place's time (`policy::deny_after_ms`), and the refusal of an outward request after that time.
use super::*;
use crate::ledger::CustodyHolder;
use std::path::PathBuf;
use std::sync::Mutex;

/// SF-6: the prompts U3 could not deny (no hook, and the screen cannot prove the request), per home: each is tried
/// once and raised once. An id leaves when its prompt does.
static UNANSWERABLE: Mutex<std::collections::BTreeSet<(PathBuf, String)>> =
    Mutex::new(std::collections::BTreeSet::new());
/// The `needs_you` reasons.
const DENIED: &str =
    "a tool permission prompt waited with no one to approve it; the core denied it (U3)";
const UNDENIED: &str = "a tool permission prompt waited with no one to approve it, and the core could not deny it \
     (the screen cannot prove the request): answer it in the agent's terminal (U3)";

/// Without a window Claude's hook would return after seconds and its own dialog would stop the session, so the hook of a
/// request that `refuse_outward` ends waits on. With `orch.kernel` off no pass runs, so nothing would end it.
pub(super) fn keep_hold(s: &mut Sessions, payload: &serde_json::Value) {
    use crate::liveness::shadow::{FEATURE, Mode, mode};
    if payload["nunchiro_hold"] != true
        || mode(s.feature::<String>(FEATURE).as_deref()) == Mode::Off
    {
        return;
    }
    let event = payload["nunchiro_event_id"].as_str();
    let mut items = s.queue.items().into_iter();
    if let Some(item) = items.find(|i| event.is_some() && i.hook_event_id.as_deref() == event)
        && s.outward_rule(&item).is_some()
    {
        s.queue.wait_windowless(s.claude_hook(&item));
    }
}

impl Sessions {
    /// The hook that may wait without a window. Not one for a file with rights: only a user at a window can say yes to it.
    fn claude_hook(&self, item: &queue::Decision) -> Option<String> {
        let claude = self.entries.get(&item.session_id)?.meta.kind == AgentKind::Claude;
        let rights = item.outward.as_deref() == Some(crate::rights_files::MARK);
        item.hook_event_id.clone().filter(|_| claude && !rights)
    }
    /// The place whose Room hears of the outward request `item`, its task and its wait. `None`: it stays the owner's.
    fn outward_rule(&self, item: &queue::Decision) -> Option<(PathBuf, Option<String>, u64)> {
        if !crate::policy::gate::outward_permission(&self.annotated(item.clone())) {
            return None;
        }
        let ledger = crate::ledger::Ledger::open(&self.home);
        let (place, task) = match ledger.standing(&item.session_id).ok()? {
            Some(t) if t.custody.holder == CustodyHolder::Owner => return None,
            Some(t) => (t.place, Some(t.id)),
            None => {
                let (id, project) = (item.session_id.clone(), PathBuf::new());
                let caller = crate::grants::Caller { id, project };
                (self.task_caller(Some(&caller), None).ok()?.place?, None)
            }
        };
        let after = crate::policy::deny_after_ms(&ledger.place(&place))?;
        Some((place, task, after))
    }
    /// Refuses each outward request that waited its place's time, through its own live channel only (never the screen).
    /// The Room's line comes first; without it nothing is refused, and the next pass tries again.
    fn refuse_outward(&mut self, now: u64) {
        use crate::{policy::gate, room};
        let ledger = crate::ledger::Ledger::open(&self.home);
        let mut failed = UNANSWERABLE.lock().unwrap_or_else(|e| e.into_inner());
        for item in self.queue.items() {
            let hooked = self.queue.hook_live(&item, now);
            let entry = self.entries.get(&item.session_id);
            let asks_mode = entry.and_then(|e| e.acp.as_ref()?.asks_mode(&item.id));
            let key = (self.home.clone(), item.id.clone());
            let live = (hooked || asks_mode == Some(false)) && !failed.contains(&key);
            let Some((_, _, after)) = live.then(|| self.outward_rule(&item)).flatten() else {
                let event = item.hook_event_id.as_deref();
                self.queue.windowless.remove(event.unwrap_or_default());
                continue;
            };
            self.queue.wait_windowless(self.claude_hook(&item));
            if now.saturating_sub(item.observed_at) < after {
                continue;
            }
            let text = gate::outward_refusal(after / 60_000);
            // Read again under the ledger's lock: the owner cannot take the task between this check and the refusal.
            let refused = ledger.hold_still(|| {
                let Some((place, task, _)) = self.outward_rule(&item) else {
                    return Ok(false);
                };
                let line = gate::outward_line(&self.annotated(item.clone()), task);
                let note = room::advance_note(&line, Some(&item.session_id));
                room::Log::open(&self.home, &place).team(room::PERSON, line, note)?;
                self.answer_inner(
                    &item.id,
                    queue::Answer::Deny,
                    false,
                    Some(&text),
                    false,
                    now,
                )
                .inspect_err(|_| _ = failed.insert(key))
                .map(|_| true)
            });
            match refused.and_then(|r| r) {
                // ACP carries no text with a refusal, so it follows as the core's line where the session may get one.
                Ok(true) if !hooked => drop(self.core_line(&item.session_id, text)),
                Ok(_) => {}
                Err(e) => eprintln!("policy: outward request {} not refused: {e}", item.id),
            }
        }
    }
    /// `item` is a tool permission prompt that U3 denies now.
    fn tool_due(&self, item: &queue::Decision, now: u64) -> bool {
        let Some(entry) = self.entries.get(&item.session_id) else {
            return false;
        };
        if entry.acp.as_ref().and_then(|a| a.asks_mode(&item.id)) == Some(true) {
            return false; // a change of the agent's mode, as to leave a plan, is the owner's
        }
        let ledger = crate::ledger::Ledger::open(&self.home);
        let Ok(task) = ledger.standing(&item.session_id) else {
            return false; // a ledger that does not read is not "no task": the next pass looks again
        };
        if task
            .as_ref()
            .is_some_and(|t| t.custody.holder == CustodyHolder::Owner)
        {
            return false; // MF-7: the owner works this item by hand
        }
        let place = task.map_or_else(|| entry.meta.project.clone(), |t| t.place);
        let after = crate::policy::deny_after_ms(&ledger.place(&place));
        crate::policy::gate::u3_denies(&self.annotated(item.clone()), after, now)
    }
    /// U3: denies each tool permission prompt (`policy::gate::tool_permission`, on the window's annotated copy) whose
    /// session works in a place that denies after a wait (`policy::deny_after_ms`) and that waited that long. Every
    /// other item (an owner card, an outward call, a plan, a question, a dialog, folder trust, a sign-in) is left for
    /// the owner, and so is every prompt of an item the owner holds (`task take`). Returns the sessions whose item
    /// reads `needs_you`, each with why: a prompt denied, or one the core could not deny (once per prompt, SF-6).
    pub(crate) fn unattended_denies(&mut self, now: u64) -> Vec<(String, &'static str)> {
        self.refuse_outward(now);
        let ledger = crate::ledger::Ledger::open(&self.home);
        let mut failed = UNANSWERABLE.lock().unwrap_or_else(|e| e.into_inner());
        let items = self.queue.items();
        failed.retain(|(h, id)| *h != self.home || items.iter().any(|i| i.id == *id));
        let due: Vec<(String, String)> = items
            .iter()
            .filter(|i| i.kind == queue::Kind::Permission)
            .filter(|i| !failed.contains(&(self.home.clone(), i.id.clone())))
            .filter(|i| self.tool_due(i, now))
            .map(|i| (i.id.clone(), i.session_id.clone()))
            .collect();
        let mut out = vec![];
        for (id, session) in due {
            let Ok(item) = self.queue.decision(&id) else {
                continue;
            };
            // A hook still waiting takes the text as its own deny message; a prompt on the screen is declined with
            // Esc and the text follows as the core's line.
            let hooked = self.queue.hook_live(&item, now);
            let note = hooked.then_some(crate::policy::gate::DENY_TEXT);
            // Read again under the ledger's lock, as in `refuse_outward`.
            let denied = ledger.hold_still(|| {
                if !self.tool_due(&item, now) {
                    return Ok(false);
                }
                self.answer_inner(&id, queue::Answer::Deny, false, note, false, now)
                    .map(|_| true)
            });
            match denied.and_then(|d| d) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(e) => {
                    // SF-6: tried once; the owner hears it once, and the pass does not retry it every second.
                    eprintln!("policy: U3 deny of {id} failed: {e}");
                    failed.insert((self.home.clone(), id));
                    out.push((session, UNDENIED));
                    continue;
                }
            }
            if !hooked {
                let _ = self.core_line(&session, crate::policy::gate::DENY_TEXT.into());
            }
            out.push((session, DENIED));
        }
        out
    }
    /// The epoch second a session's usage limit resets, while it is at its limit (the policy's `quota` trigger).
    pub(crate) fn quota_until(&self, id: &str) -> Option<i64> {
        let live = self.seat_facts(id).live;
        self.session_limit(id, live, queue::now_ms() as i64 / 1000)
            .map(|l| l.until)
    }
    /// The commit a session started at, when it started in a repository with one (U1's "moved since the seat
    /// started").
    pub(crate) fn start_sha(&self, id: &str) -> Option<String> {
        match self.entries.get(id)?.meta.start_commit.as_ref()? {
            crate::diff::Base::Commit { sha } => Some(sha.clone()),
            _ => None,
        }
    }
    /// A live session started under `id` (its child) still runs: `id` waits for its children (T3).
    pub(crate) fn has_live_child(&self, id: &str) -> bool {
        self.entries
            .values()
            .any(|e| e.agent_live() && e.meta.parent.as_deref() == Some(id))
    }
    /// The process identity of a session's agent now, for a Destroyed proof after its stop (U6).
    pub(crate) fn proc_id_of(&self, id: &str) -> Option<crate::proc_id::ProcId> {
        let pty = self.entries.get(id)?.pty.as_ref()?;
        crate::proc_id::ProcId::leader(pty.pid(), pty.agent_started())
    }
}

#[cfg(test)]
#[path = "unattended_tests.rs"]
mod tests;
