//! ORCH-2 §4.2 U4, `ORCH-1b` Amendment 3 (O2-05): `pause_for_unknown`. Under K8 an unknown end never proves a run
//! is over. When a repeating entry's last run started a session whose end the core cannot observe after a crash or a
//! restart, the entry enters a system pause instead of firing blindly again. Only a verified terminal receipt for
//! that run's session lifts it.
//!
//! The system pause is its own field, apart from `paused` (the owner's switch): entering it never sets `paused`,
//! lifting it never clears `paused`, and the owner's resume does not lift it. While it is set the entry's MAC covers
//! it (`mac_of`), so a file edit that clears it is refused on load as any other forged entry.
//!
//! Phase 0b ships the state, the fire check (`take_due` skips the entry) and these helpers. The core does not yet
//! call `pause_unknown_runs` or `lift_unknown`; `O2-09` wires them (ORCH-2 §6).
use super::{Entry, Schedules};
use crate::ledger::ReceiptBy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The system pause of one entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct UnknownPause {
    /// The session of the run whose end is unknown: only a receipt for this session lifts the pause.
    pub session: String,
    /// When the pause began (unix ms).
    pub since: u64,
}

/// A terminal fact about one run's session. Only `ReceiptBy::Core`, a fact the core observed itself (an exit it saw,
/// a Destroyed proof, a turn end it recorded), is verified; a session's own word (`ReceiptBy::Seat`) is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalReceipt {
    pub session: String,
    pub by: ReceiptBy,
}

/// The session `e` would enter the system pause for, if that session's end is unknown: `e` repeats, is not paused
/// for one already, and its last run started a session and is still open. `NeedsYou` is open too: `follow` sets it
/// while the session waits on the owner, and the run may still go on.
pub fn should_enter(e: &Entry) -> Option<&str> {
    let open = e
        .last
        .as_ref()
        .filter(|l| matches!(l.result, None | Some(super::Outcome::NeedsYou)))?;
    if !e.daily || e.pause_for_unknown.is_some() {
        return None;
    }
    open.session.as_deref()
}

/// K8: `e` enters the system pause when `should_enter` names a session and that session's end is unknown now
/// (`unknown`). True when it entered now.
pub fn enter(e: &mut Entry, unknown: &dyn Fn(&str) -> bool, now: u64) -> bool {
    let Some(session) = should_enter(e).filter(|s| unknown(s)).map(str::to_owned) else {
        return false;
    };
    e.pause_for_unknown = Some(UnknownPause {
        session,
        since: now,
    });
    true
}

/// `receipt` lifts `e`'s system pause: a verified receipt for the paused run's session.
pub fn should_lift(e: &Entry, receipt: &TerminalReceipt) -> bool {
    receipt.by == ReceiptBy::Core
        && e.pause_for_unknown
            .as_ref()
            .is_some_and(|p| p.session == receipt.session)
}

/// Lifts `e`'s system pause when `should_lift`. The owner's `paused` is never touched. True when lifted.
pub fn lift(e: &mut Entry, receipt: &TerminalReceipt) -> bool {
    if !should_lift(e, receipt) {
        return false;
    }
    e.pause_for_unknown = None;
    true
}

impl Schedules {
    /// `enter` on every entry, in one write when any changed; the ids that entered. `unknown` is asked once per
    /// session, before the write.
    pub fn pause_unknown_runs(
        &mut self,
        unknown: &dyn Fn(&str) -> bool,
        now: u64,
    ) -> Result<Vec<String>, String> {
        let lost: BTreeSet<String> = self
            .list()?
            .iter()
            .filter_map(should_enter)
            .collect::<BTreeSet<&str>>()
            .into_iter()
            .filter(|s| unknown(s))
            .map(str::to_owned)
            .collect();
        if lost.is_empty() {
            return Ok(vec![]);
        }
        let lost = |s: &str| lost.contains(s);
        self.edit(|all| {
            Ok(all
                .iter_mut()
                .filter_map(|e| enter(e, &lost, now).then(|| e.id.clone()))
                .collect())
        })
    }
    /// `lift` on every entry paused for `receipt`'s session, in one write when any changed; how many lifted.
    pub fn lift_unknown(&mut self, receipt: &TerminalReceipt) -> Result<usize, String> {
        if !self.list()?.iter().any(|e| should_lift(e, receipt)) {
            return Ok(0);
        }
        self.edit(|all| {
            Ok(all
                .iter_mut()
                .filter_map(|e| lift(e, receipt).then_some(()))
                .count())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FILE, Last, Outcome, Run};
    use super::*;
    use crate::api::AgentKind;
    use std::path::{Path, PathBuf};

    const DAY: u64 = 86_400_000;

    fn home(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nunchiro-unknown-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    /// A daily entry at 09:00 UTC whose last run (session `s1`) fired at `fired` and has no result.
    fn running(dir: &Path, fired: u64, daily: bool) -> Schedules {
        let mut all = Schedules::load(dir);
        let run = Run {
            kind: AgentKind::Claude,
            project: dir.to_path_buf(),
            label: String::new(),
            model: None,
            effort: None,
            task: None,
            teammate: None,
            level: None,
        };
        let known = std::collections::BTreeSet::from([dir.to_string_lossy().into_owned()]);
        let e = all
            .add(run, "09:00".into(), daily, None, &known, 0, &|_| 0)
            .unwrap();
        let last = Last {
            session: Some("s1".into()),
            at: fired,
            result: None,
            reason: None,
        };
        all.record(&e, last);
        all
    }

    fn receipt(session: &str, by: ReceiptBy) -> TerminalReceipt {
        TerminalReceipt {
            session: session.into(),
            by,
        }
    }

    fn due_at(all: &mut Schedules, now: u64) -> usize {
        all.take_due(now, &|_| 0).len()
    }

    #[test]
    fn schedule_unknown_last_run_pauses_a_repeating_entry_and_it_does_not_fire() {
        let dir = home("enter");
        let mut all = running(&dir, 9 * 3_600_000, true);
        let next = all.list().unwrap()[0].next_ms;
        assert_eq!(
            all.pause_unknown_runs(&|s| s == "s1", DAY).unwrap().len(),
            1
        );
        let e = &all.list().unwrap()[0];
        assert_eq!(
            e.pause_for_unknown,
            Some(UnknownPause {
                session: "s1".into(),
                since: DAY
            })
        );
        assert!(!e.paused, "the owner's switch stays as it was");
        assert_eq!(due_at(&mut all, next), 0, "skipped while paused");
        assert_eq!(all.list().unwrap()[0].next_ms, next, "its time is kept");
        // The pause is stored and signed: a reload keeps it, and a file edit that clears it is refused.
        assert!(
            Schedules::load(&dir).list().unwrap()[0]
                .pause_for_unknown
                .is_some()
        );
        let path = dir.join(FILE);
        let text = std::fs::read_to_string(&path).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json["schedules"][0]
            .as_object_mut()
            .unwrap()
            .remove("pause_for_unknown");
        std::fs::write(&path, json.to_string()).unwrap();
        assert!(
            Schedules::load(&dir).list().is_err(),
            "forged clear refused"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn schedule_unknown_only_a_repeating_entry_with_an_open_unknown_run_pauses() {
        let dir = home("only");
        // A once entry fires once anyway.
        let mut once = running(&dir, 1, false);
        assert!(once.pause_unknown_runs(&|_| true, DAY).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        let dir = home("only2");
        let mut all = running(&dir, 1, true);
        // Its session is known (live or ended): no pause.
        assert!(all.pause_unknown_runs(&|_| false, DAY).unwrap().is_empty());
        // A run with a result is over.
        let mut e = all.list().unwrap()[0].clone();
        e.last.as_mut().unwrap().result = Some(Outcome::Finished);
        assert!(!enter(&mut e, &|_| true, DAY));
        // A run that never started a session has nothing to wait for.
        e.last = Some(Last {
            session: None,
            at: 1,
            result: None,
            reason: Some("could not start".into()),
        });
        assert!(!enter(&mut e, &|_| true, DAY));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn schedule_unknown_verified_core_receipt_lifts_and_the_entry_fires_again() {
        let dir = home("lift");
        let mut all = running(&dir, 1, true);
        let next = all.list().unwrap()[0].next_ms;
        all.pause_unknown_runs(&|_| true, DAY).unwrap();
        // A session's own word is not a verified receipt; another session's receipt is not this run's.
        assert_eq!(
            all.lift_unknown(&receipt("s1", ReceiptBy::Seat)).unwrap(),
            0
        );
        assert_eq!(
            all.lift_unknown(&receipt("s2", ReceiptBy::Core)).unwrap(),
            0
        );
        assert_eq!(due_at(&mut all, next), 0);
        assert_eq!(
            all.lift_unknown(&receipt("s1", ReceiptBy::Core)).unwrap(),
            1
        );
        assert_eq!(all.list().unwrap()[0].pause_for_unknown, None);
        assert_eq!(due_at(&mut all, next), 1, "fires at its time again");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn schedule_unknown_lift_never_clears_an_owner_pause_and_resume_never_lifts() {
        let dir = home("owner");
        let mut all = running(&dir, 1, true);
        let id = all.list().unwrap()[0].id.clone();
        all.pause(&id, true, 2, &|_| 0).unwrap();
        all.pause_unknown_runs(&|_| true, DAY).unwrap();
        assert_eq!(
            all.lift_unknown(&receipt("s1", ReceiptBy::Core)).unwrap(),
            1
        );
        let e = &all.list().unwrap()[0];
        assert!(e.paused, "the owner's pause stays");
        assert_eq!(due_at(&mut all, e.next_ms.max(DAY) + DAY), 0);
        // The other way: the owner resumes while the system pause holds; the entry still does not fire.
        let dir2 = home("owner2");
        let mut two = running(&dir2, 1, true);
        let id = two.list().unwrap()[0].id.clone();
        two.pause(&id, true, 2, &|_| 0).unwrap();
        two.pause_unknown_runs(&|_| true, DAY).unwrap();
        two.pause(&id, false, DAY, &|_| 0).unwrap();
        let e = two.list().unwrap()[0].clone();
        assert!(!e.paused && e.pause_for_unknown.is_some());
        assert_eq!(due_at(&mut two, e.next_ms), 0);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&dir2).unwrap();
    }

    #[test]
    fn schedule_unknown_a_run_that_needs_you_is_still_open_and_pauses() {
        let dir = home("needs");
        let mut all = running(&dir, 9 * 3_600_000, true);
        let e = all.list().unwrap()[0].clone();
        let next = e.next_ms;
        let asking = Last {
            session: Some("s1".into()),
            at: 9 * 3_600_000,
            result: Some(Outcome::NeedsYou),
            reason: None,
        };
        all.record(&e, asking);
        assert_eq!(
            all.pause_unknown_runs(&|s| s == "s1", DAY).unwrap().len(),
            1
        );
        assert_eq!(due_at(&mut all, next), 0, "skipped while paused");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn schedule_unknown_asks_about_each_session_once() {
        let dir = home("once");
        let mut all = running(&dir, 1, true);
        let calls = std::cell::Cell::new(0);
        let unknown = |s: &str| {
            calls.set(calls.get() + 1);
            s == "s1"
        };
        assert_eq!(all.pause_unknown_runs(&unknown, DAY).unwrap().len(), 1);
        assert_eq!(calls.get(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn schedule_unknown_an_entry_from_before_loads_with_no_pause_and_keeps_its_mac() {
        let dir = home("old");
        let all = running(&dir, 1, true);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(
            !text.contains("pause_for_unknown"),
            "nothing written when unset"
        );
        drop(all);
        let again = Schedules::load(&dir);
        assert_eq!(again.list().unwrap()[0].pause_for_unknown, None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
