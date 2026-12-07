//! ORCH-2 §4.2 (`policy.rs`): what the policy pass reads from the registry, and U3's deny of a tool permission
//! prompt no one answered in an unattended place.
use super::*;

impl Sessions {
    /// U3: denies each tool permission prompt (`policy::gate::tool_permission`, on the window's annotated copy) whose
    /// session works in a place that denies after a wait (`policy::deny_after_ms`) and that waited that long. Every
    /// other item (an owner card, an outward call, a plan, a question, a dialog, folder trust, a sign-in) is left for
    /// the owner. Returns the sessions whose prompt was denied, for their items to read `needs_you`.
    pub(crate) fn unattended_denies(&mut self, now: u64) -> Vec<String> {
        let ledger = crate::ledger::Ledger::open(&self.home);
        let due: Vec<(String, String)> = self
            .queue
            .items()
            .iter()
            .filter(|i| i.kind == queue::Kind::Permission)
            .filter_map(|i| {
                let entry = self.entries.get(&i.session_id)?;
                let place = ledger
                    .of_seat(&i.session_id)
                    .map_or_else(|| entry.meta.project.clone(), |t| t.place);
                let after = crate::policy::deny_after_ms(&ledger.place(&place));
                let item = self.annotated(i.clone());
                crate::policy::gate::u3_denies(&item, after, now)
                    .then(|| (i.id.clone(), i.session_id.clone()))
            })
            .collect();
        let mut denied = vec![];
        for (id, session) in due {
            let Ok(item) = self.queue.decision(&id) else {
                continue;
            };
            // A hook still waiting takes the text as its own deny message; a prompt on the screen is declined with
            // Esc and the text follows as the core's line.
            let hooked = self.queue.hook_live(&item, now);
            let note = hooked.then_some(crate::policy::gate::DENY_TEXT);
            if let Err(e) = self.answer_inner(&id, queue::Answer::Deny, false, note, false, now) {
                eprintln!("policy: U3 deny of {id} failed: {e}");
                continue;
            }
            if !hooked {
                let _ = self.core_line(&session, crate::policy::gate::DENY_TEXT.into());
            }
            denied.push(session);
        }
        denied
    }
    /// The epoch second a session's usage limit resets, while it is at its limit (the policy's `quota` trigger).
    pub(crate) fn quota_until(&self, id: &str) -> Option<i64> {
        let live = self.seat_facts(id).live;
        self.session_limit(id, live, queue::now_ms() as i64 / 1000)
            .map(|l| l.until)
    }
    /// U4 (K8): whether the core cannot see how a scheduled run's session ended: no record of it (it was not found
    /// again after a restart), or its process is gone with no exit observed (`Resumable`, the events' `lost`).
    pub(crate) fn run_end_unknown(&self, id: &str) -> bool {
        self.entries
            .get(id)
            .is_none_or(|e| e.meta.state == SessionState::Resumable)
    }
    /// The process identity of a session's agent now, for a Destroyed proof after its stop (U6).
    pub(crate) fn proc_id_of(&self, id: &str) -> Option<crate::proc_id::ProcId> {
        let pty = self.entries.get(id)?.pty.as_ref()?;
        crate::proc_id::ProcId::leader(pty.pid(), pty.agent_started())
    }
}
