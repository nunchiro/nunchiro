//! The policy pass: once per auto-advance pass (`advance::spawn`), over the open items of each place a policy drives
//! (`policy::drives`). What the registry knows is read under its lock, git with no lock held, then each planned step
//! runs through the request path a lead's CLI call takes (`act.rs`), and the row's tally is written to the item.
//! The refusal of what waited too long (`act::refuse_due`) runs on a timer of its own, never behind this pass's git reads.
//!
//! Also here: the startup step (U4's `pause_for_unknown` for runs whose end is unknown after a restart), U2's queued line for agents without a blocking hook, U3's deny, and `task policy list`.
use super::*;
use crate::ledger::{Ledger, Task, Who};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The `Who` of a policy action at `place` (K3): the place coordinator's authority (it decides) and no more: it is a
/// session to every check, so the owner's rules refuse it, and it is no seat of any task, so it never records a
/// verdict. Its name is the identity `policy:<place>`.
pub(crate) fn who(place: &Path, lead: Option<String>) -> Who {
    let id = identity(place);
    Who {
        conversation: None,
        place: Some(place.to_path_buf()),
        lead,
        decides: true,
        session: Some(id.clone()),
        name: id,
    }
}

/// The core's startup step, once per core (U4), run by `Sessions::open` before the registry is shared: before any
/// event is observed and before any schedule follows a run (`observe_events` would mark a lost run `failed` first, and
/// a failed run never enters the pause). Each repeating schedule whose last run's session `unknown` names (the core
/// cannot see how it ended) enters its system pause (K8). True when any entered. The `classic` migration needs no
/// step: `Ledger::read` does it.
pub(crate) fn startup(
    schedules: &mut crate::schedule::Schedules,
    unknown: &dyn Fn(&str) -> bool,
) -> bool {
    match schedules.pause_unknown_runs(unknown, crate::queue::now_ms()) {
        Ok(ids) => {
            for id in &ids {
                eprintln!("policy: schedule {id} paused: its last run's end is unknown");
            }
            !ids.is_empty()
        }
        Err(e) => {
            eprintln!("policy: pause_for_unknown not checked: {e}");
            false
        }
    }
}

/// U4: an end of `state` the core observed itself, from a state it had seen before (an exit, a failure, a turn end
/// it recorded), is a verified terminal receipt for a run paused as unknown. A first state (`before` is `None`: a row
/// read at start reads `exited` when its process could not be found) and `lost` are not.
pub(crate) fn observed_end(before: Option<&str>, state: &str) -> bool {
    before.is_some() && matches!(state, "exited" | "failed" | "waiting")
}

/// `task policy list`: each place's profile, who acts on it, and its rows.
pub fn listing(places: &[(PathBuf, Place)]) -> String {
    if places.is_empty() {
        return "No place has stored rules; every place reads interactive (no policy).".into();
    }
    let mut out = vec![];
    for (path, p) in places {
        let profile = Profile::of(p);
        let source = if p.policy.is_empty() {
            "bundle"
        } else {
            "[[policy]] rows"
        };
        out.push(format!(
            "{}: profile {} ({source})",
            path.display(),
            profile.word()
        ));
        let rows = rules(p);
        if !p.auto {
            out.push("  auto-advance is off: no policy runs, nothing is refused by time".into());
        } else if rows.is_empty() && deny_after_ms(p).is_none() {
            out.push("  no policy runs".into());
        }
        out.extend(rows.iter().map(|r| format!("  {}", r.line())));
        if let Some(ms) = deny_after_ms(p) {
            out.push(format!(
                "  a waiting permission or outward request is refused after {} min, never allowed",
                ms / 60_000
            ));
            if rows.is_empty() {
                out.push("  no other policy runs".into());
            }
        }
        if core_proof(p) {
            out.push("  an agent's close needs the core's receipt (proof core)".into());
        }
    }
    out.join("\n")
}

/// What the pass saw of an item's writer: the registry's facts, then git's (`dirty`, `head`, `moved`).
#[derive(Debug, Clone, Default)]
pub(crate) struct WriterView {
    pub session: String,
    pub name: String,
    pub kind: Option<crate::api::AgentKind>,
    pub live: bool,
    pub working: bool,
    /// It waits for someone (a card, `agent ask --wait`): its turn has not ended.
    pub waits: bool,
    /// A queued message is held by transport (draft in box, prompt/dialog, busy): transport state, never a stall (§2.5).
    pub held: bool,
    pub last: u64,
    pub since: u64,
    pub cwd: PathBuf,
    pub quota_until: Option<i64>,
    pub dirty: bool,
    pub head: Option<String>,
    pub moved: bool,
    /// The commit the seat's session started at (`Session.start_commit`), read under the registry lock.
    pub start: Option<String>,
    /// Quiet counts from here at the earliest (`Watched`); `last` stays as observed, since it names the stall episode.
    pub quiet_from: u64,
}

/// When the pass last looked, and since when it has looked without a gap. Time nobody watched (the Mac slept, the core
/// was down) is not quiet time: a seat reads stalled only after a full wait since the last gap.
#[derive(Debug, Default)]
struct Watched {
    last_pass: u64,
    from: u64,
}

impl Watched {
    const fn new() -> Self {
        Self {
            last_pass: 0,
            from: 0,
        }
    }
    /// Opens a pass at `now` and gives the time quiet may count from: `now` itself on the first pass and after a gap.
    fn open(&mut self, now: u64) -> u64 {
        let last_pass = std::mem::replace(&mut self.last_pass, now);
        if last_pass == 0 || now.saturating_sub(last_pass) > crate::liveness::live::GAP_MS {
            self.from = now;
        }
        // A clock set back must not leave the start in the future.
        self.from = self.from.min(now);
        self.from
    }
}

static WATCHED: Mutex<Watched> = Mutex::new(Watched::new());

impl WriterView {
    pub(crate) fn turn_ended(&self) -> bool {
        self.live && !self.working && !self.waits
    }
}

/// The trigger facts of one item, pure: `rev` is `revision_of(task)` read now.
pub(crate) fn item_facts(
    task: &Task,
    w: Option<&WriterView>,
    rev: Option<&str>,
    now: u64,
) -> ItemFacts {
    let at_rev = |r: &str| rev == Some(r);
    let verdict = task
        .review
        .as_ref()
        .filter(|r| at_rev(&r.revision) && crate::ledger::round::valid(task, r))
        .map(|r| (r.at, r.pass));
    let signal_now = task
        .signal
        .as_ref()
        .filter(|s| s.revision.as_deref().is_none_or(at_rev));
    // MF-6: an item with a worktree whose revision git did not read now has no settled episode (a transient read
    // failure would flap it between the revision and "none").
    let settles = signal_now.is_some() || verdict.is_some_and(|(_, pass)| pass);
    let settled = match rev {
        Some(r) => settles.then(|| r.to_string()),
        None => (settles && task.worktrees.is_empty()).then(|| "none".to_string()),
    };
    let Some(w) = w else {
        return ItemFacts {
            settled,
            verdict,
            ..ItemFacts::default()
        };
    };
    // A tree git did not read (no `head`) is no clean turn end (fail closed).
    let clean = w.head.is_some()
        && turn_end_clean(&WriterFacts {
            turn_ended: w.turn_ended(),
            dirty: w.dirty,
            moved: w.moved,
            verdict_at_head: verdict.is_some(),
        });
    let last = w.last.max(w.quiet_from);
    let quiet = now.saturating_sub(last.max(w.since));
    let stalled = w.live
        && !settles
        && !w.held
        && ((w.working && now.saturating_sub(last) >= crate::liveness::quiet_ms())
            || (w.turn_ended() && !clean && quiet >= crate::liveness::stall_ms()));
    ItemFacts {
        turn_end_clean: clean.then(|| format!("{}@{}", w.session, w.head.as_deref().unwrap_or(""))),
        settled,
        verdict,
        stalled: stalled.then(|| format!("{}@{}", w.session, w.last)),
        quota: w
            .quota_until
            .filter(|_| w.live)
            .map(|until| format!("{}@{until}", w.session)),
    }
}

/// The bound of each git read the pass makes with no lock held.
pub(crate) const GIT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// U1 (SF-2): `HEAD` of `dir` moved since the seat started: it has commits its start commit (`start`, the session's
/// own record) does not. With no start commit recorded, it is read against the place's checked-out commit, and a seat
/// with no worktree of its own (`dir` is the place) then never reads moved: the pass cannot tell its start.
pub(crate) fn moved(dir: &Path, place: &Path, start: Option<&str>) -> bool {
    let base = match start {
        Some(sha) => sha.to_string(),
        None if dir == place => return false,
        None => {
            let Some(base) = crate::process::git_read(place, &["rev-parse", "HEAD"], GIT_WAIT)
                .ok()
                .map(|o| String::from_utf8_lossy(&o).trim().to_string())
            else {
                return false;
            };
            base
        }
    };
    crate::process::git_read(
        dir,
        &["rev-list", "--count", &format!("{base}..HEAD")],
        GIT_WAIT,
    )
    .ok()
    .and_then(|o| String::from_utf8_lossy(&o).trim().parse::<u64>().ok())
    .is_some_and(|n| n > 0)
}

/// The writer of `task` as the registry sees it now, under its lock; git is read later.
fn writer_of(sessions: &crate::sessions::Sessions, task: &Task) -> Option<WriterView> {
    let seat = task.seats.iter().rev().find(|s| s.writes)?;
    let f = sessions.seat_facts(&seat.session);
    let held = sessions
        .live_seat_facts(&seat.session)
        .hold_cause()
        .is_some();
    Some(WriterView {
        session: seat.session.clone(),
        name: seat.name.clone(),
        kind: seat.kind,
        live: f.live,
        working: f.working,
        waits: f.waits,
        held,
        last: f.last,
        since: f.since,
        cwd: f.cwd,
        quota_until: sessions.quota_until(&seat.session),
        start: sessions.start_sha(&seat.session),
        // Fail closed (U1, T3): dirty until git says the tree is clean.
        dirty: true,
        ..WriterView::default()
    })
}

/// One pass, reading `orch.kernel` once when invoked directly (tests).
#[cfg(test)]
pub(crate) fn pass(registry: &Mutex<crate::sessions::Sessions>, home: &Path, now: u64) {
    use crate::liveness::shadow::{FEATURE, mode};
    let kernel = mode(
        registry
            .lock()
            .unwrap()
            .feature::<String>(FEATURE)
            .as_deref(),
    );
    pass_in_mode(registry, home, kernel, now);
    super::act::refuse_due(registry, home, now);
}

/// One pass using the single `orch.kernel` mode read for this tick (`Mode::Off` skips the policy pass).
pub(crate) fn pass_in_mode(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    kernel: crate::liveness::shadow::Mode,
    now: u64,
) {
    if kernel == crate::liveness::shadow::Mode::Off {
        return;
    }
    let quiet_from = WATCHED.lock().unwrap_or_else(|e| e.into_inner()).open(now);
    let shadow = kernel == crate::liveness::shadow::Mode::Shadow;
    let ledger = Ledger::open(home);
    let tasks = ledger.list().unwrap_or_default();
    let mut all_places: std::collections::BTreeMap<PathBuf, Place> =
        ledger.places().unwrap_or_default().into_iter().collect();
    // Phase 2 (O2-10): include fresh places of open tasks not yet written into `s.places`.
    for task in tasks.iter().filter(|t| t.closed.is_none()) {
        all_places
            .entry(task.place.clone())
            .or_insert_with(|| ledger.place(&task.place));
    }
    let driven: Vec<(PathBuf, Place, Vec<Rule>)> = all_places
        .into_iter()
        .filter_map(|(path, p)| {
            if shadow {
                drives_in_shadow(&p).then(|| {
                    let r = rules(&p);
                    (path, p, r)
                })
            } else {
                let r = live_rules(&p);
                (!r.is_empty()).then_some((path, p, r))
            }
        })
        .collect();
    let reads = crate::ledger::review::Reads::default();
    for (place, rules_of, rows) in &driven {
        let u2_on = drives_in_shadow(rules_of);
        for task in tasks.iter().filter(|t| {
            t.place == *place
                && t.closed.is_none()
                && t.custody.holder != crate::ledger::CustodyHolder::Owner
        }) {
            if let Err(e) = item_pass(registry, home, task, rows, u2_on, quiet_from, &reads, now) {
                eprintln!("policy: task {}: {e}", task.id);
            }
        }
    }
    super::act::replace_follow_ups(registry, home, now);
}

/// One item: facts, plan, steps, tally.
#[allow(clippy::too_many_arguments)]
pub(crate) fn item_pass(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
    rows: &[Rule],
    u2_on: bool,
    quiet_from: u64,
    reads: &crate::ledger::review::Reads,
    now: u64,
) -> Result<(), String> {
    let mut writer = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        writer_of(&sessions, task)
    };
    if let Some(w) = writer.as_mut() {
        w.quiet_from = quiet_from;
    }
    let rev = match task.worktrees.is_empty() {
        true => crate::ledger::round::current(task),
        false => reads.revision(task),
    };
    if let Some(w) = writer.as_mut().filter(|w| w.live) {
        if let Some((dirty, head)) = gate::tree_state_bounded(&w.cwd, GIT_WAIT) {
            (w.dirty, w.head) = (dirty, Some(head));
        }
        w.moved = moved(&w.cwd, &task.place, w.start.as_deref());
    }
    if u2_on {
        settle_line(registry, rows, writer.as_ref());
    }
    let facts = item_facts(task, writer.as_ref(), rev.as_deref(), now);
    let steps = plan(rows, &fired(&facts), &task.policy);
    let ledger = Ledger::open(home);
    for step in steps {
        // The pass may have read the revision long ago, for a sibling, and a judge may have run since. No step acts on
        // an old one: the next pass plans again.
        if crate::ledger::round::current(task) != rev {
            break;
        }
        let done =
            super::act::run_step(registry, home, task, writer.as_ref(), rev.as_deref(), &step);
        let mut spent = false;
        ledger.change_task_with_wakes(&task.id, |t, _| {
            spent = record(&mut t.policy, &step, done);
            Ok(true)
        })?;
        if spent {
            super::act::raise_failed(registry, task, &step);
        }
    }
    Ok(())
}

/// U2 for an agent with no blocking turn-end hook (any agent but Claude): one queued line per revision.
fn settle_line(registry: &Mutex<crate::sessions::Sessions>, rows: &[Rule], w: Option<&WriterView>) {
    let Some(w) = w.filter(|w| w.turn_ended() && w.kind != Some(crate::api::AgentKind::Claude))
    else {
        return;
    };
    let Some(head) = w.head.as_deref() else {
        return;
    };
    if gate::settle_gate(true, rows, w.dirty, 0)
        && gate::take_use(&w.session, &format!("queued:{head}"), 1)
        && let Ok(mut sessions) = registry.lock()
        && let Err(e) = sessions.core_line(&w.session, gate::SETTLE_LINE.into())
    {
        eprintln!("policy: settle line to {} not queued: {e}", w.session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const M: u64 = 60_000;
    /// The minute, of 60 watched from `start`, at which the unattended row first replaces the writer.
    fn replaced(clock: &mut Watched, w: &WriterView, start: u64) -> Option<u64> {
        let task = r#"{"id": "t", "place": "/p", "title": "x", "created": 1, "updated": 1}"#;
        let task: Task = serde_json::from_str(task).unwrap();
        let rows = [Rule::new(Trigger::Stalled, Action::Replace, Some(1))];
        (0..=60).find(|m| {
            let (now, mut w) = (start + m * M, w.clone());
            w.quiet_from = clock.open(now);
            let facts = item_facts(&task, Some(&w), None, now);
            !plan(&rows, &fired(&facts), &[]).is_empty()
        })
    }

    #[test]
    fn policy_sleep_is_no_stall_but_watched_quiet_is() {
        let (t0, wake) = (1_000 * M, 1_480 * M);
        for (working, wait) in [(true, 25), (false, 20)] {
            let w = WriterView {
                live: true,
                working,
                last: t0,
                ..WriterView::default()
            };
            let mut clock = Watched::default();
            clock.open(t0);
            // Eight hours asleep, then a core's first pass: replaced only after a whole watched wait.
            assert_eq!(replaced(&mut clock, &w, wake), Some(wait), "{working}");
            clock = Watched::default();
            assert_eq!(replaced(&mut clock, &w, wake), Some(wait), "{working}");
        }
    }
}
