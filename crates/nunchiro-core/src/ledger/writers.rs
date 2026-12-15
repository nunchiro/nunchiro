//! One writer per task and per physical checkout (K4, §3.4), plus the hidden safety limit
//! of live seats in a place.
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

/// The live seats of `place` against the safety limit (`ledger::SAFETY_LIMIT`): the seats of every task
/// there, open or closed, and the tasks' leads, each once.
pub(crate) fn live_seats(
    all: &[Task],
    place: &Path,
    live: &dyn Fn(&str) -> bool,
    lead_seat: &dyn Fn(&str) -> Option<String>,
) -> usize {
    let here = || all.iter().filter(|t| t.place == place);
    here()
        .flat_map(|t| t.seats.iter().map(|s| s.session.clone()))
        .chain(here().filter_map(|t| lead_seat(t.lead.as_deref()?)))
        .filter(|s| live(s))
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

/// A one-writer refusal (`one_writer`), however it reached the caller.
pub(crate) fn writer_refusal(e: &str) -> bool {
    e.contains(ONE_WRITER)
}
const ONE_WRITER: &str = "One writer per task.";

const LIMIT_WORDS: &str = "live task seats, its safety limit against runaway loops";

/// The hidden safety limit (`SAFETY_LIMIT`): refused while `place` already has that many live task seats (its tasks'
/// seats and leads; a session started outside every task is not counted).
pub(crate) fn under_limit(
    all: &[Task],
    place: &Path,
    live: &dyn Fn(&str) -> bool,
    lead_seat: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    if live_seats(all, place, live, lead_seat) >= SAFETY_LIMIT {
        return Err(format!(
            "Refused: this place already has {SAFETY_LIMIT} {LIMIT_WORDS}. Wait for a seat to end, or close one you \
             no longer need."
        ));
    }
    Ok(())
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
