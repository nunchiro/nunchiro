//! The coordinator's side of the ledger: the user's rules for a place, who coordinates it, and the no-card yes.

use super::*;

/// In-memory snapshot of `ledger.json` parsed once per snapshot or refresh pass.
#[derive(Default)]
pub struct LedgerSnapshot {
    /// Nothing is known: no seat may write and no place may act by itself.
    unreadable: bool,
    tasks: Vec<Task>,
    places: std::collections::BTreeMap<PathBuf, Place>,
}

impl LedgerSnapshot {
    pub fn of_seat(&self, session: &str) -> Option<&Task> {
        self.tasks
            .iter()
            .find(|t| t.closed.is_none() && t.seats.iter().any(|s| s.session == session))
    }

    /// The open task that uses the worktree at `path`.
    pub(crate) fn of_worktree(&self, path: &Path) -> Option<&Task> {
        let on = |t: &&Task| t.closed.is_none() && t.worktrees.iter().any(|w| w == path);
        self.tasks.iter().find(on)
    }
    pub(crate) fn tasks(&self) -> &[Task] {
        &self.tasks
    }
    pub(crate) fn writer_free(
        &self,
        path: &Path,
        live: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        let Some(task) = self.of_worktree(path) else {
            return Ok(());
        };
        let waits = super::blockers(task, &self.tasks);
        if !waits.is_empty() {
            return Err(super::not_started(task, &waits));
        }
        super::one_writer(task, live)
    }

    pub(crate) fn unreadable(&self) -> bool {
        self.unreadable
    }

    /// Whether the user named `session` the Lead of a place.
    pub(crate) fn coordinates(&self, session: &str) -> bool {
        self.coordinated_by(session).is_some()
    }

    pub(crate) fn coordinated_by(&self, session: &str) -> Option<PathBuf> {
        let on = |p: &Place| p.coordinator.as_deref() == Some(session);
        let found = self.places.iter().find(|(_, p)| on(p));
        found.map(|(place, _)| place.clone())
    }

    pub fn seats_read_only(&self, prior: &[String]) -> bool {
        if self.unreadable {
            return true;
        }
        let held: Vec<&Seat> = self
            .tasks
            .iter()
            .flat_map(|t| &t.seats)
            .filter(|s| prior.contains(&s.session))
            .collect();
        !held.is_empty() && held.iter().all(|s| !s.writes)
    }

    pub fn place(&self, place: &Path) -> Place {
        if self.unreadable {
            return Place::unread();
        }
        self.places.get(place).cloned().unwrap_or_default()
    }
}

impl Ledger {
    pub fn load_snapshot(&self) -> LedgerSnapshot {
        self.snapshot().unwrap_or_else(|_| LedgerSnapshot {
            unreadable: true,
            ..LedgerSnapshot::default()
        })
    }
    /// One read for a decision that asks more than once: between two reads the second can fail or differ.
    pub(crate) fn snapshot(&self) -> Result<LedgerSnapshot, String> {
        let stored = self.read()?;
        Ok(LedgerSnapshot {
            tasks: stored.tasks,
            places: stored.places,
            unreadable: false,
        })
    }

    /// What this place decided; the defaults until the user changes one. When the
    /// ledger cannot be read, the narrowest rules: what starts or changes work asks `try_place` and refuses.
    pub fn place(&self, place: &Path) -> Place {
        self.try_place(place).unwrap_or_else(|_| Place::unread())
    }
    /// Fail-closed place lookup (returns Err if ledger.json is unreadable/corrupt).
    pub fn try_place(&self, place: &Path) -> Result<Place, String> {
        Ok(self.read()?.places.get(place).cloned().unwrap_or_default())
    }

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

    /// Whether `session` is a named Lead, also one whose takeover is still open. An error: the ledger cannot be read.
    pub(crate) fn leads(&self, session: &str) -> Result<bool, String> {
        let mut places = self.read()?.places.into_values();
        let is = |id: Option<String>| id.as_deref() == Some(session);
        Ok(places.any(|p| is(p.coordinator) || is(p.handed.and_then(|h| h.over).map(|o| o.0))))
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
                    reopened: false,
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
        self.merge_away(id, None, now)
    }
    /// `merge_no` by the user on the card of `revision`, with what the user wrote to it. The history keeps the no also
    /// when there was no yes before.
    pub(crate) fn merge_refused(
        &self,
        id: &str,
        revision: &str,
        answer: &crate::queue::Answer,
        now: u64,
    ) -> Result<(), String> {
        let text = match answer {
            crate::queue::Answer::DenyWith { text } => text.as_str(),
            _ => "",
        };
        self.merge_away(id, Some((revision, text)), now)
    }
    fn merge_away(&self, id: &str, no: Option<(&str, &str)>, now: u64) -> Result<(), String> {
        let no = no.filter(|_| matches!(crate::database::of(self.home()), Ok(Some(_))));
        self.change(|s| {
            let task = s.tasks.iter_mut().find(|t| t.id == id);
            if let (Some(t), Some((revision, text))) = (task, no) {
                t.merge_refused(revision, text, now);
            }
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
                None => Ok(((), no.is_some())),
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
                    reopened: false,
                });
                t.updated = now;
                Ok(((), true))
            },
            |s, ()| task_by_id(s, id),
        )
    }

    /// `place` gets another Lead in one write: `set` changes the role, the open tasks go to the Lead's key `to`, and
    /// `handed` names who led before. A takeover (`from`: the Lead it replaces, and that one's `workers`) takes the
    /// workers, the tasks of `from` and those of nobody. Every other change moves no worker and takes all tasks, so a
    /// role that passed through "none" or a closed session strands nothing.
    pub fn lead_change(
        &self,
        place: &Path,
        from: Option<(&str, Vec<String>)>,
        to: Option<&str>,
        set: impl FnOnce(&mut Place) -> Result<(), String>,
    ) -> Result<Place, String> {
        let old = from.as_ref().map(|(old, _)| old.to_string());
        let goes = |t: &Task| old.is_none() || t.lead.is_none() || t.lead == old;
        self.change(|s| Ok((hand(s, place, from, to, goes, set)?, true)))
    }

    /// A restart gives the session `old` the id `new`: each place that it leads names `new`, all in one write. A task of
    /// nobody stays one.
    pub(crate) fn lead_restarts(&self, from: (&str, Vec<String>), new: &str) -> Result<(), String> {
        self.change(|s| {
            let led = |p: &Place| p.coordinator.as_deref() == Some(from.0);
            let led = s.places.iter().filter(|(_, p)| led(p));
            let led: Vec<_> = led.map(|(place, _)| place.clone()).collect();
            for place in &led {
                let its_own = |t: &Task| t.lead.as_deref() == Some(from.0);
                hand(s, place, Some(from.clone()), Some(new), its_own, |p| {
                    p.coordinator = Some(new.into());
                    Ok(())
                })?;
            }
            Ok(((), !led.is_empty()))
        })
    }

    /// That restart made no session `new`: its tasks go back, and the role where nobody chose since. `gone`: the name of
    /// `old` when that one is closed by now; the place is then left as the close of its Lead leaves it, to its `bot`.
    pub(crate) fn lead_back(
        &self,
        old: &str,
        new: &str,
        gone: Option<String>,
        bot: impl Fn(&Path) -> Option<String>,
    ) -> Result<(), String> {
        let over = Some((old.to_string(), new.to_string()));
        let open = |p: &Place| p.handed.as_ref().is_some_and(|h| h.over == over);
        self.change(|s| {
            let places = s.places.iter().filter(|(_, p)| open(p));
            let places: Vec<_> = places.map(|(place, _)| place.clone()).collect();
            for place in &places {
                let of_new = |t: &&mut Task| t.place == *place && t.lead.as_deref() == Some(new);
                let moved = s.tasks.iter_mut().filter(of_new);
                moved.for_each(|t| t.lead = Some(old.into()));
                let p = s.places.entry(place.clone()).or_default();
                let h = p.handed.get_or_insert_default();
                (h.over, h.workers) = Default::default();
                if p.coordinator.as_deref() != Some(new) {
                    continue;
                }
                h.led(new.into()); // a request can have read `new` before this write
                (p.coordinator, h.to) = (Some(old.into()), Some(old.into()));
                if let Some(name) = gone.clone() {
                    let left = |p: &mut Place| {
                        (p.coordinator, p.coordinator_gone) = (None, Some(name));
                        Ok(())
                    };
                    hand(s, place, None, bot(place).as_deref(), |_| true, left)?;
                }
            }
            Ok(((), !places.is_empty()))
        })
    }

    /// The session `new` leads `place` from now (a turnover).
    pub(crate) fn name_lead(
        &self,
        place: &Path,
        from: Option<(&str, Vec<String>)>,
        new: &str,
    ) -> Result<Place, String> {
        self.lead_change(place, from, Some(new), |p| {
            p.coordinator = Some(new.into());
            p.coordinator_gone = None;
            Ok(())
        })
    }

    /// The takeovers that are not saved whole yet.
    pub(crate) fn unfollowed(&self) -> Result<Vec<(PathBuf, Handed)>, String> {
        let places = self.read()?.places.into_iter();
        let handed = places.filter_map(|(place, p)| Some((place, p.handed?)));
        Ok(handed.filter(|(_, h)| h.over.is_some()).collect())
    }

    pub(crate) fn followed(&self, place: &Path) -> Result<Place, String> {
        self.set_rule(place, |p| {
            (p.handed.iter_mut()).for_each(|h| (h.over, h.workers) = Default::default());
            Ok(())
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

impl Handed {
    /// A late request that names `id` goes to the present Lead.
    fn led(&mut self, id: String) {
        self.from.retain(|other| *other != id);
        self.from.push(id);
        self.from.drain(..self.from.len().saturating_sub(16)); // a request is never that late
    }
}

/// `Ledger::lead_change` within one write; `goes`: the open tasks that go to `to`.
fn hand(
    s: &mut Stored,
    place: &Path,
    from: Option<(&str, Vec<String>)>,
    to: Option<&str>,
    goes: impl Fn(&Task) -> bool,
    set: impl FnOnce(&mut Place) -> Result<(), String>,
) -> Result<Place, String> {
    let mut p = s.places.get(place).cloned().unwrap_or_default();
    let (old, listed) = from.unzip();
    if old.is_some() && p.coordinator.as_deref() != old {
        return Err("that session does not coordinate its project".into());
    }
    let was = p.coordinator.clone();
    set(&mut p)?;
    let mut h = p.handed.take().unwrap_or_default();
    if let Some(was) = was {
        h.led(was);
    }
    h.to = to.map(String::from);
    if let (Some(old), Some(workers)) = (old, listed) {
        (h.over, h.workers) = (to.map(|to| (old.into(), to.into())), workers);
    }
    p.handed = Some(h).filter(|h| !h.from.is_empty());
    if let Some(to) = to {
        let open = |t: &&mut Task| t.place == place && close::mergeable(t) && goes(t);
        for t in s.tasks.iter_mut().filter(open) {
            t.lead = Some(to.into());
        }
    }
    s.places.insert(place.to_path_buf(), p.clone());
    Ok(p)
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
