//! Writer exclusion, place start budgets and atomic work item admission.
use super::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Bounded timeout for computing a checkout's real git dir outside the ledger lock (§3.4).
const CHECKOUT_KEY_TIMEOUT: Duration = Duration::from_secs(5);

fn remaining_checkout_budget(deadline: Instant) -> Result<Duration, String> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err("checkout key lookup timed out".into())
    } else {
        Ok(left)
    }
}

pub(crate) fn is_checkout_timeout(err: &str, deadline: Instant) -> bool {
    err.contains("timed out") || deadline.saturating_duration_since(Instant::now()).is_zero()
}

/// Physical checkout identity: `(canonical_worktree_path, canonical_real_git_dir)` (K4, §3.4).
pub type CheckoutKey = (PathBuf, PathBuf);

/// Computes `(canonical_worktree_path, canonical_real_git_dir)` outside the ledger lock (§3.4).
/// Fails closed with `checkout_unresolved` if canonicalization or `git rev-parse --absolute-git-dir` fails.
/// A plain folder (no `.git` in it or above it) shares no git dir: its key is its own path twice, so two writers
/// there still conflict. A `.git` that git cannot read (a broken or foreign pointer) stays unresolved.
pub fn checkout_key(path: &Path) -> Result<CheckoutKey, String> {
    checkout_key_with_timeout(path, CHECKOUT_KEY_TIMEOUT, None)
}

/// Like `checkout_key`, but clamps its git read to the remaining shared `deadline` and fails
/// closed with a timeout error when `deadline` is exhausted.
pub(crate) fn checkout_key_within(path: &Path, deadline: Instant) -> Result<CheckoutKey, String> {
    let left = remaining_checkout_budget(deadline)?;
    checkout_key_with_timeout(path, left.min(CHECKOUT_KEY_TIMEOUT), Some(deadline))
}

fn checkout_key_with_timeout(
    path: &Path,
    timeout: Duration,
    deadline: Option<Instant>,
) -> Result<CheckoutKey, String> {
    let worktree = std::fs::canonicalize(path)
        .map_err(|e| format!("checkout_unresolved: {}: {e}", path.display()))?;
    if !worktree.is_dir() {
        return Err(format!(
            "checkout_unresolved: {} is not a directory",
            worktree.display()
        ));
    }
    let out =
        match crate::process::git_read(&worktree, &["rev-parse", "--absolute-git-dir"], timeout) {
            Ok(out) => out,
            Err(e)
                if e.contains("timed out")
                    || deadline
                        .is_some_and(|d| d.saturating_duration_since(Instant::now()).is_zero()) =>
            {
                return Err(format!("checkout_unresolved: {}: {e}", worktree.display()));
            }
            Err(_)
                if !worktree
                    .ancestors()
                    .any(|a| a.join(".git").symlink_metadata().is_ok()) =>
            {
                return Ok((worktree.clone(), worktree));
            }
            Err(e) => return Err(format!("checkout_unresolved: {}: {e}", worktree.display())),
        };
    let raw = String::from_utf8(out).map_err(|_| {
        format!(
            "checkout_unresolved: non-UTF-8 git dir for {}",
            worktree.display()
        )
    })?;
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(format!(
            "checkout_unresolved: empty git dir for {}",
            worktree.display()
        ));
    }
    let git_dir = std::fs::canonicalize(Path::new(raw))
        .map_err(|e| format!("checkout_unresolved: git dir {raw}: {e}"))?;
    if !git_dir.is_dir() {
        return Err(format!(
            "checkout_unresolved: git dir {} is not a directory",
            git_dir.display()
        ));
    }
    Ok((worktree, git_dir))
}

/// Two physical checkouts conflict when either their canonical path or canonical `.git` dir matches (§3.4).
pub fn checkout_conflicts(a: &CheckoutKey, b: &CheckoutKey) -> bool {
    a.0 == b.0 || a.1 == b.1
}

/// Pre-computes `checkout_key` for every worktree of open tasks (call outside registry and ledger locks).
pub(crate) fn open_worktree_keys(tasks: &[Task]) -> BTreeMap<PathBuf, CheckoutKey> {
    let mut keys = BTreeMap::new();
    for t in tasks.iter().filter(|t| t.closed.is_none()) {
        for wt in &t.worktrees {
            if !keys.contains_key(wt)
                && let Ok(key) = checkout_key(wt)
            {
                keys.insert(wt.clone(), key);
            }
        }
        for seat in &t.seats {
            if seat.writes
                && let Some(wt) = &seat.worktree
                && !keys.contains_key(wt)
                && let Ok(key) = checkout_key(wt)
            {
                keys.insert(wt.clone(), key);
            }
        }
    }
    keys
}

/// Like `open_worktree_keys`, but shares one `deadline` across every git read and fails closed
/// when the budget expires instead of silently dropping unread worktree keys. Non-timeout errors
/// (e.g., deleted or non-git folders) are still skipped as in `open_worktree_keys`.
pub(crate) fn open_worktree_keys_within(
    tasks: &[Task],
    deadline: Instant,
) -> Result<BTreeMap<PathBuf, CheckoutKey>, String> {
    let mut keys = BTreeMap::new();
    for t in tasks.iter().filter(|t| t.closed.is_none()) {
        for wt in &t.worktrees {
            insert_open_worktree_key(&mut keys, wt, deadline)?;
        }
        for seat in &t.seats {
            if seat.writes
                && let Some(wt) = &seat.worktree
            {
                insert_open_worktree_key(&mut keys, wt, deadline)?;
            }
        }
    }
    Ok(keys)
}

fn insert_open_worktree_key(
    keys: &mut BTreeMap<PathBuf, CheckoutKey>,
    wt: &Path,
    deadline: Instant,
) -> Result<(), String> {
    if keys.contains_key(wt) {
        return Ok(());
    }
    match checkout_key_within(wt, deadline) {
        Ok(key) => {
            keys.insert(wt.to_path_buf(), key);
            Ok(())
        }
        Err(e) if is_checkout_timeout(&e, deadline) => Err(e),
        Err(_) => Ok(()),
    }
}

/// Enforces per-checkout writer exclusivity across all open tasks using precomputed checkout keys.
/// Read-only seats (`!seat.writes`) are never counted. `seat_keys`: every live writing session's key
/// (`Sessions::live_writer_keys`), seated or not. No file system or `git` call here: it runs under locks.
pub(crate) fn check_checkout_conflict(
    all: &[Task],
    candidate: &CheckoutKey,
    live: &dyn Fn(&str) -> bool,
    worktree_keys: &BTreeMap<PathBuf, CheckoutKey>,
    seat_keys: &BTreeMap<String, CheckoutKey>,
) -> Result<(), String> {
    // MF-2: a live writer not seated yet (between `agent start --item` and its assign, started by another lead, or
    // through another path to the same `.git`) still holds a task's checkout: one in a task's checkout is counted.
    let seated: std::collections::BTreeSet<&str> = all
        .iter()
        .filter(|t| t.closed.is_none())
        .flat_map(|t| &t.seats)
        .filter(|s| s.writes)
        .map(|s| s.session.as_str())
        .collect();
    // R2-MF-2: a session seated only as a reader (a reattached Reviewer the registry no longer knows as one) writes
    // nowhere a task gave it.
    let reading: std::collections::BTreeSet<&str> = all
        .iter()
        .filter(|t| t.closed.is_none())
        .flat_map(|t| &t.seats)
        .filter(|s| !s.writes)
        .map(|s| s.session.as_str())
        .collect();
    for (session, key) in seat_keys {
        if !seated.contains(session.as_str())
            && !reading.contains(session.as_str())
            && checkout_conflicts(candidate, key)
            && worktree_keys.values().any(|w| checkout_conflicts(key, w))
        {
            return Err(format!(
                "Refused: checkout {} already has a live writer: session {session}, in a task's checkout. \
                 {ONE_WRITER} Use a separate worktree or a read-only seat.",
                candidate.0.display()
            ));
        }
    }
    for t in all.iter().filter(|t| t.closed.is_none()) {
        for s in t.seats.iter().filter(|s| s.writes && live(&s.session)) {
            let existing = seat_keys
                .get(&s.session)
                .or_else(|| s.worktree.as_ref().and_then(|wt| worktree_keys.get(wt)));
            let conflict = match existing {
                Some(key) => checkout_conflicts(candidate, key),
                // Ledger worktree paths are stored canonical: compared as they are, never canonicalized here.
                None => s.worktree.as_ref().is_some_and(|wt| *wt == candidate.0),
            };
            if conflict {
                return Err(format!(
                    "Refused: checkout {} already has a writer on task {} ({}): {} ({}). {ONE_WRITER} \
                     Use a separate worktree or a read-only seat.",
                    candidate.0.display(),
                    t.id,
                    t.title,
                    s.name,
                    s.session
                ));
            }
        }
        // Also enforce per-item `one_writer` when `candidate` resolves to any worktree of `t`.
        if t.worktrees.iter().any(|wt| {
            worktree_keys
                .get(wt)
                .is_some_and(|k| checkout_conflicts(candidate, k))
        }) {
            one_writer(t, live)?;
        }
    }
    Ok(())
}

/// The second structural rule, next to the invariant, with no switch: one live writing seat per task, whatever
/// worktree it sits in. Read-only seats (reviewers, scouts, verifiers) are not counted. Parallel writing is parallel
/// tasks.
pub(crate) fn one_writer(t: &Task, live: &dyn Fn(&str) -> bool) -> Result<(), String> {
    match t.seats.iter().find(|s| s.writes && live(&s.session)) {
        Some(s) => Err(format!(
            "Refused: task {} ({}) already has a writer: {} ({}). {ONE_WRITER} Send it the work \
             (`nunchiro agent send`), add read-only seats (a reviewer or a scout), or split the work into a new task \
             with its own tests.",
            t.id, t.title, s.name, s.session
        )),
        None => Ok(()),
    }
}

/// The room's "Refused by Nunchiro" line at most once a minute for the same refusal in the same place (a coordinator
/// or the core's own pass may try the same start every few seconds).
pub(crate) fn refusal_due(key: &str, now: u64) -> bool {
    use std::collections::BTreeMap;
    static SAID: std::sync::Mutex<BTreeMap<String, u64>> = std::sync::Mutex::new(BTreeMap::new());
    let Ok(mut said) = SAID.lock() else {
        return true;
    };
    said.retain(|_, at| now.saturating_sub(*at) < 60_000);
    if said.contains_key(key) {
        return false;
    }
    said.insert(key.to_string(), now);
    true
}

/// A one-writer refusal (`one_writer`), however it reached the caller.
pub(crate) fn writer_refusal(e: &str) -> bool {
    e.contains(ONE_WRITER)
}
const ONE_WRITER: &str = "One writer per task.";

pub(super) fn claim(
    ctx: ops::TaskContext<'_>,
    who: &Who,
    ask: &TaskAsk,
    now: u64,
) -> Result<Vec<Task>, String> {
    let sessions = ctx
        .registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let id = ask.id.as_deref().ok_or("board item is not ready")?;
    let item = ctx.ledger.claim_board_item(
        id,
        who.place.as_deref(),
        who.session.as_deref().unwrap_or("owner"),
        now,
        &|sid| sessions.seat_now(sid).live,
    )?;
    Ok(vec![item])
}

const PLACE_BREAKER: &str = "place-starts";
const CLAIM_TTL_MS: u64 = 120_000;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Fanout {
    agent: Vec<PlannedSeat>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PlannedSeat {
    id: String,
    prompt: String,
    parent: Option<String>,
    #[serde(default)]
    after: Vec<String>,
}

impl Fanout {
    fn parse(text: &str) -> Result<Self, String> {
        let plan: Self = toml::from_str(text).map_err(|_| "invalid fanout plan")?;
        if plan.agent.is_empty() || plan.agent.len() > OPEN_MAX {
            return Err("invalid fanout plan".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for seat in &plan.agent {
            if seat.id.trim().is_empty()
                || seat.id.trim() != seat.id
                || !ids.insert(&seat.id)
                || seat.prompt.trim().is_empty()
                || seat.after.len() > AFTER_MAX
            {
                return Err("invalid fanout plan".into());
            }
            task_text(&seat.prompt, &[])?;
        }
        let mut sorted = std::collections::BTreeSet::new();
        while sorted.len() < ids.len() {
            let before = sorted.len();
            for seat in &plan.agent {
                if seat
                    .after
                    .iter()
                    .chain(seat.parent.iter())
                    .all(|id| sorted.contains(id))
                {
                    sorted.insert(seat.id.clone());
                }
            }
            if sorted.len() == before {
                return Err("fanout has a cycle or unknown dependency".into());
            }
        }
        Ok(plan)
    }
}

impl Ledger {
    /// The CLI can preview without even opening a socket. The core repeats
    /// validation for a real request before entering the write transaction.
    pub fn validate_fanout(text: &str) -> Result<(), String> {
        Fanout::parse(text).map(drop)
    }

    pub(super) fn fanout(
        &self,
        who: &Who,
        text: &str,
        preview: bool,
        now: u64,
    ) -> Result<Vec<Task>, String> {
        if !who.decides {
            return Err("only the coordinator of a place or the user may make a task".into());
        }
        let place = who
            .place
            .as_deref()
            .ok_or("name the project with --project")?;
        let plan = Fanout::parse(text)?;
        if preview {
            return Ok(vec![]);
        }
        self.change_then(
            |s| {
                if open_non_manual_count(&s.tasks) + plan.agent.len() > OPEN_MAX {
                    return Err(format!("the ledger holds at most {OPEN_MAX} open tasks"));
                }
                let ids: BTreeMap<_, _> = plan
                    .agent
                    .iter()
                    .enumerate()
                    .map(|(i, seat)| (&seat.id, format!("t{}", s.next + i as u32)))
                    .collect();
                let mut created = vec![];
                for seat in &plan.agent {
                    let (title, accept) = task_text(&seat.prompt, &[])?;
                    let after = seat.after.iter().map(|id| ids[id].clone()).collect();
                    let parent = seat.parent.as_ref().map(|id| ids[id].as_str());
                    let mut task = build_new_task(
                        ids[&seat.id].clone(),
                        place,
                        who.lead.as_deref(),
                        title,
                        accept,
                        false,
                        parent,
                        None,
                        None,
                        after,
                        &who.name,
                        now,
                    )?;
                    self.stamp_skills(&mut task);
                    created.push(task.id.clone());
                    s.tasks.push(task);
                    s.next += 1;
                }
                Ok((created, true))
            },
            |s, ids| ids.iter().map(|id| task_by_id(s, id)).collect(),
        )
    }
}

/// Preflight only. Charging this check would count the same launch several
/// times and spend budget on plans that never reach spawn.
pub(crate) fn under_limit(
    all: &[Task],
    place: &Path,
    _live: &dyn Fn(&str) -> bool,
    _lead_seat: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    if let Some(task) = all.iter().find(|t| {
        t.place == place
            && t.closed.is_none()
            && t.watch.breaker_open
            && t.watch.breaker_roots.contains_key(PLACE_BREAKER)
    }) {
        return Err(format!(
            "start_breaker_open: staffing paused for this place; resume task {} as owner",
            task.id
        ));
    }
    Ok(())
}

impl Ledger {
    /// Serialized with task mutations, across every place in this core. Keep
    /// recent timestamps even if their session rows have already been closed.
    pub(crate) fn admit_place_start(
        &self,
        place: &Path,
        depth_ok: bool,
        now: u64,
    ) -> Result<(), String> {
        use defaults::{RATE_LIMIT_STARTS, RATE_LIMIT_WINDOW_MS};
        let file = self.file.with_file_name("place-starts.json");
        let refused = self.change(|s| {
            under_limit(&s.tasks, place, &|_| false, &|_| None)?;
            let mut windows: BTreeMap<PathBuf, Vec<u64>> = match store::open_regular(&file) {
                Ok(f) => serde_json::from_slice(
                    &store::read_capped(f, FILE_MAX).map_err(|e| e.to_string())?,
                )
                .map_err(|e| e.to_string())?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
                Err(e) => return Err(e.to_string()),
            };
            windows.retain(|_, starts| {
                starts.retain(|at| now.saturating_sub(*at) < RATE_LIMIT_WINDOW_MS);
                !starts.is_empty()
            });
            let starts = windows.entry(place.into()).or_default();
            if depth_ok && starts.len() < RATE_LIMIT_STARTS {
                starts.push(now);
                store::write_capped(
                    &file,
                    &serde_json::to_vec(&windows).map_err(|e| e.to_string())?,
                    FILE_MAX,
                )?;
                return Ok((false, false));
            }
            // One existing task carries the place breaker. A single owner
            // resume clears it without touching unrelated failure streaks.
            let mut changed = false;
            if let Some(task) = s
                .tasks
                .iter_mut()
                .find(|t| t.place == place && t.closed.is_none())
            {
                task.watch
                    .breaker_roots
                    .insert(PLACE_BREAKER.into(), breaker::BREAKER_STRIKES);
                task.watch.breaker = task.watch.breaker.max(breaker::BREAKER_STRIKES);
                task.watch.breaker_open = true;
                changed = true;
            }
            Ok((true, changed))
        })?;
        if !refused {
            return Ok(());
        }
        crate::events::tasks(place);
        if !depth_ok {
            return Err(
                "start_breaker_open: only the place coordinator or core may staff, up to depth 2"
                    .into(),
            );
        }
        Err("start_breaker_open: this place reached 24 starts in 10 minutes".into())
    }

    /// Check the lease and record the authenticated actor in one ledger write.
    pub(super) fn claim_board_item(
        &self,
        id: &str,
        place: Option<&Path>,
        actor: &str,
        now: u64,
        live: &dyn Fn(&str) -> bool,
    ) -> Result<Task, String> {
        self.change_then(
            |s| {
                let index = s
                    .tasks
                    .iter()
                    .position(|t| {
                        t.id == id && place.is_none_or(|p| t.place == p) && t.closed.is_none()
                    })
                    .ok_or_else(|| format!("no open task {id}"))?;
                let task = &s.tasks[index];
                if task.seats.iter().any(|s| live(&s.session))
                    || task.wait.is_some()
                    || task.ask.is_some()
                    || task.watch.breaker_open
                    || !blockers(task, &s.tasks).is_empty()
                {
                    return Err("board item is not ready".into());
                }
                if task
                    .history
                    .iter()
                    .rev()
                    .find(|e| e.kind == "claim")
                    .is_some_and(|e| now.saturating_sub(e.at) < CLAIM_TTL_MS)
                {
                    return Err("board item already claimed; retry after the lease expires".into());
                }
                let task = &mut s.tasks[index];
                task.history.retain(|e| e.kind != "claim");
                task.history.push(ItemEvent {
                    at: now,
                    kind: "claim".into(),
                    note: actor.into(),
                });
                task.updated = now;
                Ok(((), true))
            },
            |s, ()| task_by_id(s, id),
        )
    }
}

impl Ledger {
    /// Every seat the runs in `prior` held was read-only (a resumed reviewer stays one: `Sessions::spawn` puts its
    /// read-only args back). False when they held none.
    pub fn seats_read_only(&self, prior: &[String]) -> bool {
        let all = self.list().unwrap_or_default();
        let held: Vec<&Seat> = all
            .iter()
            .flat_map(|t| &t.seats)
            .filter(|s| prior.contains(&s.session))
            .collect();
        !held.is_empty() && held.iter().all(|s| !s.writes)
    }

    /// K4 per-checkout and per-item writer check, computing all `checkout_key` values outside the
    /// ledger lock (§3.4). Fails closed with `checkout_unresolved` if `path`'s checkout key cannot be
    /// computed. Read-only seats are never counted.
    pub fn writer_free_checkout(
        &self,
        path: &Path,
        live: impl Fn(&str) -> bool,
        seat_keys: &BTreeMap<String, CheckoutKey>,
    ) -> Result<CheckoutKey, String> {
        let candidate = checkout_key(path)?;
        let all = self.list()?;
        let keys = open_worktree_keys(&all);
        check_checkout_conflict(&all, &candidate, &live, &keys, seat_keys)?;
        for t in all.iter().filter(|t| t.closed.is_none()) {
            let same_task = t.worktrees.iter().any(|w| {
                w == path
                    || keys
                        .get(w)
                        .is_some_and(|k| checkout_conflicts(&candidate, k))
            });
            if same_task {
                let waits = blockers(t, &all);
                if !waits.is_empty() {
                    return Err(not_started(t, &waits));
                }
                one_writer(t, &live)?;
            }
        }
        Ok(candidate)
    }

    /// One writer per task across a resume: refused when a run in `prior` holds a writing seat on an open task that has
    /// another live writer (the resumed run would take that seat back, `reseat`). A resume whose own launch is not
    /// read-only (`read_only` false) writes whatever its seat was: every seat of `prior` counts as a writer then.
    pub fn resume_free(
        &self,
        prior: &[String],
        live: &dyn Fn(&str) -> bool,
        read_only: bool,
    ) -> Result<(), String> {
        let other = |s: &str| !prior.iter().any(|p| p == s) && live(s);
        for t in self.list()?.iter().filter(|t| t.closed.is_none()) {
            if t.seats
                .iter()
                .any(|s| (s.writes || !read_only) && prior.contains(&s.session))
            {
                one_writer(t, &other)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod scale_tests {
    use super::*;

    pub(in crate::ledger) fn fixture() -> (PathBuf, Ledger) {
        let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(store::new_id().unwrap());
        std::fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        let ledger = Ledger::open(&home);
        (home, ledger)
    }

    #[test]
    fn fanout_validates_dag_atomically_and_preview_starts_nothing() {
        let (home, ledger) = fixture();
        let who = Who {
            place: Some(home),
            lead: None,
            decides: true,
            session: None,
            name: "owner".into(),
        };
        let submit = |text: &str, preview: bool| ledger.fanout(&who, text, preview, 1);
        let plan =
            "[[agent]]\nid='a'\nprompt='Build'\n[[agent]]\nid='b'\nprompt='Test'\nafter=['a']";
        let cycle = plan.replace("prompt='Build'", "prompt='Build'\nafter=['b']");
        assert!(submit(&cycle, false).is_err());
        assert!(ledger.list().unwrap().is_empty());
        submit(plan, true).unwrap();
        assert!(ledger.list().unwrap().is_empty());
        submit(plan, false).unwrap();
        let tasks = ledger.list().unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[1].after, [tasks[0].id.clone()]);
    }

    #[test]
    fn board_claim_prevents_double_claim_and_expires_after_120s() {
        let (home, ledger) = fixture();
        let (task, _) = ledger.make(&home, None, "pull", &[], false, 1).unwrap();
        let claim = |now: u64| ledger.claim_board_item(&task.id, Some(&home), "a", now, &|_| false);
        claim(100).unwrap();
        assert!(claim(120099).is_err());
        claim(120100).unwrap();
    }
}
