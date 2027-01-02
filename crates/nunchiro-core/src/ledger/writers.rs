//! Writer exclusion, place start budgets and atomic work item admission.
use super::work::{Named, Work};
use super::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

impl Who {
    /// Task staffing has a stricter depth limit than a plain child start.
    pub(crate) fn check_staffing(&self, depth: u8) -> Result<(), String> {
        if !self.decides || depth >= 2 {
            return Err("only the place coordinator or core may staff, up to depth 2".into());
        }
        Ok(())
    }
}

/// `task staff`: the seat the caller asked for, on the role's own agent.
pub(super) fn staff_asked(
    ctx: TaskContext<'_>,
    task: &Task,
    ask: &TaskAsk,
    by: Option<&str>,
) -> crate::api::Response {
    if ask.operation == "explain" {
        return Ok(crate::api::Reply::StaffExplanation {
            explanation: crate::sessions::launch_plan::explain(
                ctx.registry,
                ctx.home,
                task,
                &ask.text,
                by,
            )?,
        });
    }
    task.check_claim(by, None, crate::queue::now_ms())?;
    if by.is_some() {
        ctx.ledger.check_place_start(&task.place)?;
    }
    let item = ask.item.as_ref();
    let key = (item.and_then(|i| i.request_id.as_deref())).unwrap_or_default();
    let purpose = match item.and_then(|i| i.seat.as_ref()) {
        Some(own) => StaffFor::Own(by, key, own),
        None => StaffFor::Keyed(by, key),
    };
    staff_plan(
        ctx.registry,
        ctx.home,
        task,
        &ask.text,
        ask.path.clone(),
        ask.level,
        ask.effort.clone(),
        ask.account.clone(),
        None,
        purpose,
    )
}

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

/// Like `checkout_key`, but its git read may take all that is left until the shared `deadline`; past it, it fails
/// closed with a timeout error. No lower limit of its own: a read that times out refuses the whole start, so stopping
/// it sooner saves nothing for the reads after it.
pub(crate) fn checkout_key_within(path: &Path, deadline: Instant) -> Result<CheckoutKey, String> {
    let left = remaining_checkout_budget(deadline)?;
    checkout_key_with_timeout(path, left, Some(deadline))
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

pub(super) struct AssignOnce<'a> {
    pub(super) editor: Option<(&'a crate::sessions::Sessions, &'a Who)>,
    pub(super) id: &'a str,
    pub(super) session: &'a str,
    pub(super) label: &'a str,
    pub(super) role: String,
    pub(super) writes: bool,
    pub(super) verdict: Option<bool>,
    pub(super) cwd: Option<&'a Path>,
    pub(super) worktree: Option<&'a Path>,
    pub(super) proof: Option<&'a close::Departure>,
    pub(super) now: u64,
    pub(super) known: Option<(Option<String>, String)>,
    pub(super) kind: Option<crate::api::AgentKind>,
    pub(super) stamp: super::item_ops::SeatStamp,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn assign_seat(
    ctx: ops::TaskContext<'_>,
    who: &Who,
    id: &str,
    session: &str,
    [label, named]: [&str; 2],
    (cwd, worktree): (Option<&Path>, Option<&Path>),
    writes: bool,
    stamp: super::item_ops::SeatStamp,
    now: u64,
) -> Result<(Task, String), String> {
    // Off-lock git probe for any closed mergeable task losing `worktree`, as in `Ledger::attach`.
    let proof = worktree
        .filter(|_| stamp.attach_worktree)
        .map(|wt| close::departure(ctx.ledger, wt, None))
        .transpose()?
        .flatten();
    // The running seats, and the bot and model family the core knows the session as (what the track record
    // counts), read in one lock. One writer per task, worktree ownership, seat, attachment, and metadata
    // stamp all commit in one ledger write under one lock. Claims hold the registry through that write.
    let mut sessions = ctx
        .registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let task = ctx
        .ledger
        .list()?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no open task {id}"))?;
    task.check_claim(
        who.session.as_deref(),
        Some(session),
        crate::queue::now_ms(),
    )?;
    let (running, known) = super::record::seat_facts(&sessions, &task, session);
    let live = |s: &str| running.contains(s);
    let home = sessions.home();
    let mut roles = crate::roles::Roles::open(home).list()?.into_iter();
    let named = named.to_lowercase();
    let explicit =
        roles.find(|r| r.name.to_lowercase() == named && !r.coordinates && r.writes == writes);
    let (role_slug, verdict) = match &explicit {
        Some(r) => (r.name.to_lowercase(), (!writes).then_some(r.verdict)),
        None => match crate::roles::role_of(home, label).filter(|r| r.writes == writes) {
            Some(r) => (r.name.to_lowercase(), (!writes).then_some(r.verdict)),
            None => (
                if writes { "builder" } else { "reader" }.into(),
                (!writes).then_some(false),
            ),
        },
    };
    let kind = sessions.session_of(session).ok().map(|s| s.kind);
    let task = assign_seat_once(
        ctx.ledger,
        AssignOnce {
            editor: Some((&sessions, who)),
            id: &task.id,
            session,
            label,
            role: role_slug,
            writes,
            verdict,
            cwd,
            worktree,
            proof: proof.as_ref(),
            now,
            known,
            kind,
            stamp,
        },
        &live,
    )?;
    let role = explicit.map_or_else(|| task.role_of(session).to_string(), |r| r.name);
    Ok((task, role))
}

fn assign_seat_once(
    ledger: &Ledger,
    input: AssignOnce<'_>,
    live: &dyn Fn(&str) -> bool,
) -> Result<Task, String> {
    let id = input.id;
    ledger.change_then(
        |s| assign_locked(ledger, s, input, live).map(|changed| ((), changed)),
        |s, ()| task_by_id(s, id),
    )
}

/// Closed tasks contribute only worktree evidence. Open tasks also carry review requests and fixes.
pub(super) fn inherit_worktree_evidence(target: &mut Task, tasks: &[Task], path: &Path, now: u64) {
    let mut evidence = target.clone();
    for t in tasks.iter().filter(|t| {
        t.closed.is_some()
            && has_review_evidence(t)
            && t.worktrees
                .iter()
                .any(|w| w == path || next::same_canonical(w, path))
    }) {
        review::inherit(&mut evidence, t, now);
    }
    target.protected_seen = evidence.protected_seen;
    target.proof_lines = evidence.proof_lines;
    target.auto_risk = evidence.auto_risk;
    for t in tasks
        .iter()
        .filter(|t| t.closed.is_none() && t.worktrees.iter().any(|w| w == path))
    {
        review::inherit(target, t, now);
    }
}

/// Apply manual and ready assignments inside the caller's single ledger transaction.
pub(super) fn assign_locked(
    ledger: &Ledger,
    s: &mut Stored,
    input: AssignOnce<'_>,
    live: &dyn Fn(&str) -> bool,
) -> Result<bool, String> {
    let (id, session, worktree, proof, now) = (
        input.id,
        input.session,
        input.worktree,
        input.proof,
        input.now,
    );
    let attach_wt = input.stamp.attach_worktree;
    let (pos, already) = check_assign_target(&s.tasks, &input, live)?;
    let mut changed = match (input.editor, input.stamp.lines.as_ref()) {
        (Some((sessions, who)), lines) => {
            card::write_lines_locked(sessions, who, lines, &mut s.tasks[pos])?
        }
        (None, Some(_)) => return Err(card::ELSEWHERE.into()),
        (None, None) => false,
    };
    if let Some(wt) =
        worktree.filter(|wt| attach_wt && !s.tasks[pos].worktrees.iter().any(|w| w == *wt))
    {
        let mut target = s.tasks[pos].clone();
        inherit_worktree_evidence(&mut target, &s.tasks, wt, now);
        for t in s
            .tasks
            .iter_mut()
            .filter(|t| t.closed.is_some() && close::mergeable(t))
        {
            if t.worktrees.iter().any(|w| w == wt) {
                t.worktrees.retain(|w| w != wt);
                close::depart(t, wt, proof);
            }
        }
        target.worktrees.push(wt.to_path_buf());
        target.review = None;
        s.tasks[pos] = target;
        changed = true;
    }
    for t in s
        .tasks
        .iter_mut()
        .filter(|t| t.closed.is_none() && t.id != id)
    {
        let before = t.seats.len();
        t.seats.retain(|seat| seat.session != session);
        changed |= t.seats.len() != before;
    }
    let t = &mut s.tasks[pos];
    if !already {
        write_new_seat(ledger, t, input, live);
        changed = true;
    } else if let Some(seat) = t.seats.iter_mut().find(|seat| seat.session == session) {
        changed |= stamp_existing_seat(seat, input);
    }
    if changed {
        t.updated = now;
    }
    Ok(changed)
}

fn check_assign_target(
    tasks: &[Task],
    input: &AssignOnce<'_>,
    live: &dyn Fn(&str) -> bool,
) -> Result<(usize, bool), String> {
    if let Some(other) = tasks.iter().find(|o| {
        o.closed.is_none()
            && o.id != input.id
            && o.worktrees.iter().any(|w| {
                input.cwd.is_some_and(|c| w == c) || input.worktree.is_some_and(|wt| w == wt)
            })
    }) {
        return Err(format!(
            "this worktree belongs to open task {} ({})",
            other.id, other.title
        ));
    }
    let pos = tasks
        .iter()
        .position(|t| t.id == input.id && t.closed.is_none())
        .ok_or_else(|| format!("no open task {}", input.id))?;
    let already = tasks[pos]
        .seats
        .iter()
        .any(|seat| seat.session == input.session);
    if !already {
        if input.writes {
            one_writer(&tasks[pos], live)?;
        }
        if tasks[pos].seats.len() >= SEATS_KEPT
            && !tasks[pos].seats.iter().any(|seat| !live(&seat.session))
        {
            return Err(format!(
                "task {} already has {SEATS_KEPT} running seats",
                input.id
            ));
        }
    }
    Ok((pos, already))
}

fn write_new_seat(
    ledger: &Ledger,
    task: &mut Task,
    input: AssignOnce<'_>,
    live: &dyn Fn(&str) -> bool,
) {
    if task.seats.len() >= SEATS_KEPT
        && let Some(at) = task.seats.iter().position(|seat| !live(&seat.session))
    {
        task.seats.remove(at);
    }
    let session = input.session;
    task.ready = None;
    task.seats.push(Seat {
        session: session.into(),
        name: input.label.into(),
        role: input.role,
        writes: input.writes,
        briefed: false,
        worktree: input.worktree.map(Into::into),
        at: input.now,
        bot: input.known.as_ref().and_then(|k| k.0.clone()),
        family: input.known.map(|k| k.1),
        kind: input.kind,
        follows: input.stamp.follows,
        brief_delivery: None,
        briefed_by: Some(input.stamp.briefed_by),
        keep_open: input.stamp.keep_open,
        caps: None,
        route: None,
        verdict: if input.writes { None } else { input.verdict },
    });
    ledger.stamp_skills(task);
    if let Some(old) = task.staff_receipt.take()
        && let Some(r) = task.staffing.iter_mut().find(|r| r.receipt == old)
    {
        r.assigned = true;
        r.session = Some(session.into());
    }
}

fn stamp_existing_seat(seat: &mut Seat, input: AssignOnce<'_>) -> bool {
    let mut changed = false;
    if let Some(f) = &input.stamp.follows
        && seat.follows.is_none()
    {
        seat.follows = Some(f.clone());
        changed = true;
    }
    if input.stamp.keep_open && !seat.keep_open {
        seat.keep_open = true;
        changed = true;
    }
    if seat.briefed_by.is_none() {
        seat.briefed_by = Some(input.stamp.briefed_by);
        changed = true;
    }
    if seat.worktree.is_none()
        && let Some(wt) = input.worktree
    {
        seat.worktree = Some(wt.to_path_buf());
        changed = true;
    }
    if seat.kind.is_none() && input.kind.is_some() {
        seat.kind = input.kind;
        changed = true;
    }
    changed
}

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
    // A core-briefed review seat is launched read-only too.
    if (who.session.as_deref()).is_some_and(|sid| sessions.launched_read_only(sid)) {
        return Err("read-only sessions cannot claim board items".into());
    }
    let item = ctx.ledger.claim_board_item(
        id,
        who.place.as_deref(),
        who.session.as_deref(),
        now,
        &|sid| sessions.seat_now(sid).live,
    )?;
    Ok(vec![item])
}

const PLACE_BREAKER: &str = "place-starts";
fn already_claimed<T>() -> Result<T, String> {
    Err("board item already claimed; retry after the lease expires".into())
}

impl Task {
    pub(super) fn active_claim(&self, now: u64) -> Option<&str> {
        self.history
            .iter()
            .rev()
            .find(|e| e.kind == "claim")
            .filter(|e| now.saturating_sub(e.at) < CLAIM_TTL_MS)
            .map(|e| e.note.as_str())
    }

    pub fn check_claim(
        &self,
        caller: Option<&str>,
        assignee: Option<&str>,
        now: u64,
    ) -> Result<(), String> {
        if let (Some(actor), Some(holder)) = (caller, self.active_claim(now))
            && holder != actor
            && Some(holder) != assignee
        {
            return already_claimed();
        }
        Ok(())
    }
}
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
    work: Option<String>,
}

impl Fanout {
    fn parse(text: &str) -> Result<Self, String> {
        let mut plan: Self = toml::from_str(text).map_err(|_| "invalid fanout plan")?;
        if plan.agent.is_empty() || plan.agent.len() > OPEN_MAX {
            return Err("invalid fanout plan".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for seat in &mut plan.agent {
            let mut seen = std::collections::BTreeSet::new();
            seat.after.retain(|id| seen.insert(id.clone()));
            if seat.id.trim().is_empty()
                || seat.id.trim() != seat.id
                || !ids.insert(seat.id.clone())
                || seat.prompt.trim().is_empty()
                || seat.after.len() > AFTER_MAX
            {
                return Err("invalid fanout plan".into());
            }
            task_text(&seat.prompt, &[])?;
            if let Some(word) = seat.work.as_deref().filter(|word| !word.is_empty()) {
                work::check(word).map_err(|e| seat.refusal(e))?;
            }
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

    fn work(&self, seat: &PlannedSeat, asked: Named) -> Result<Option<Work>, String> {
        let parent = (self.agent.iter()).find(|other| Some(&other.id) == seat.parent.as_ref());
        let above = match parent {
            Some(parent) => self.work(parent, asked)?,
            None => None,
        };
        let named = Named {
            word: seat.work.as_deref().or(asked.word),
            ..asked
        };
        named.for_new(above.as_ref()).map_err(|e| seat.refusal(e))
    }
}

impl PlannedSeat {
    fn refusal(&self, why: String) -> String {
        format!("agent \"{}\": {why}", self.id)
    }
}

impl Ledger {
    pub fn fanout_parallelism(n: usize) -> Result<usize, String> {
        if !(1..=32).contains(&n) {
            return Err("--max-parallel must be between 1 and 32".into());
        }
        Ok(n)
    }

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
        asked: Named,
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
        let kinds = (plan.agent.iter())
            .map(|seat| plan.work(seat, asked))
            .collect::<Result<Vec<_>, _>>()?;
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
                for (seat, work) in plan.agent.iter().zip(kinds) {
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
                    task.work = work;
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

/// Compatibility check for older ledgers with a task-backed latch. New
/// starts check and update the independent place state only at admission.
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

fn state_error<T>() -> Result<T, String> {
    Err(
        "start_state_unavailable: cannot read or save place starts; reset the breaker as owner"
            .into(),
    )
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct PlaceStarts {
    starts: Vec<u64>,
    breaker_open: bool,
}
type Windows = BTreeMap<PathBuf, PlaceStarts>;

impl Ledger {
    // The caller holds CHANGE. Old files contain just the timestamp arrays.
    fn start_windows(&self) -> Result<Windows, String> {
        let path = self.file.with_file_name("place-starts.json");
        let file = match store::open_regular(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Windows::new()),
            Err(_) => return state_error(),
        };
        let bytes = store::read_capped(file, FILE_MAX).or_else(|_| state_error())?;
        serde_json::from_slice(&bytes).or_else(|_| {
            let old: BTreeMap<PathBuf, Vec<u64>> =
                serde_json::from_slice(&bytes).or_else(|_| state_error())?;
            Ok(old
                .into_iter()
                .map(|(p, starts)| {
                    (
                        p,
                        PlaceStarts {
                            starts,
                            breaker_open: false,
                        },
                    )
                })
                .collect())
        })
    }

    fn save_start_windows(&self, windows: &Windows) -> Result<(), String> {
        let bytes = serde_json::to_vec(windows).or_else(|_| state_error())?;
        store::write_capped(
            &self.file.with_file_name("place-starts.json"),
            &bytes,
            FILE_MAX,
        )
        .or_else(|_| state_error())
    }

    pub(super) fn check_place_start(&self, place: &Path) -> Result<(), String> {
        if self
            .start_windows()?
            .get(place)
            .is_some_and(|w| w.breaker_open)
        {
            return Err(
                "start_breaker_open: staffing paused for this place; resume as owner".into(),
            );
        }
        Ok(())
    }

    /// Explicit owner recovery also works in a place without tasks.
    pub fn reset_place_breaker(&self, place: &Path) -> Result<bool, String> {
        let _lock = CHANGE.lock().map_err(|_| "ledger unavailable")?;
        self.clear_place_starts(place, true)
    }

    pub(crate) fn resume_place_staffing(&self, place: &Path) -> Result<bool, String> {
        let _lock = CHANGE.lock().map_err(|_| "ledger unavailable")?;
        self.clear_place_starts(place, false)
    }

    pub(super) fn clear_place_starts(&self, place: &Path, explicit: bool) -> Result<bool, String> {
        let windows = match self.start_windows() {
            Ok(mut windows) => {
                if !windows
                    .get(place)
                    .is_some_and(|w| explicit || w.breaker_open)
                {
                    return Ok(false);
                }
                windows.remove(place);
                windows
            }
            // A normal tab open cannot tell which place was paused in a damaged file.
            Err(_) if explicit => Windows::new(),
            Err(e) => return Err(e),
        };
        self.save_start_windows(&windows)?;
        Ok(true)
    }

    /// Serialized with task changes, including owner reset. Failed authorization
    /// never reaches the rate window. Expiry prunes timestamps, never a latch.
    pub(crate) fn admit_place_start(
        &self,
        place: &Path,
        depth_ok: bool,
        now: u64,
    ) -> Result<(), String> {
        use defaults::{RATE_LIMIT_STARTS, RATE_LIMIT_WINDOW_MS};
        if !depth_ok {
            return Err("only the place coordinator or core may staff, up to depth 2".into());
        }
        let tripped = {
            let _lock = CHANGE.lock().map_err(|_| "ledger unavailable")?;
            let mut windows = self.start_windows()?;
            windows.retain(|_, w| {
                w.starts
                    .retain(|at| now.saturating_sub(*at) < RATE_LIMIT_WINDOW_MS);
                w.breaker_open || !w.starts.is_empty()
            });
            let window = windows.entry(place.into()).or_default();
            if window.breaker_open {
                return Err(
                    "start_breaker_open: staffing paused for this place; resume as owner".into(),
                );
            }
            let full = window.starts.len() >= RATE_LIMIT_STARTS;
            if full {
                window.breaker_open = true;
            } else {
                window.starts.push(now);
            }
            self.save_start_windows(&windows)?;
            full
        };
        if tripped {
            crate::events::tasks(place);
            return Err("start_breaker_open: this place reached 24 starts in 10 minutes".into());
        }
        Ok(())
    }

    /// Check the lease and record the authenticated actor in one ledger write.
    pub(super) fn claim_board_item(
        &self,
        id: &str,
        place: Option<&Path>,
        actor: Option<&str>,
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
                if actor.is_some() {
                    self.check_place_start(&task.place)?;
                    if task.custody.holder == CustodyHolder::Owner {
                        return Err("only the owner can claim this board item".into());
                    }
                }
                if task.seats.iter().any(|s| live(&s.session))
                    || task.wait.is_some()
                    || task.ask.is_some()
                    || task.watch.breaker_open
                    || !blockers(task, &s.tasks).is_empty()
                {
                    return Err("board item is not ready".into());
                }
                if task.active_claim(now).is_some() {
                    return already_claimed();
                }
                let task = &mut s.tasks[index];
                task.history.retain(|e| e.kind != "claim");
                task.history.push(ItemEvent {
                    at: now,
                    kind: "claim".into(),
                    note: actor.unwrap_or("owner").into(),
                });
                let excess = task.history.len().saturating_sub(close::HISTORY_MAX);
                task.history.drain(..excess);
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
    pub fn seats_read_only(&self, prior: &[String]) -> Result<bool, String> {
        if prior.is_empty() {
            return Ok(false);
        }
        let all = self.list()?;
        let held: Vec<&Seat> = all
            .iter()
            .flat_map(|t| &t.seats)
            .filter(|s| prior.contains(&s.session))
            .collect();
        Ok(!held.is_empty() && held.iter().all(|s| !s.writes))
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
pub(super) mod scale_tests;
