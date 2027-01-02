//! Fail-closed close guard (K9, §3.5), `task prove`, PR-reopened history/wake handling, and
//! board-close guarding.
use super::links::{Worker, WorkerState, blocking_workers};
use super::ops::{Ask as TaskAsk, Diff, Who};
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Maximum lifecycle history entries kept on a Work Item.
pub(super) const HISTORY_MAX: usize = 50;
/// Bounded git timeout for close-guard unmerged/dirty probes (computed off-lock).
const GIT_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// `settings.json` feature key for K9 close-guard enforcement (§5.1, §7 Decision 5).
pub const CLOSE_GUARD_FEATURE: &str = "orch.close_guard";

/// Only an explicit warn setting opts out of enforcement.
pub fn close_guard_enforced(
    features: &std::collections::BTreeMap<String, serde_json::Value>,
) -> bool {
    features.get(CLOSE_GUARD_FEATURE).and_then(|v| v.as_str()) != Some("warn")
}

/// One open-work blocker checked by the fail-closed close guard (K9, §3.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenWork {
    Worker {
        root: String,
        state: WorkerState,
    },
    Pr {
        number: u32,
        seen: PrSeen,
    },
    Wait,
    Ask,
    Child {
        id: String,
    },
    Unmerged {
        worktree: PathBuf,
        ahead: u32,
        dirty: bool,
    },
    Moved {
        worktree: PathBuf,
        tip: Option<String>,
        more: bool,
    },
    Breaker,
}

/// Unmerged/dirty state of one worktree, measured off-lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmergedWorktree {
    pub worktree: PathBuf,
    pub ahead: u32,
    pub dirty: bool,
}

/// External facts supplied to `open_work` (§3.5).
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Collapsed worker lineages for the item (`links::workers`).
    pub workers: Vec<Worker>,
    /// Open child item ids whose `parent == Some(task.id)` and `closed.is_none()`.
    pub open_children: Vec<String>,
    /// Freshly refreshed PR states keyed by `(repo, number)`. Missing entries preserve `link.seen`.
    pub pr_states: BTreeMap<(String, u32), PrSeen>,
    /// Unmerged/dirty worktree facts computed outside the ledger lock.
    pub unmerged: Vec<UnmergedWorktree>,
    /// Set for `task drop` so `Unmerged` is excluded (worktree kept; §3.5).
    pub ignore_unmerged: bool,
}

/// Pure close-guard check returning every open-work blocker on `task` given `facts` (K9, §3.5).
pub fn open_work(task: &Task, facts: &Facts) -> Vec<OpenWork> {
    let mut out = Vec::new();
    for worker in &facts.workers {
        if worker.state.is_live() {
            out.push(OpenWork::Worker {
                // Keep the wire field name, but identify the seat the user can stop.
                root: worker.current.clone(),
                state: worker.state,
            });
        }
    }
    for link in &task.links {
        if let Link::Pr {
            repo, number, seen, ..
        } = link
        {
            let effective = facts
                .pr_states
                .get(&(repo.clone(), *number))
                .copied()
                .unwrap_or(*seen);
            if matches!(effective, PrSeen::Open | PrSeen::Draft | PrSeen::Unknown) {
                out.push(OpenWork::Pr {
                    number: *number,
                    seen: effective,
                });
            }
        }
    }
    if task.wait.is_some() {
        out.push(OpenWork::Wait);
    }
    if task.ask.is_some() {
        out.push(OpenWork::Ask);
    }
    for child in &facts.open_children {
        out.push(OpenWork::Child { id: child.clone() });
    }
    if !facts.ignore_unmerged {
        out.extend(task.departure.clone());
        for wt in &facts.unmerged {
            if wt.ahead > 0 || wt.dirty {
                out.push(OpenWork::Unmerged {
                    worktree: wt.worktree.clone(),
                    ahead: wt.ahead,
                    dirty: wt.dirty,
                });
            }
        }
    }
    if task.watch.breaker_open {
        out.push(OpenWork::Breaker);
    }
    out
}

/// Only the synchronous board write on this request's thread may consume these
/// off-lock probes. The normal board handler still takes the pre-close Undo snapshot.
struct BoardProbes {
    id: String,
    seq: u64,
    place: PathBuf,
    departure: Option<OpenWork>,
    settled: bool,
    facts: Facts,
}

thread_local! {
    static BOARD_PROBES: std::cell::Cell<Option<BoardProbes>> = const { std::cell::Cell::new(None) };
}

pub(crate) struct BoardProbeScope(Option<BoardProbes>);

impl Drop for BoardProbeScope {
    fn drop(&mut self) {
        BOARD_PROBES.set(self.0.take());
    }
}

pub(crate) fn moved_item(request: &crate::api::Request) -> Option<&String> {
    use crate::api::{BoardReq, Request};
    match request {
        Request::Board(
            BoardReq::BoardMove {
                source: crate::board::Source::Item,
                id,
                ..
            }
            | BoardReq::BoardDone { id, .. },
        ) => Some(id),
        _ => None,
    }
}

pub(crate) fn prepare_owner_board_close(
    home: &Path,
    request: &crate::api::Request,
) -> Result<BoardProbeScope, String> {
    let mut probes = None;
    if let Some(id) = moved_item(request)
        && let Some(task) = Ledger::open(home)
            .list()?
            .into_iter()
            .find(|t| t.id == *id && t.is_code_item())
    {
        let links = pr_targets(&task.links);
        let mut facts = Facts {
            unmerged: compute_unmerged(&task),
            ..Default::default()
        };
        if !links.is_empty() {
            facts.pr_states = crate::pr_live::refresh_prs_for_close(&links);
        }
        probes = Some(BoardProbes {
            settled: departure_landed(&task),
            id: task.id,
            seq: task.seq,
            place: task.place,
            departure: task.departure,
            facts,
        });
    }
    Ok(BoardProbeScope(BOARD_PROBES.replace(probes)))
}

/// One look at a time: ten moves to Done start no ten lookups.
pub(crate) static LOOK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What the proof stands on, read once: the project's HEAD, then each folder's HEAD and recorded branch. `None` when a
/// folder has unsaved work or one of these cannot be read.
fn ground(task: &Task, records: &[crate::api::Worktree]) -> Option<Vec<String>> {
    use crate::worktree_clean::commit;
    let mut out = vec![project_head(&task.place).unwrap_or_default()];
    for w in records {
        if !w.path.join(".git").exists() || crate::auto_pull::dirty_at(&w.path) != Ok(false) {
            return None;
        }
        out.push(commit(&w.path, "HEAD")?);
        if !w.branch.is_empty() {
            out.push(commit(&w.project, &format!("refs/heads/{}", w.branch))?);
        }
    }
    Some(out)
}

/// A look at a done task that found its folders and branches merged; `save` judges the rest.
pub(crate) struct Looked {
    pub snap: CloseSnapshot,
    pr_states: BTreeMap<(String, u32), PrSeen>,
}

/// `None` when the task has no mark of open work, or when one of its folders lacks the proof.
pub(crate) fn look(
    ledger: &Ledger,
    id: &str,
    refresh_prs: PrRefreshHook<'_>,
    seat_states: SeatStateHook<'_>,
    record: &dyn Fn(&Path) -> Option<crate::api::Worktree>,
) -> Result<Option<Looked>, String> {
    let mut snap = ledger.read_close_snapshot(id)?;
    let task = &snap.task;
    if !task.is_code_item() || !pending_done(task) {
        return Ok(None);
    }
    let records: Option<Vec<_>> = task.worktrees.iter().map(|w| record(w)).collect();
    let Some(records) = records else {
        return Ok(None);
    };
    let before = ground(task, &records);
    let merged = |w: &crate::api::Worktree| {
        departure(ledger, &w.path, Some(w))
            .ok()
            .flatten()
            .is_some_and(|p| p.places.get(&task.place) == Some(&true))
    };
    if before.is_none() || !records.iter().all(merged) {
        return Ok(None);
    }
    let settled = departure_landed(task);
    let pr_states = refresh_prs(&snap.pr_links);
    // The seats come before the second reading: a worker that saves its last file and ends leaves it for that reading.
    let live = seat_states(task)?.values().any(|s| s.live);
    if live || ground(task, &records) != before {
        return Ok(None);
    }
    snap.settled = settled;
    Ok(Some(Looked { snap, pr_states }))
}

impl Looked {
    /// Takes the mark of open work off when nothing is open. It closes no task and writes nothing else.
    pub(crate) fn save(
        self,
        ledger: &Ledger,
        now_map: BTreeMap<String, SeatNow>,
    ) -> Result<Option<Task>, String> {
        let facts = CloseStep2Facts {
            pr_states: self.pr_states,
            now_map,
            ..Default::default()
        };
        let req = CloseRequest {
            task_id: &self.snap.task.id,
            how: "done",
            is_owner: true,
            enforce_close_guard: false,
            caller_session: None,
            caller_name: "",
            receipt: None,
            now: crate::queue::now_ms(),
        };
        ledger.change(|stored| {
            let (task, open, _) =
                apply_close_step3(stored, &ledger.file, &self.snap, &req, &facts)?;
            Ok((open.is_empty().then_some(task), open.is_empty()))
        })
    }
}

pub(crate) fn mergeable(task: &Task) -> bool {
    task.closed.is_none() || pending_done(task)
}

pub(super) fn pending_done(task: &Task) -> bool {
    task.closed
        .as_ref()
        .is_some_and(|c| c.how == "done" && c.open_work)
}

/// Direct board edits can follow a guarded close. Preserve its verdict, including
/// the caller-seat exemption. Without a guard, attached worktrees are unverified:
/// these writes hold the ledger lock and cannot run Git probes.
pub(crate) fn unverified_done(
    task: &mut Task,
    ledger: &Ledger,
    state: impl Fn(&str) -> WorkerState,
) -> bool {
    if task.departure.is_none()
        && let Some(closed) = &task.closed
        && matches!(closed.how.as_str(), "done" | "merged")
    {
        return closed.open_work;
    }
    let mut facts = match BOARD_PROBES.take() {
        Some(p)
            if p.id == task.id
                && p.seq == task.seq
                && p.place == task.place
                && p.departure == task.departure =>
        {
            if p.settled {
                task.departure = None;
            }
            p.facts
        }
        Some(_) => return true,
        None if !task.worktrees.is_empty() => return true,
        None => Facts::default(),
    };
    facts.workers = blocking_workers(task, state);
    !open_work(task, &facts).is_empty()
        || ledger.list().map_or(true, |tasks| {
            tasks
                .iter()
                .any(|child| child.closed.is_none() && child.parent.as_deref() == Some(&task.id))
        })
}

fn worker_state_word(state: WorkerState) -> &'static str {
    match state {
        WorkerState::Working => "working",
        WorkerState::Completed => "completed",
        WorkerState::Failed => "failed",
        WorkerState::Stopped => "stopped",
        WorkerState::Unknown => "unknown",
        WorkerState::Missing => "missing",
    }
}

fn pr_seen_word(seen: PrSeen) -> &'static str {
    match seen {
        PrSeen::Open => "open",
        PrSeen::Draft => "draft",
        PrSeen::Merged => "merged",
        PrSeen::Closed => "closed",
        PrSeen::Unknown => "unknown",
    }
}

/// Human-readable summary of one `OpenWork` blocker.
pub fn blocker_summary(item: &OpenWork) -> String {
    match item {
        OpenWork::Worker { root, state } => {
            format!("worker {root} ({})", worker_state_word(*state))
        }
        OpenWork::Pr { number, seen } => format!("PR #{number} ({})", pr_seen_word(*seen)),
        OpenWork::Wait => "open wait".into(),
        OpenWork::Ask => "open owner ask".into(),
        OpenWork::Child { id } => format!("open child {id}"),
        OpenWork::Unmerged {
            worktree,
            ahead,
            dirty,
        } => {
            let mut parts = Vec::new();
            if *ahead > 0 {
                parts.push(format!("{ahead} ahead"));
            }
            if *dirty {
                parts.push("dirty".into());
            }
            format!("unmerged {} ({})", worktree.display(), parts.join(", "))
        }
        OpenWork::Moved { worktree, more, .. } => format!(
            "check work from {}{} before finishing",
            worktree.display(),
            if *more { " and other moves" } else { "" }
        ),
        OpenWork::Breaker => "start breaker open".into(),
    }
}

/// Next command suggestion for one `OpenWork` blocker (§3.5).
pub fn next_command(task_id: &str, item: &OpenWork) -> String {
    match item {
        OpenWork::Worker { root, .. } => format!("nunchiro agent stop {root}"),
        OpenWork::Pr { number, .. } => {
            format!("nunchiro task wait {task_id} --on pr:{number} --note \"PR\"")
        }
        OpenWork::Wait => format!("nunchiro task resume {task_id}"),
        OpenWork::Ask => format!("nunchiro task show {task_id}"),
        OpenWork::Child { id } => format!("nunchiro task done {id}"),
        OpenWork::Unmerged { .. } => format!("nunchiro task ask-merge {task_id}"),
        OpenWork::Moved { .. } | OpenWork::Breaker => format!("nunchiro task show {task_id}"),
    }
}

/// Formats the agent refusal string naming each blocker and its next command (§3.5).
pub fn format_refusal(task_id: &str, items: &[OpenWork]) -> String {
    let summaries: Vec<String> = items.iter().map(blocker_summary).collect();
    let mut nexts: Vec<String> = Vec::new();
    for item in items {
        let cmd = next_command(task_id, item);
        if !nexts.contains(&cmd) {
            nexts.push(cmd);
        }
    }
    format!(
        "item_has_open_work: {}. Next: {}",
        summaries.join("; "),
        nexts.join("; ")
    )
}

/// Formats the one-line warn-mode note naming each blocker and its next command (§5.1, §7 Decision 5).
pub fn format_warn_note(task_id: &str, items: &[OpenWork]) -> String {
    let summaries: Vec<String> = items.iter().map(blocker_summary).collect();
    let mut nexts: Vec<String> = Vec::new();
    for item in items {
        let cmd = next_command(task_id, item);
        if !nexts.contains(&cmd) {
            nexts.push(cmd);
        }
    }
    format!(
        "close_guard_warn: {}. Next: {}",
        summaries.join("; "),
        nexts.join("; ")
    )
}

/// Formats the one-line owner confirmation note when the owner closes an item with open work (§3.5).
pub fn format_owner_confirm(items: &[OpenWork]) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    let summaries: Vec<String> = items.iter().map(blocker_summary).collect();
    Some(format!("closed with open work: {}", summaries.join("; ")))
}

/// Extracts sorted PR link targets `(repo, number)` from `links`.
pub(crate) fn pr_targets(links: &[Link]) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = links
        .iter()
        .filter_map(|l| match l {
            Link::Pr { repo, number, .. } => Some((repo.clone(), *number)),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

fn project_head(project: &Path) -> Option<String> {
    crate::process::git_read(project, &["rev-parse", "HEAD"], GIT_PROBE_TIMEOUT)
        .ok()
        .and_then(|o| String::from_utf8(o).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn worktree_status(wt: &Path, base: Option<&str>) -> (u32, bool) {
    let dirty = crate::auto_pull::dirty_at(wt).unwrap_or(true);
    let ahead = match base {
        Some(base) => crate::process::git_read(
            wt,
            &["rev-list", "--count", &format!("{base}..HEAD")],
            GIT_PROBE_TIMEOUT,
        )
        .ok()
        .and_then(|o| String::from_utf8(o).ok())
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(1),
        // Fail closed when base HEAD is unreadable or unborn for a real git worktree.
        None => 1,
    };
    (ahead, dirty)
}

fn landed(place: &Path, tip: &str) -> bool {
    let Some(base) = project_head(place) else {
        return false;
    };
    matches!(tip.len(), 40 | 64)
        && tip.bytes().all(|b| b.is_ascii_hexdigit())
        && (crate::process::git_read(
            place,
            &["merge-base", "--is-ancestor", tip, &base],
            GIT_PROBE_TIMEOUT,
        )
        .is_ok()
            || crate::worktree_clean::squashed(place, &base, tip))
        && project_head(place).as_ref() == Some(&base)
}

/// Canonical top-level directory of the git worktree containing `dir`, or `None` outside git.
pub(super) fn worktree_top(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let out =
        crate::process::git_read(dir, &["rev-parse", "--show-toplevel"], GIT_PROBE_TIMEOUT).ok()?;
    let raw = std::str::from_utf8(&out).ok()?.trim();
    (!raw.is_empty())
        .then(|| std::fs::canonicalize(raw).ok())
        .flatten()
}

/// Positive off-lock proof that `wt`'s worktree root is clean and landed (in the project root: on the main branch).
/// Unlike `compute_unmerged`, every missing dir, non-git folder, or failed git probe returns false.
pub(super) fn folder_landed(place: &Path, wt: &Path, default_branch: Option<&str>) -> bool {
    let Some(top) = worktree_top(wt) else {
        return false;
    };
    let place_top = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
    if crate::auto_pull::dirty_at(&top) != Ok(false) {
        return false;
    }
    let Some(tip) = crate::worktree_clean::commit(&top, "HEAD") else {
        return false;
    };
    let ok = if top == place_top {
        let Some(branch) = super::checkout::current_branch(&place_top) else {
            return false;
        };
        match default_branch {
            Some(named) => branch.eq_ignore_ascii_case(named),
            None => super::checkout::default_by_name(&place_top, &branch),
        }
    } else {
        landed(&place_top, &tip)
    };
    ok && crate::worktree_clean::commit(&top, "HEAD").as_deref() == Some(tip.as_str())
        && crate::auto_pull::dirty_at(&top) == Ok(false)
}

pub(crate) struct Departure {
    owners: BTreeMap<String, (u64, PathBuf)>,
    places: BTreeMap<PathBuf, bool>,
    tip: Option<String>,
    pub merged: bool,
}

pub(crate) fn departure(
    ledger: &Ledger,
    path: &Path,
    removal: Option<&crate::api::Worktree>,
) -> Result<Option<Departure>, String> {
    let mut owners = BTreeMap::new();
    let mut places = BTreeMap::new();
    for t in ledger.list()? {
        if mergeable(&t) && t.worktrees.iter().any(|w| w == path) {
            places.insert(t.place.clone(), true);
            owners.insert(t.id, (t.seq, t.place));
        }
    }
    if let Some(w) = removal {
        places.insert(w.project.clone(), true);
    }
    if places.is_empty() {
        return Ok(None);
    }
    let tip = crate::worktree_clean::commit(path, "HEAD");
    let mut proof = Departure {
        owners,
        places,
        tip,
        merged: false,
    };
    proof.check_places(removal);
    if !path.join(".git").exists()
        || crate::auto_pull::dirty_at(path) != Ok(false)
        || crate::worktree_clean::commit(path, "HEAD") != proof.tip
    {
        proof.tip = None;
        proof.places.clear();
    }
    proof.merged = removal.is_some_and(|w| proof.places.get(&w.project) == Some(&true));
    Ok(Some(proof))
}

impl Departure {
    fn check_places(&mut self, removal: Option<&crate::api::Worktree>) {
        let mut branch = None;
        if let Some(w) = removal.filter(|w| !w.branch.is_empty()) {
            let name = format!("refs/heads/{}", w.branch);
            let format = "--format=%(objectname) %(refname)";
            let args = ["for-each-ref", format, "--", &name];
            let Ok(out) = crate::process::git_read(&w.project, &args, GIT_PROBE_TIMEOUT) else {
                self.places.clear();
                return;
            };
            branch = String::from_utf8_lossy(&out)
                .lines()
                .filter_map(|l| l.split_once(' '))
                .find_map(|(id, r)| (r == name).then(|| id.to_owned()));
        }
        self.places.retain(|place, merged| {
            let Some(head) = &self.tip else { return false };
            *merged &= landed(place, head);
            // A single saved HEAD cannot settle a second unmerged commit on retry.
            branch
                .as_ref()
                .is_none_or(|tip| tip == head || landed(place, tip))
        });
    }

    pub(crate) fn removed(&mut self, w: &crate::api::Worktree) {
        self.check_places(Some(w));
        self.merged = self.places.get(&w.project) == Some(&true);
    }
}

pub(super) fn depart(t: &mut Task, path: &Path, proof: Option<&Departure>) {
    let proof = proof.filter(|p| {
        p.owners
            .get(&t.id)
            .is_some_and(|(seq, place)| *seq == t.seq && *place == t.place)
    });
    if !proof.is_some_and(|p| p.places.get(&t.place) == Some(&true)) {
        let known = proof.filter(|p| p.places.contains_key(&t.place));
        mark(t, path, known.and_then(|p| p.tip.clone()));
    }
}

pub(super) fn mark(t: &mut Task, path: &Path, tip: Option<String>) {
    if let Some(OpenWork::Moved { more, .. }) = &mut t.departure {
        *more = true;
    } else {
        t.departure = Some(OpenWork::Moved {
            worktree: path.into(),
            tip,
            more: false,
        });
    }
}

/// Computes unmerged/ahead/dirty worktree facts outside the ledger and registry locks (§3.5).
pub(crate) fn compute_unmerged(task: &Task) -> Vec<UnmergedWorktree> {
    if task.worktrees.is_empty() {
        return vec![];
    }
    let place_head = project_head(&task.place);
    let mut out = Vec::new();
    for wt in &task.worktrees {
        if !wt.is_dir() {
            continue;
        }
        // Only treat real git worktrees as git checkouts (fail closed if git probes fail inside one).
        if crate::process::git_read(wt, &["rev-parse", "--git-dir"], GIT_PROBE_TIMEOUT).is_err() {
            continue;
        }
        let (ahead, dirty) = worktree_status(wt, place_head.as_deref());
        if ahead > 0 || dirty {
            out.push(UnmergedWorktree {
                worktree: wt.clone(),
                ahead,
                dirty,
            });
        }
    }
    out
}

/// Computes the canonical clean revision bound to `task prove` and `proof = "core"` (§3.5).
/// MF-5: `revision` leaves untracked files out, and the judge refuses a tree that has any; an untracked file marks
/// the revision dirty (`+untracked`) so it never matches a core receipt and `task prove` refuses it.
pub(crate) fn prove_revision(task: &Task) -> Option<String> {
    let (rev, trees) = if task.worktrees.is_empty() {
        (revision(&task.place)?, vec![task.place.as_path()])
    } else {
        (
            revision_of(task)?,
            task.worktrees.iter().map(PathBuf::as_path).collect(),
        )
    };
    let untracked = trees
        .iter()
        .any(|t| crate::auto_pull::dirty_at(t).unwrap_or(true));
    Some(if untracked && !rev.contains('+') {
        format!("{rev}+untracked")
    } else {
        rev
    })
}

/// The place's `proof` rule in force (the owner's, or the unattended profile's `core`: `policy::core_proof`) and its
/// explicit judge command, as stored (no git: safe under the ledger lock).
pub(super) fn place_rules(stored: &item::Stored, place: &Path) -> (String, Option<String>) {
    stored.places.get(place).map_or_else(
        || ("claim".to_string(), None),
        |p| {
            (
                if crate::policy::core_proof(p) {
                    "core"
                } else {
                    "claim"
                }
                .to_string(),
                p.judge.clone().filter(|j| !j.trim().is_empty()),
            )
        },
    )
}

/// Snapshot captured in Step 1 under the ledger lock before off-lock PR/git probes.
pub(crate) struct CloseSnapshot {
    pub settled: bool,
    pub task: Task,
    pub seq: u64,
    pub pr_links: Vec<(String, u32)>,
    pub rules: Place,
    pub place_proof: String,
    /// MF-5: the place's explicit judge at Step 1; a core receipt must come from it.
    pub place_judge: Option<String>,
}

/// Parameters for the 3-step fail-closed close guard (`K9`, §3.5).
pub(crate) struct CloseRequest<'a> {
    pub task_id: &'a str,
    pub how: &'a str,
    pub is_owner: bool,
    pub enforce_close_guard: bool,
    pub caller_session: Option<&'a str>,
    pub caller_name: &'a str,
    pub receipt: Option<crate::board::Receipt>,
    pub now: u64,
}

/// Executes the exact 3-step K9 close guard (§3.5):
/// 1. Under ledger lock: capture `seq`, PR links, and place `proof` rule.
/// 2. Outside ledger & registry locks: refresh linked PRs (8 s limit, coalesced), compute git
///    unmerged/ahead/dirty facts, and read live seat states.
/// 3. Under ledger lock again: refuse `item_changed` if `seq` or PR link set changed; run
///    `open_work` (refusing agents with `item_has_open_work`, never refusing owners); verify
///    `proof = "core"` for agent closes; commit close + owed wakes atomically.
pub(crate) fn close_item_guarded(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    ledger: &Ledger,
    req: CloseRequest<'_>,
    confirm: Option<u64>,
) -> Result<(Task, Vec<OpenWork>), String> {
    let wake_to = {
        let snap = ledger.read_close_snapshot(req.task_id)?;
        coordinator_wake_target(registry, &snap.task, req.caller_session)
    };
    let cwd = req
        .caller_session
        .and_then(|id| registry.lock().ok()?.session_of(id).ok())
        .map(|s| s.cwd);
    close_with_caller(
        ledger,
        req,
        confirm,
        &|t| cwd.as_ref().is_some_and(|dir| dir == &t.place),
        wake_to,
        &crate::pr_live::refresh_prs_for_close,
        &|task| seat_states_from_registry(registry, task),
    )
}

fn coordinator_wake_target(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    task: &Task,
    caller_session: Option<&str>,
) -> Option<String> {
    let sessions = registry.lock().ok()?;
    let key = sessions
        .coordinator_key(&task.place)
        .or_else(|| task.lead.clone())?;
    let target = sessions
        .seat_in(&key, &task.place)
        .or_else(|| sessions.seat_bot(&key).is_none().then_some(key))?;
    (caller_session != Some(target.as_str())).then_some(target)
}

fn seat_states_from_registry(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    task: &Task,
) -> Result<BTreeMap<String, SeatNow>, String> {
    let sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    Ok(task
        .seats
        .iter()
        .map(|s| (s.session.clone(), sessions.seat_now(&s.session)))
        .collect())
}

pub(crate) type PrRefreshHook<'a> = &'a dyn Fn(&[(String, u32)]) -> BTreeMap<(String, u32), PrSeen>;
pub(crate) type SeatStateHook<'a> = &'a dyn Fn(&Task) -> Result<BTreeMap<String, SeatNow>, String>;

fn outstanding(snap: &CloseSnapshot, how: &str) -> Vec<UnmergedWorktree> {
    if how == "dropped" {
        return vec![];
    }
    compute_unmerged(&snap.task)
}

/// Core 3-step K9 implementation with injectable PR refresh and seat-state hooks for deterministic testing.
#[cfg(test)]
pub(crate) fn close_item_with_hooks(
    ledger: &Ledger,
    req: CloseRequest<'_>,
    wake_to: Option<String>,
    refresh_prs: PrRefreshHook<'_>,
    seat_states: SeatStateHook<'_>,
) -> Result<(Task, Vec<OpenWork>), String> {
    let caller = req.caller_session;
    close_with_caller(
        ledger,
        req,
        None,
        &|t| caller.is_some() && t.lead.as_deref() == caller,
        wake_to,
        refresh_prs,
        seat_states,
    )
}
fn close_diff(
    ledger: &Ledger,
    task: &Task,
    direct: bool,
    pin: Option<&str>,
) -> Result<Diff, String> {
    Ok(if direct {
        checkout_changes(task, pin, &ledger.list()?)
    } else if !task.worktrees.is_empty() && pin.is_none() {
        Diff::Unknown
    } else {
        changed(task, pin)
    })
}
fn settle(
    snap: &CloseSnapshot,
    req: &CloseRequest<'_>,
    confirm: Option<u64>,
) -> Result<bool, String> {
    let task = &snap.task;
    if let Some(seq) = confirm {
        if req.is_owner && req.how == "done" && seq == snap.seq && task.departure.is_some() {
            return Ok(true);
        }
        return Err("Only the owner can confirm a move on the current task version".into());
    }
    Ok(req.how == "done" && departure_landed(task))
}

fn departure_landed(task: &Task) -> bool {
    matches!(&task.departure, Some(OpenWork::Moved { tip: Some(tip), more: false, .. })
        if landed(&task.place, tip))
}

fn close_with_caller(
    ledger: &Ledger,
    req: CloseRequest<'_>,
    confirm: Option<u64>,
    caller_direct: &dyn Fn(&Task) -> bool,
    wake_to: Option<String>,
    refresh_prs: PrRefreshHook<'_>,
    seat_states: SeatStateHook<'_>,
) -> Result<(Task, Vec<OpenWork>), String> {
    if let Some(r) = &req.receipt {
        crate::board::rights::check_receipt(r)?;
    }
    // Step 1 (under ledger lock): capture `seq` and PR links.
    let mut snap = ledger.read_close_snapshot(req.task_id)?;
    if snap.task.closed.is_some() && !(req.how == "done" && pending_done(&snap.task)) {
        return Ok((snap.task, vec![]));
    }
    // Step 2 (OUTSIDE both ledger and registry locks): refresh PRs, compute git unmerged & revision.
    let agent_done = !req.is_owner && req.how == "done";
    let direct = snap.task.worktrees.is_empty()
        && (snap
            .task
            .seats
            .iter()
            .any(|s| s.writes && s.worktree.is_none())
            || caller_direct(&snap.task))
        && round::in_checkout(&snap.task.place)
        && (snap.task.checkout_base.is_some() || !snap.rules.review_paths.is_empty());
    let review_rev = (direct || !snap.task.worktrees.is_empty())
        .then(|| round::current(&snap.task))
        .flatten();
    let diff = close_diff(ledger, &snap.task, direct, review_rev.as_deref())?;
    let checkout_changed = direct && !matches!(&diff,Diff::Known{files} if files.is_empty());
    let inspect = agent_done
        && (checkout_changed
            || round::pending(&snap.task)
            || !snap.task.worktrees.is_empty()
            || snap.task.protected_seen.is_some()
            || !snap.task.auto_risk.is_empty()
            || snap.task.proof_lines.unwrap_or(0) > review::AUTO_MAX_LINES);
    let pr_states = if snap.pr_links.is_empty() {
        BTreeMap::new()
    } else {
        refresh_prs(&snap.pr_links)
    };
    let unmerged = outstanding(&snap, req.how);
    let check_proof =
        agent_done && (snap.place_proof == "core" || (inspect && snap.rules.way == "auto"));
    let current_rev = check_proof.then(|| prove_revision(&snap.task)).flatten();
    let judge = check_proof
        .then(|| judge_of(&snap.rules, &snap.task.place))
        .flatten();
    if let Some(updated) = review::remember(
        ledger,
        &snap.task,
        &snap.rules,
        review_rev.as_deref(),
        &diff,
        judge.as_deref(),
    )? {
        snap.seq = updated.seq;
        snap.task = updated;
    }
    let need = inspect.then(|| {
        review::assess(
            &snap.task,
            &snap.rules,
            review_rev.as_deref(),
            &diff,
            judge.as_deref(),
            || ledger.list().ok(),
        )
    });
    let kind = diff.kind();
    let now_map = seat_states(&snap.task)?;
    snap.settled = settle(&snap, &req, confirm)?;
    // The registry hook has released its lock. Re-read after all other probes, before the ledger write.
    if (agent_done
        && (direct || !snap.task.worktrees.is_empty())
        && round::current(&snap.task) != review_rev)
        || (check_proof
            && (prove_revision(&snap.task) != current_rev
                || judge_of(&snap.rules, &snap.task.place) != judge))
    {
        return Err(format!(
            "item_changed: task {} changed during close check; retry",
            snap.task.id
        ));
    }
    // Step 3 (under ledger lock again): verify seq/links, run open_work, check proof, commit atomically.
    let (closed, blockers) = ledger.commit_close_guarded(
        &snap,
        &req,
        CloseStep2Facts {
            need,
            review_rev,
            pr_states,
            unmerged,
            ignore_unmerged: req.how == "dropped",
            current_rev,
            judge,
            kind,
            now_map,
            wake_to,
        },
    )?;
    if !req.is_owner && !req.enforce_close_guard && !blockers.is_empty() {
        warn_open_work(&req, &closed, &blockers);
    }
    Ok((closed, blockers))
}

fn warn_open_work(req: &CloseRequest<'_>, closed: &Task, blockers: &[OpenWork]) {
    let warning = format_warn_note(&closed.id, blockers);
    crate::events::push(crate::events::Event {
        kind: "close_guard_warn".into(),
        project: closed.place.clone(),
        session: req.caller_session.map(str::to_string),
        label: Some(req.caller_name.to_string()),
        data: Some(serde_json::json!({
            "task": closed.id,
            "how": req.how,
            "blockers": blockers,
            "warning": warning,
        })),
        ..Default::default()
    });
}

#[derive(Default)]
pub(crate) struct CloseStep2Facts {
    need: Option<review::Need>,
    review_rev: Option<String>,
    pub pr_states: BTreeMap<(String, u32), PrSeen>,
    pub unmerged: Vec<UnmergedWorktree>,
    pub ignore_unmerged: bool,
    pub current_rev: Option<String>,
    /// R2-NIT-3: the judge the place's manifests name when it sets none (`CloseSnapshot::place_judge`).
    pub judge: Option<String>,
    pub kind: Option<String>,
    pub now_map: BTreeMap<String, SeatNow>,
    pub wake_to: Option<String>,
}

fn open_child_ids(tasks: &[Task], id: &str) -> Vec<String> {
    tasks
        .iter()
        .filter(|t| t.closed.is_none() && t.parent.as_deref() == Some(id))
        .map(|t| t.id.clone())
        .collect()
}

/// Place edits do not bump the task sequence. Compare against the same ledger read as the close.
fn close_rules_changed(stored: &item::Stored, snap: &CloseSnapshot) -> bool {
    let place = &snap.task.place;
    let (proof, judge) = place_rules(stored, place);
    let now = stored.places.get(place).cloned().unwrap_or_default();
    proof != snap.place_proof
        || judge != snap.place_judge
        || now.review_paths != snap.rules.review_paths
        || review::effective_way(&now) != review::effective_way(&snap.rules)
        || now.default_branch != snap.rules.default_branch
}

/// Validates and executes Step 3 inside `Ledger::change_then` under `CHANGE`.
pub(super) fn apply_close_step3(
    stored: &mut item::Stored,
    file: &Path,
    snap: &CloseSnapshot,
    req: &CloseRequest<'_>,
    facts_in: &CloseStep2Facts,
) -> Result<(Task, Vec<OpenWork>, bool), String> {
    let open_children = open_child_ids(&stored.tasks, &snap.task.id);
    let rules_changed = close_rules_changed(stored, snap);
    let t = stored
        .tasks
        .iter_mut()
        .find(|t| t.id == snap.task.id)
        .ok_or_else(|| format!("no task {}", snap.task.id))?;
    let retry = req.how == "done" && pending_done(&snap.task);
    if t.closed.is_some() && !retry {
        if !req.is_owner {
            let id = &t.id;
            return Err(format!("item_changed: task {id} was closed concurrently"));
        }
        return Ok((t.clone(), vec![], false));
    }
    // MF-5: the owner may switch the place to `proof = "core"` or change its judge while Step 2 ran (neither bumps the
    // task's `seq`); an agent's close is judged by the rules as they are now.
    if (retry || !req.is_owner || snap.settled)
        && ((retry && !pending_done(t))
            || t.seq != snap.seq
            || t.departure != snap.task.departure
            || pr_targets(&t.links) != snap.pr_links
            || t.place != snap.task.place
            || t.worktrees != snap.task.worktrees
            || rules_changed)
    {
        let id = &t.id;
        return Err(format!(
            "item_changed: task {id} changed during close check; retry"
        ));
    }
    if snap.settled {
        t.departure = None;
    }
    apply_pr_updates(t, &facts_in.pr_states, req.now);
    // MF-3: only the caller's own seat never blocks its close; any other live seat does, in its lineage or not (a
    // grafted `follows` must not hide a live worker behind the caller's root).
    let collapsed = blocking_workers(t, |sid| {
        if Some(sid) == req.caller_session {
            WorkerState::Completed
        } else {
            super::item_ops::worker_state(facts_in.now_map.get(sid))
        }
    });
    let facts = Facts {
        workers: collapsed,
        open_children,
        pr_states: facts_in.pr_states.clone(),
        unmerged: facts_in.unmerged.clone(),
        ignore_unmerged: facts_in.ignore_unmerged,
    };
    let blockers = open_work(t, &facts);
    if !req.is_owner {
        verify_agent_close_gates(t, snap, req, facts_in, &blockers)?;
        if !retry && !req.enforce_close_guard && !blockers.is_empty() {
            t.history.push(ItemEvent {
                at: req.now,
                kind: "close_guard_warn".into(),
                note: format_warn_note(&t.id, &blockers),
            });
            if t.history.len() > HISTORY_MAX {
                let drop_n = t.history.len() - HISTORY_MAX;
                t.history.drain(..drop_n);
            }
        }
    }
    // Reverification is not a second close: preserve its receipt, timestamp and wake.
    if retry {
        if blockers.is_empty()
            && let Some(closed) = &mut t.closed
        {
            closed.open_work = false;
            t.updated = req.now;
        }
        return Ok((t.clone(), blockers, *t != snap.task));
    }
    if let Some(r) = &req.receipt
        && t.receipt
            .as_ref()
            .is_none_or(|cur| cur.by != ReceiptBy::Core)
    {
        t.receipt = Some(ItemReceipt::new(
            r.sha.clone(),
            &r.command,
            &r.result,
            ReceiptBy::Seat,
        ));
    }
    finalize_closed_task(t, file, req, facts_in, !blockers.is_empty());
    let closed = t.clone();
    if let Some(to) = &facts_in.wake_to {
        stored.owed.push(OwedWake {
            id: format!("close-{}-{}", closed.id, closed.seq),
            to: to.clone(),
            line: format!(
                "Task {} ({}) closed as {} by {}.",
                closed.id, closed.title, req.how, req.caller_name
            ),
            at: req.now,
        });
    }
    prune_unused_auto_drop(stored, file, &closed, req.how);
    Ok((closed, blockers, true))
}

fn finalize_closed_task(
    t: &mut Task,
    file: &Path,
    req: &CloseRequest<'_>,
    facts_in: &CloseStep2Facts,
    has_open_work: bool,
) {
    if req.how == "dropped" {
        t.departure = None;
    }
    t.ready = None;
    t.closed = Some(Closed {
        at: req.now,
        how: req.how.into(),
        open_work: req.how == "done" && has_open_work,
    });
    if t.skills.is_empty()
        && let Some(home) = file.parent()
    {
        t.skills = crate::team::skills::active_stamps(home);
    }
    t.kind = t.kind.take().or_else(|| facts_in.kind.clone());
    t.updated = req.now;
    t.redact_text();
    t.bump_seq();
}

fn apply_pr_updates(t: &mut Task, pr_states: &BTreeMap<(String, u32), PrSeen>, now: u64) {
    for link in &mut t.links {
        if let Link::Pr {
            repo,
            number,
            seen,
            seen_at,
        } = link
            && let Some(fresh) = pr_states.get(&(repo.clone(), *number))
        {
            *seen = *fresh;
            *seen_at = now;
        }
    }
}

fn verify_agent_close_gates(
    t: &Task,
    snap: &CloseSnapshot,
    req: &CloseRequest<'_>,
    facts_in: &CloseStep2Facts,
    blockers: &[OpenWork],
) -> Result<(), String> {
    if req.enforce_close_guard && !blockers.is_empty() {
        return Err(format_refusal(&t.id, blockers));
    }
    match &facts_in.need {
        Some(review::Need::Review(reasons)) => {
            review::require_pass(t, facts_in.review_rev.as_deref(), reasons, "done")?
        }
        Some(review::Need::Proof) => {
            review::require_proof(
                t,
                facts_in.current_rev.as_deref(),
                facts_in.judge.as_deref(),
            )?;
        }
        _ => {}
    }
    if req.how == "done" && snap.place_proof == "core" {
        // MF-5: a receipt the core stored for an earlier judge does not prove the work to the place's judge now.
        let core_ok = t.receipt.as_ref().is_some_and(|r| {
            r.by == ReceiptBy::Core
                && facts_in.current_rev.as_deref() == Some(r.sha.as_str())
                && snap
                    .place_judge
                    .as_deref()
                    .or(facts_in.judge.as_deref())
                    .is_none_or(|j| j == r.command)
        });
        if !core_ok {
            return Err(format!(
                "proof_required: task {} requires a core proof receipt at the current revision. Next: nunchiro task prove {}",
                t.id, t.id
            ));
        }
    }
    // Also without the guard. Last, so that a review that is still owed is named first.
    if req.how == "done" && t.departure.is_some() {
        return Err(format_refusal(&t.id, blockers));
    }
    Ok(())
}

fn prune_unused_auto_drop(stored: &mut item::Stored, file: &Path, closed: &Task, how: &str) {
    if how == "dropped"
        && closed.auto
        && !stored
            .tasks
            .iter()
            .any(|w| w.closed.is_none() && w.after.contains(&closed.id))
        && closed.seats.is_empty()
        && closed.told.is_empty()
        && closed.review.is_none()
        && card::blank(closed)
        && file.parent().is_some_and(|home| {
            Packages::open(home)
                .get(&closed.id)
                .is_ok_and(|p| p.is_empty())
        })
    {
        stored.tasks.retain(|item| item.id != closed.id);
        stored.pruned = Some(closed.clone());
    }
}

/// Records one history event and one atomic coordinator fact wake when a linked PR on a closed
/// item is seen `Open` (or `Draft`) again, without reopening the item (§3.5).
pub fn note_prs_reopened(
    home: &Path,
    observed: &BTreeMap<(String, u32), PrSeen>,
    coordinator_of: &dyn Fn(&Path) -> Option<String>,
    now: u64,
) -> Result<Vec<String>, String> {
    if observed.is_empty() {
        return Ok(vec![]);
    }
    let ledger = Ledger::open(home);
    let mut notified = Vec::new();
    ledger.change_with_wakes(
        |tasks, owed| {
            let mut changed = false;
            for t in tasks.iter_mut().filter(|t| t.closed.is_some()) {
                let mut reopened = Vec::new();
                for link in &mut t.links {
                    if let Link::Pr {
                        repo,
                        number,
                        seen,
                        seen_at,
                    } = link
                        && let Some(&fresh) = observed.get(&(repo.clone(), *number))
                        && fresh != PrSeen::Unknown
                        && fresh != *seen
                    {
                        // SF-2: only a PR last seen closed or merged reopens; a first look (Unknown) at an open
                        // PR records it quietly, and a PR seen closed again is recorded so its next reopen counts.
                        let was_shut = matches!(*seen, PrSeen::Closed | PrSeen::Merged);
                        let opens = matches!(fresh, PrSeen::Open | PrSeen::Draft);
                        if !opens || !matches!(*seen, PrSeen::Open | PrSeen::Draft) {
                            *seen = fresh;
                            *seen_at = now;
                            changed = true;
                        }
                        if opens && was_shut {
                            reopened.push((repo.clone(), *number));
                        }
                    }
                }
                if reopened.is_empty() {
                    continue;
                }
                changed = true;
                notified.push(t.id.clone());
                let coord = coordinator_of(&t.place);
                for (repo, number) in reopened {
                    let note = format!("PR #{number} ({repo}) seen open again after close");
                    t.history.push(ItemEvent {
                        at: now,
                        kind: "pr_reopened".into(),
                        note,
                    });
                    if t.history.len() > HISTORY_MAX {
                        let drop_n = t.history.len() - HISTORY_MAX;
                        t.history.drain(..drop_n);
                    }
                    t.bump_seq();
                    if let Some(to) = &coord {
                        owed.push(OwedWake {
                            id: format!("pr-reopened-{}-{number}-{}", t.id, t.seq),
                            to: to.clone(),
                            line: format!(
                                "PR #{number} ({repo}) on closed task {} ({}) is open again. The item stays closed.",
                                t.id, t.title
                            ),
                            at: now,
                        });
                    }
                }
            }
            Ok(changed)
        },
        |_, _| (),
    )?;
    Ok(notified)
}

/// `nunchiro task prove <id>`: runs the place judge in `judge.rs` sandbox at the current revision
/// (off-lock) and atomically stores `Receipt { by: Core, ... }` (§3.5, §3.7).
pub(crate) fn op_prove(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    who: &Who,
    ask: &TaskAsk,
    now: u64,
) -> crate::api::Response {
    let task = super::item_ops::resolve_item_pub(ledger, who, &ask.id, true)?;
    super::item_ops::require_open_participant_pub(&task, who, "prove it")?;
    let place = ledger.try_place(&task.place)?;
    let judge = super::ops::judge_of(&place, &task.place)
        .ok_or("no judge command is configured for this place")?;
    let rev = prove_revision(&task).ok_or(
        "the task's files cannot be read as one revision now; task prove requires a git checkout",
    )?;
    if rev.contains('+') {
        return Err(
            "the task's checkout has uncommitted changes; commit them before running `nunchiro task prove`"
                .into(),
        );
    }
    let diff = changed(&task, Some(&rev));
    review::remember(ledger, &task, &place, Some(&rev), &diff, Some(&judge))?;
    let trees = prove_trees(&task, &rev)?;
    let log = home.join("judge").join(format!("prove-{}.log", task.id));
    crate::judge::run(&judge, &trees, home, crate::judge::LIMIT, &log)
        .inspect_err(|e| ledger.judged(&task.id, &judge, e))?;
    if prove_revision(&task).as_deref() != Some(rev.as_str()) {
        return Err(format!(
            "task {}'s files changed while the judge ran; run `nunchiro task prove {}` again",
            task.id, task.id
        ));
    }
    let receipt = ItemReceipt::new(rev, &judge, "pass", ReceiptBy::Core);
    let updated = ledger.change_task_with_wakes(&task.id, |t, _| {
        if t.closed.is_some() {
            return Err(format!("task {} is closed", t.id));
        }
        // MF-5: the judge ran up to `judge::LIMIT` off the lock. The receipt is for the trees and the judge it ran
        // on: a task whose place or worktrees moved, or a place whose judge changed, gets none.
        if t.place != task.place
            || t.worktrees != task.worktrees
            || ledger.try_place(&t.place)?.judge != place.judge
        {
            return Err(format!(
                "task {} or its place's judge changed while the judge ran; run `nunchiro task prove {}` again",
                t.id, t.id
            ));
        }
        t.receipt = Some(receipt.clone());
        t.updated = now;
        t.bump_seq();
        Ok(true)
    })?;
    crate::events::tasks(&updated.place);
    Ok(crate::api::Reply::Tasks {
        tasks: views(registry, home, vec![updated], true)?,
        place: None,
    })
}

fn prove_trees(task: &Task, rev: &str) -> Result<Vec<crate::judge::Tree>, String> {
    if task.worktrees.is_empty() {
        return Ok(vec![crate::judge::Tree {
            repo: task.place.clone(),
            commit: rev.to_string(),
        }]);
    }
    let commits: Vec<&str> = rev.split_whitespace().collect();
    if commits.len() != task.worktrees.len() {
        return Err(format!(
            "task {} revision count mismatch for {} worktrees",
            task.id,
            task.worktrees.len()
        ));
    }
    Ok(task
        .worktrees
        .iter()
        .zip(commits)
        .map(|(w, c)| crate::judge::Tree {
            repo: w.clone(),
            commit: c.to_string(),
        })
        .collect())
}

/// An agent board write the K9 close guard sees first (MF-1: `BoardPut` with a card and a column moves it too).
pub(crate) fn is_board_close(request: &crate::api::Request) -> bool {
    matches!(
        request,
        crate::api::Request::Board(
            crate::api::BoardReq::BoardDone { .. }
                | crate::api::BoardReq::BoardMove { .. }
                | crate::api::BoardReq::BoardPut {
                    id: Some(_),
                    column: Some(_),
                    ..
                }
        )
    )
}

/// Off-lock close guard for an agent's `BoardDone`, and `BoardMove` / `BoardPut { id, column }` into a done column
/// (§3.5). MF-1: the board rights verdict comes first; only a write `serve` allows as asked closes the ledger item.
pub(crate) fn guard_board_close(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    caller: &crate::grants::Caller,
    request: &crate::api::Request,
) -> Result<(), String> {
    let (card_id, target_column, receipt) = match request {
        crate::api::Request::Board(crate::api::BoardReq::BoardDone { id, receipt }) => {
            (id.as_str(), None, receipt.clone())
        }
        crate::api::Request::Board(crate::api::BoardReq::BoardMove { id, column, .. }) => {
            (id.as_str(), Some(column.as_str()), None)
        }
        crate::api::Request::Board(crate::api::BoardReq::BoardPut {
            id: Some(id),
            column: Some(column),
            ..
        }) => (id.as_str(), Some(column.as_str()), None),
        _ => return Ok(()),
    };
    let (sessions_snap, caller_name, enforce_close_guard) = {
        let s = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        let name = s
            .session_meta(&caller.id)
            .map(|m| m.label.clone())
            .unwrap_or_else(|_| caller.id.clone());
        (s.snapshot_sessions(), name, s.close_guard_enforced())
    };
    let Some(write) = crate::board::rights::close_write(home, &sessions_snap, &caller.id, request)?
    else {
        return Ok(());
    };
    // A refusal or a Review redirect is `serve`'s to record and do; the ledger item stays open either way.
    if write.verdict != crate::board::rights::Verdict::Allow {
        return Ok(());
    }
    let ledger = Ledger::open(home);
    let Some(task_id) = find_task_for_board_card(&ledger, &write.card)? else {
        return Ok(());
    };
    let now = crate::queue::now_ms();
    let res = close_item_guarded(
        registry,
        &ledger,
        CloseRequest {
            task_id: &task_id,
            how: "done",
            is_owner: false,
            enforce_close_guard,
            caller_session: Some(&caller.id),
            caller_name: &caller_name,
            receipt,
            now,
        },
        None,
    );
    match res {
        Ok((closed, blockers)) => {
            if blockers.is_empty()
                && let Ok(mut s) = registry.lock()
            {
                let _ = s.retire_merge_card(&closed.id);
            }
            crate::events::tasks(&closed.place);
            Ok(())
        }
        Err(why) => {
            let col = target_column.unwrap_or("done");
            let _ = crate::board::record_refusal(home, card_id, &caller_name, col, &why);
            Err(why)
        }
    }
}

pub(super) fn find_task_for_board_card(
    ledger: &Ledger,
    card: &serde_json::Value,
) -> Result<Option<String>, String> {
    Ok(task_of_card(&ledger.list()?, card))
}

fn task_of_card(tasks: &[Task], card: &serde_json::Value) -> Option<String> {
    // MF-1 + O2-07: a card id names a ledger item only in the card's own project, never an item of another place.
    // For an unpromoted legacy `"manual"` card mirrored into the ledger, prefer any linked code task (`card["task"]`
    // or an attached session's task) over the unpromoted manual mirror so K9 never misses open work on the linked task.
    let card_id = card["id"].as_str()?;
    let project = card["project"].as_str().map(Path::new);
    let is_item_card = card["source"] == "item";
    if let Some(t) = tasks.iter().find(|t| {
        t.closed.is_none()
            && t.id == card_id
            && project == Some(t.place.as_path())
            && (is_item_card || t.is_code_item())
    }) {
        return Some(t.id.clone());
    }
    // R2-NIT-2: the task the board names for the card (by its attached sessions), before its `session_id`: a lead's
    // session is the `session_id` of every card it made, and seated elsewhere it would name another task.
    if let Some(t) = card["task"]
        .as_str()
        .and_then(|id| tasks.iter().find(|t| t.closed.is_none() && t.id == id))
    {
        return Some(t.id.clone());
    }
    let mut linked_sessions: Vec<&str> = Vec::new();
    if let Some(arr) = card["attachments"].as_array() {
        for att in arr {
            if let Some(sid) = att["session_id"].as_str() {
                linked_sessions.push(sid);
            }
        }
    }
    if let Some(sid) = card["session_id"].as_str() {
        linked_sessions.push(sid);
    }
    // R2-NIT-2: and only a task of the card's own place, as for its id above.
    if let Some(id) = linked_sessions.iter().find_map(|sid| {
        tasks
            .iter()
            .find(|t| {
                t.closed.is_none()
                    && project == Some(t.place.as_path())
                    && t.seats.iter().any(|s| s.session == *sid)
            })
            .map(|t| t.id.clone())
    }) {
        return Some(id);
    }
    // Finally, fall back to an unpromoted manual item with the card's own id when no linked code task exists.
    tasks
        .iter()
        .find(|t| t.closed.is_none() && t.id == card_id && project == Some(t.place.as_path()))
        .map(|t| t.id.clone())
}
