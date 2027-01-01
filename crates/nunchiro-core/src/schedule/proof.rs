//! A seat may carry several scheduled sends. Only the send accepted for this run can prove its end.
use super::{APP_CLOSED, Last, Outcome, Schedules};

/// A reason on an open result keeps the existing Last wire and on-disk format.
pub const END_UNKNOWN: &str = "end unknown";

impl Last {
    pub(super) fn open(&self) -> bool {
        matches!(self.result, None | Some(Outcome::NeedsYou))
    }
}

pub(crate) enum Turn {
    Queued,
    Submitted,
    Finished,
    Unknown,
}

impl Schedules {
    /// This core has no send binding for an open task from a previous process.
    pub(crate) fn mark_unproved_on_start(&mut self) -> bool {
        let needs_mark = |e: &super::Entry| {
            e.run.task.is_some()
                && e.last.as_ref().is_some_and(|l| {
                    l.session.is_some() && l.open() && l.reason.as_deref() != Some(END_UNKNOWN)
                })
        };
        if !self.entries.iter().flatten().any(needs_mark) {
            return false;
        }
        self.edit(|all| {
            for entry in all.iter_mut().filter(|e| needs_mark(e)) {
                if let Some(last) = &mut entry.last {
                    last.result = None;
                    last.reason = Some(END_UNKNOWN.into());
                }
            }
            Ok(())
        })
        .is_ok()
    }

    /// A delivery or a cancellation can change the result without changing the seat's state.
    pub(crate) fn tracks(&self, session: &str) -> bool {
        !self.sends.is_empty()
            && self.entries.as_ref().is_ok_and(|all| {
                all.iter().any(|e| {
                    self.sends.contains_key(&e.id)
                        && e.last
                            .as_ref()
                            .is_some_and(|l| l.session.as_deref() == Some(session))
                })
            })
    }

    /// Return only the entries whose results changed. A second run sharing the seat must not retry an old failure.
    pub(crate) fn follow(
        &mut self,
        session: &str,
        before: Option<&str>,
        state: &str,
        proof: impl Fn(&str) -> Turn,
    ) -> Vec<String> {
        let mut changes = Vec::new();
        for entry in self.entries.iter().flatten() {
            let Some(last) = &entry.last else { continue };
            if !last.open() || last.session.as_deref() != Some(session) {
                continue;
            }
            let turn = match self.sends.get(&entry.id) {
                Some(send) => proof(send),
                None if entry.run.task.is_none() && last.reason.as_deref() != Some(END_UNKNOWN) => {
                    Turn::Submitted
                }
                None => Turn::Unknown,
            };
            let (result, reason) = match turn {
                Turn::Finished => (Some(Outcome::Finished), None),
                Turn::Unknown => (None, Some(END_UNKNOWN)),
                Turn::Queued
                    if matches!(state, "failed" | "exited" | "lost" | "ended")
                        || (state == "waiting" && before == Some("working")) =>
                {
                    (None, Some(END_UNKNOWN))
                }
                Turn::Queued => continue,
                Turn::Submitted => match state {
                    "working" => (None, None),
                    "question" | "permission" => (Some(Outcome::NeedsYou), None),
                    "failed" => (Some(Outcome::Failed), Some("the session failed")),
                    "waiting" if before.is_some() && before != Some("waiting") => {
                        (None, Some(END_UNKNOWN))
                    }
                    "exited" | "lost" | "ended" if last.result.is_none() => (
                        Some(Outcome::Failed),
                        Some(if before.is_none() {
                            APP_CLOSED
                        } else {
                            "the session ended before the task was done"
                        }),
                    ),
                    _ => continue,
                },
            };
            if (last.result, last.reason.as_deref()) != (result, reason) {
                changes.push((entry.id.clone(), result, reason));
            }
        }
        if changes.is_empty() {
            return Vec::new();
        }
        match self.edit(|all| {
            for (id, result, reason) in &changes {
                if let Some(last) = all
                    .iter_mut()
                    .find(|e| &e.id == id)
                    .and_then(|e| e.last.as_mut())
                {
                    last.result = *result;
                    last.reason = reason.map(Into::into);
                }
            }
            Ok(())
        }) {
            Ok(()) => changes.into_iter().map(|(id, _, _)| id).collect(),
            Err(e) => {
                crate::digest::faults::record(
                    self.path.parent().expect("schedules file has a parent"),
                    crate::digest::faults::Place::Schedules,
                    format_args!("schedules: last result not recorded: {e}"),
                );
                Vec::new()
            }
        }
    }
}
