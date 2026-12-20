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
            let was = s.places.get(place).cloned().unwrap_or_default();
            let mut p = was.clone();
            rule(&mut p)?;
            merge_rules_changed(s, place, &was, &p);
            s.places.insert(place.to_path_buf(), p.clone());
            Ok((p, true))
        })
    }

    /// Every place with stored rules, and those rules.
    pub fn places(&self) -> Result<Vec<(PathBuf, Place)>, String> {
        Ok(self.read()?.places.into_iter().collect())
    }

    /// Whether the core has ever seen `place` with a remote on a host. An unreadable ledger says yes: the card, never
    /// a local merge.
    pub fn host_seen(&self, place: &Path) -> bool {
        self.read().map_or(true, |s| s.hosted.contains(place))
    }

    /// The core saw `place` with a remote on a host: remembered for good (written once).
    pub fn see_host(&self, place: &Path) -> Result<(), String> {
        if self.read().is_ok_and(|s| s.hosted.contains(place)) {
            return Ok(());
        }
        self.change(|s| Ok(((), s.hosted.insert(place.to_path_buf()))))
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
    /// SET-2: clear `default_machine` across all places referencing `alias`, returning sorted display names of
    /// cleared projects. Idempotent: a second call returns an empty Vec.
    pub fn clear_default_machine(&self, alias: &str) -> Result<Vec<String>, String> {
        self.change(|s| {
            let mut cleared = Vec::new();
            for (path, place) in s.places.iter_mut() {
                if place.default_machine.as_deref() == Some(alias) {
                    place.default_machine = None;
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| path.display().to_string());
                    cleared.push(name);
                }
            }
            cleared.sort();
            let changed = !cleared.is_empty();
            Ok((cleared, changed))
        })
    }

    /// SET-2: persist and reuse a durable staffing receipt on `Task.staff_receipt` before sending Start
    /// so retries of the same unassigned staffing attempt deduplicate on the destination core.
    pub fn ensure_staff_receipt(&self, id: &str, role: &str) -> Result<String, String> {
        let prefix = format!("staff-{}-", role.to_ascii_lowercase().replace(' ', "-"));
        self.change(|s| {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && t.closed.is_none())
                .ok_or_else(|| format!("no open task {id}"))?;
            if let Some(existing) = &t.staff_receipt
                && existing.starts_with(&prefix)
            {
                return Ok((existing.clone(), false));
            }
            let fresh = format!("{prefix}{}", crate::store::new_id()?);
            t.staff_receipt = Some(fresh.clone());
            Ok((fresh, true))
        })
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
        self.change_then(
            |s| {
                let t = s
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == id && close::mergeable(t))
                    .ok_or_else(|| format!("no open task {id}"))?;
                grant(t, revision);
                t.merge = Some(MergeOk {
                    revision: revision.into(),
                    at: now,
                    into: None,
                    pr: false,
                });
                t.updated = now;
                Ok(((), true))
            },
            |s, ()| task_by_id(s, id),
        )
    }

    /// The user's no: any yes left from an earlier answer goes, its commits too. A task the ledger does not hold open
    /// has none.
    pub fn merge_no(&self, id: &str, now: u64) -> Result<(), String> {
        self.change(|s| {
            match s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && close::mergeable(t) && t.merge.is_some())
            {
                Some(t) => {
                    if let Some(no) = t.merge.take() {
                        let gone = |c: &String| no.revision.split_whitespace().any(|r| r == c);
                        t.granted.retain(|c| !gone(c));
                        t.granted_into.retain(|(c, _)| !gone(c));
                    }
                    t.updated = now;
                    Ok(((), true))
                }
                None => Ok(((), false)),
            }
        })
    }

    /// The no-card yes of the user's rules: valid for exactly this commit and this branch (and its route). `given` is
    /// the place's rules the route was read from: when its merge rules changed since, nothing is stored (checked under
    /// the ledger's own lock, so a change that lands just before is never missed).
    pub fn merge_granted(
        &self,
        id: &str,
        revision: &str,
        into: &str,
        pr: bool,
        given: &Place,
        now: u64,
    ) -> Result<Task, String> {
        self.change_then(
            |s| {
                let place = s
                    .tasks
                    .iter()
                    .find(|t| t.id == id && close::mergeable(t))
                    .map(|t| t.place.clone())
                    .ok_or_else(|| format!("no open task {id}"))?;
                let rules = s.places.get(&place).cloned().unwrap_or_default();
                if merge_rules(&rules) != merge_rules(given) {
                    return Err("the user's merge rules changed while this was decided: nothing was merged; ask again".into());
                }
                let t = s
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == id && close::mergeable(t))
                    .ok_or_else(|| format!("no open task {id}"))?;
                // Kept with the branch this yes names: its commits are reviewed work there and nowhere else.
                for c in revision.split_whitespace() {
                    let pair = (c.to_string(), into.to_string());
                    if !t.granted_into.contains(&pair) {
                        t.granted_into.push(pair);
                    }
                }
                t.merge = Some(MergeOk {
                    revision: revision.into(),
                    at: now,
                    into: Some(into.into()),
                    pr,
                });
                t.updated = now;
                Ok(((), true))
            },
            |s, ()| task_by_id(s, id),
        )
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

/// The rules a no-card yes rests on.
fn merge_rules(p: &Place) -> impl PartialEq + '_ {
    (
        p.ask_main,
        p.ask_merge,
        &p.judge,
        &p.default_branch,
        review::effective_way(p),
        &p.review_paths,
    )
}

/// "Task work: ask me", "Into main: ask me", the judge or the default branch changed: a no-card yes the old rules gave
/// (`MergeOk.into`) goes from the place's open tasks, so the next ask follows the rules in force. A yes the user gave
/// on a card stays.
pub(super) fn merge_rules_changed(s: &mut Stored, place: &Path, was: &Place, now: &Place) {
    // A changed or cleared judge is another check than the one a no-card yes passed: such a yes goes too.
    if merge_rules(was) == merge_rules(now) {
        return;
    }
    for t in s.tasks.iter_mut().filter(|t| t.place == place) {
        // A branch the user now names the default one may have had yeses as a working branch, with no judge behind
        // them: they no longer make anything reviewed work there.
        if was.default_branch != now.default_branch {
            t.granted_into
                .retain(|(_, into)| now.default_branch.as_ref() != Some(into));
        }
        if close::mergeable(t) && t.merge.as_ref().is_some_and(|m| m.into.is_some()) {
            t.merge = None;
        }
    }
}

/// The user's yes on a card lets the commits of `revision` (one per worktree) merge: they are kept as the task's, once
/// each, for any branch.
fn grant(t: &mut Task, revision: &str) {
    for c in revision.split_whitespace() {
        if !t.granted.iter().any(|g| g == c) {
            t.granted.push(c.to_string());
        }
    }
}

/// ORCH-2 §4.3, §5.3 (Phase 2 / Phase 3): each place of a pre-Phase-3 ledger file with auto-advance on, `way` team or
/// strict (or non-empty `review_paths`) and no profile reads `classic`, in the ledger only (no project file).
/// `auto = false` stays without a profile: no policy. `Ledger::read` runs it once per file, before the file has both
/// `classic_migrated` and `defaults_v3_migrated`; the next write stores both, with no write of its own at startup.
pub(super) fn mark_classic(places: &mut std::collections::BTreeMap<PathBuf, Place>) {
    for p in places.values_mut() {
        if p.auto
            && p.profile.is_none()
            && (matches!(p.way.as_str(), "team" | "strict") || !p.review_paths.is_empty())
        {
            p.profile = Some("classic".into());
        }
    }
}
