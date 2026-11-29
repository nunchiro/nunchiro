//! The coordinator's side of the ledger: the user's rules for a place, who coordinates it, and the no-card yes.

use super::*;

impl Ledger {
    /// One of the user's rules for a place (the switchboard in Settings > Team > How this place works), checked by
    /// `rule` before it is stored. Only the user's requests reach here (`ops`), never an agent's.
    pub fn set_rule(
        &self,
        place: &Path,
        rule: impl FnOnce(&mut Place) -> Result<(), String>,
    ) -> Result<Place, String> {
        self.change(|s| {
            let mut p = s.places.get(place).cloned().unwrap_or_default();
            rule(&mut p)?;
            s.places.insert(place.to_path_buf(), p.clone());
            Ok((p, true))
        })
    }

    /// The session that coordinates `place`, when the user named one.
    pub fn coordinator(&self, place: &Path) -> Option<String> {
        self.place(place).coordinator
    }

    /// The place `session` coordinates, when the user named it the coordinator of one.
    pub fn coordinated_by(&self, session: &str) -> Option<PathBuf> {
        let stored = self.read().ok()?;
        stored
            .places
            .into_iter()
            .find(|(_, p)| p.coordinator.as_deref() == Some(session))
            .map(|(place, _)| place)
    }

    /// Every session the user made a coordinator.
    pub fn coordinators(&self) -> Vec<String> {
        self.coordinator_map().into_values().collect()
    }
    /// Each place's coordinator session, where the user named one.
    pub fn coordinator_map(&self) -> std::collections::BTreeMap<PathBuf, String> {
        self.read()
            .map(|s| {
                s.places
                    .into_iter()
                    .filter_map(|(k, p)| Some((k, p.coordinator?)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The coordinator's turn budget for `place`: the turns after which a fresh session takes over with a checked
    /// handoff. `None`: the user set no budget. Default 150.
    pub fn coordinator_turn_budget(&self, place: &Path) -> Option<u32> {
        Some(self.place(place).turn_budget).filter(|b| *b > 0)
    }

    /// The user's yes to merging the files at `revision`.
    pub fn merge_ok(&self, id: &str, revision: &str, now: u64) -> Result<Task, String> {
        self.change(|s| {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && t.closed.is_none())
                .ok_or_else(|| format!("no open task {id}"))?;
            grant(t, revision);
            t.merge = Some(MergeOk {
                revision: revision.into(),
                at: now,
                into: None,
                pr: false,
            });
            t.updated = now;
            Ok((t.clone(), true))
        })
    }

    /// The user's no: any yes left from an earlier answer goes, its commits too. A task the ledger does not hold open
    /// has none.
    pub fn merge_no(&self, id: &str, now: u64) -> Result<(), String> {
        self.change(|s| {
            match s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && t.closed.is_none() && t.merge.is_some())
            {
                Some(t) => {
                    if let Some(no) = t.merge.take() {
                        t.granted
                            .retain(|c| !no.revision.split_whitespace().any(|r| r == c));
                    }
                    t.updated = now;
                    Ok(((), true))
                }
                None => Ok(((), false)),
            }
        })
    }

    /// The no-card yes of the user's rules: valid for exactly this commit and this branch (and its route).
    pub fn merge_granted(
        &self,
        id: &str,
        revision: &str,
        into: &str,
        pr: bool,
        now: u64,
    ) -> Result<Task, String> {
        self.change(|s| {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && t.closed.is_none())
                .ok_or_else(|| format!("no open task {id}"))?;
            grant(t, revision);
            t.merge = Some(MergeOk {
                revision: revision.into(),
                at: now,
                into: Some(into.into()),
                pr,
            });
            t.updated = now;
            Ok((t.clone(), true))
        })
    }

    /// The coordinator moved: the place's open tasks led by `from` follow it to `to`, so its seats, reviews, merges
    /// and the core's nudges go to the new coordinator.
    /// Every open task of the place whose lead is not `to` (whoever led it, or no one: a role that passed through
    /// "none" or a closed session strands nothing).
    pub fn rekey(&self, place: &Path, to: &str) -> Result<usize, String> {
        self.change(|s| {
            let mut n = 0;
            for t in s
                .tasks
                .iter_mut()
                .filter(|t| t.place == place && t.closed.is_none() && t.lead.as_deref() != Some(to))
            {
                t.lead = Some(to.into());
                n += 1;
            }
            Ok((n, n > 0))
        })
    }

    /// Each place whose coordinator session closed, with that session's name, until the user names another.
    pub fn coordinators_gone(&self) -> std::collections::BTreeMap<PathBuf, String> {
        self.read()
            .map(|s| {
                s.places
                    .into_iter()
                    .filter_map(|(k, p)| Some((k, p.coordinator_gone?)))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// A yes lets the commits of `revision` (one per worktree) merge: they are kept as the task's, once each.
fn grant(t: &mut Task, revision: &str) {
    for c in revision.split_whitespace() {
        if !t.granted.iter().any(|g| g == c) {
            t.granted.push(c.to_string());
        }
    }
}
