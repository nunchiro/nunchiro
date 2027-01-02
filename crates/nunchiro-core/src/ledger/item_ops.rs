//! M2 §3.7 Work Item operations (`settle`, `wait`, `resume`, `ask`, `answer`, `link`, `unlink`,
//! `take`, `hand`, `profile`, `review`), `may_verdict` (K5), `View` enrichment, and the `REPORT.md`
//! `STATUS: done|failed|blocked` shim (§5.1).
use super::links::{WorkerState, lineage_root, workers};
use super::ops::{Ask as TaskAsk, TaskContext, Who};
use super::redact;
use super::work::Work;
use super::*;
use crate::queue::{Answer, OwnerAsk};
use crate::sessions::{
    Sessions, memory::question_source, resolve_seat_in_place, task_answers, writer,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Task operations handled directly by this module (never bloated into `ops::serve`).
pub(crate) const ITEM_OPS: &[&str] = &[
    "settle", "wait", "resume", "ask", "answer", "link", "unlink", "take", "hand", "profile",
    "review", "prove", "policy", "work", "note",
];

/// What `agent start` asks for the seat that the core chooses an agent for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct OwnSeat {
    pub name: String,
    /// The start makes a new worktree for the seat.
    #[serde(default)]
    pub worktree: bool,
    /// The seat may not write. A role that writes is then refused.
    #[serde(default)]
    pub read_only: bool,
    /// The folder that the caller names: the project of the task, or one of the task's worktrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
}

/// Additive M2 parameters carried on `Request::Task.item` (§3.7).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ItemParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<SignalOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_on: Option<WaitOn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::api::AgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acp_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_open: bool,
    /// With `staff`: the caller's own name and worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<OwnSeat>,
    /// Optional claim receipt passed via `task done|drop --receipt "<sha> · <command> · <result>"` (§3.7).
    /// Server always stamps `ReceiptBy::Seat`; only `task prove` produces `ReceiptBy::Core`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<crate::board::Receipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    /// The card's lines with `task new` and `wait`: absent leaves a line as it is, an empty text removes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

impl ItemParams {
    pub fn has_lines(&self) -> bool {
        self.goal.is_some() || self.now.is_some() || self.next.is_some()
    }
}

/// Parses `--outcome done|failed|blocked`.
pub fn parse_outcome(word: &str) -> Result<SignalOutcome, String> {
    match word.trim().to_ascii_lowercase().as_str() {
        "done" => Ok(SignalOutcome::Done),
        "failed" => Ok(SignalOutcome::Failed),
        "blocked" => Ok(SignalOutcome::Blocked),
        _ => Err("outcome must be done, failed, or blocked".into()),
    }
}

/// Parses `task wait --on pr:<n>|item:<id>|until:<time>|other`.
pub fn parse_wait_on(spec: &str, now_ms: u64) -> Result<WaitOn, String> {
    let spec = spec.trim();
    if spec == "other" {
        return Ok(WaitOn::Other);
    }
    if let Some(num) = spec.strip_prefix("pr:") {
        let n: u32 = num
            .trim()
            .trim_start_matches('#')
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .ok_or("wait --on pr:<n> requires a positive PR number")?;
        return Ok(WaitOn::Pr(n));
    }
    if let Some(id) = spec.strip_prefix("item:") {
        let id = id.trim();
        if id.is_empty() {
            return Err("wait --on item:<id> requires an item id".into());
        }
        return Ok(WaitOn::Item(id.into()));
    }
    if let Some(raw) = spec.strip_prefix("until:") {
        let ms = parse_until_ms(raw.trim(), now_ms)?;
        return Ok(WaitOn::Until(ms));
    }
    Err("wait --on must be pr:<n>, item:<id>, until:<time>, or other".into())
}

fn parse_until_ms(raw: &str, now_ms: u64) -> Result<u64, String> {
    if raw.is_empty() {
        return Err(
            "wait --on until:<time> requires a timestamp or duration (e.g. 30m, 2h)".into(),
        );
    }
    if let Ok(ms) = raw.parse::<u64>() {
        return Ok(ms);
    }
    if let Some((num, unit)) = raw.len().checked_sub(1).map(|i| raw.split_at(i))
        && let Ok(n) = num.parse::<u64>()
    {
        let mult = match unit {
            "s" => Some(1_000u64),
            "m" => Some(60_000),
            "h" => Some(3_600_000),
            "d" => Some(86_400_000),
            _ => None,
        };
        if let Some(m) = mult {
            return Ok(now_ms.saturating_add(n.saturating_mul(m)));
        }
    }
    Err("wait --on until:<time> expects epoch ms or duration like 30m, 2h, 1d".into())
}

/// Rejects ASCII/Unicode control characters (including CR, LF, NUL) in link targets (SF-B), and the hidden ones a
/// screen does not show (bidi overrides, line separators, tag characters: `board::rights::hidden`, R2-SF-2).
fn has_control_chars(s: &str) -> bool {
    s.chars()
        .any(|c| c.is_control() || crate::board::rights::hidden(c))
}

/// R2-SF-2: a PR repo is `owner/name` of the pieces `pr_live` reads (`refresh_prs_for_close` skips any other, so a
/// close would never see that PR's state).
fn pr_repo_ok(repo: &str) -> bool {
    repo.split_once('/')
        .is_some_and(|(owner, name)| crate::pr_live::piece(owner) && crate::pr_live::piece(name))
}

/// Validates a `Link` (including raw wire links) against control characters and structural rules.
pub(crate) fn validate_link(link: &Link) -> Result<(), String> {
    match link {
        Link::Pr { repo, number, .. } => {
            if has_control_chars(repo) {
                return Err("link target must not contain control characters".into());
            }
            if !pr_repo_ok(repo) {
                return Err("pr link must be pr:<owner/repo#n>".into());
            }
            if *number == 0 {
                return Err("pr link number must be a positive integer".into());
            }
        }
        Link::File { path } => {
            let text = path.to_string_lossy();
            if has_control_chars(&text) {
                return Err("link target must not contain control characters".into());
            }
            if text.trim().is_empty() {
                return Err("file link requires a path".into());
            }
        }
        Link::Url { url } => {
            if has_control_chars(url) {
                return Err("link target must not contain control characters".into());
            }
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("url link must start with http:// or https://".into());
            }
        }
    }
    Ok(())
}

/// Parses `task link` target `pr:<owner/repo#n>|file:<path>|url:<url>`.
pub fn parse_link(spec: &str) -> Result<Link, String> {
    if has_control_chars(spec) {
        return Err("link target must not contain control characters".into());
    }
    let spec = spec.trim();
    if let Some(pr) = spec.strip_prefix("pr:") {
        let (repo, num) = pr
            .split_once('#')
            .ok_or("pr link must be pr:<owner/repo#n>")?;
        let repo = repo.trim();
        if !pr_repo_ok(repo) {
            return Err("pr link must be pr:<owner/repo#n>".into());
        }
        let number: u32 = num
            .trim()
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .ok_or("pr link number must be a positive integer")?;
        return Ok(Link::Pr {
            repo: repo.into(),
            number,
            seen: PrSeen::Unknown,
            seen_at: 0,
        });
    }
    if let Some(path) = spec.strip_prefix("file:") {
        let path = path.trim();
        if path.is_empty() {
            return Err("file link requires a path".into());
        }
        return Ok(Link::File {
            path: PathBuf::from(path),
        });
    }
    if let Some(url) = spec.strip_prefix("url:") {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("url link must start with http:// or https://".into());
        }
        return Ok(Link::Url {
            url: redact::redact_url(url),
        });
    }
    Err("link target must be pr:<owner/repo#n>, file:<path>, or url:<url>".into())
}

/// Parses `task new --ref <path|url>` into a `Link`.
pub fn parse_ref_link(spec: &str) -> Result<Link, String> {
    if has_control_chars(spec) {
        return Err("link target must not contain control characters".into());
    }
    let spec = spec.trim();
    if spec.is_empty() {
        return Err("--ref requires a file path or URL".into());
    }
    if spec.starts_with("pr:") || spec.starts_with("file:") || spec.starts_with("url:") {
        return parse_link(spec);
    }
    if spec.starts_with("http://") || spec.starts_with("https://") {
        return Ok(Link::Url {
            url: redact::redact_url(spec),
        });
    }
    Ok(Link::File {
        path: PathBuf::from(spec),
    })
}

/// Dispatches M2 Work Item operations (`ITEM_OPS`), off the registry lock.
pub(crate) fn serve_item_op(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    caller: super::ops::By<'_>,
    ask: TaskAsk,
) -> crate::api::Response {
    let now = crate::queue::now_ms();
    let (home, who) = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        (sessions.home().to_path_buf(), caller.who(&sessions, &ask)?)
    };
    let ledger = Ledger::open(&home);
    let ctx = TaskContext {
        registry,
        home: &home,
        ledger: &ledger,
    };
    match ask.operation.as_str() {
        "settle" => op_settle(registry, &home, &ledger, &who, &ask, now),
        "note" => super::card::op_note(ctx, &who, &ask),
        "wait" => op_wait(ctx, &who, &ask, now),
        "resume" => op_resume(registry, &home, &ledger, &who, &ask, now),
        "ask" => op_ask(ctx, &who, &ask, now),
        "answer" => op_answer(registry, &home, &ledger, &who, &ask, now),
        "link" => op_link(ctx, &who, &ask, now),
        "unlink" => op_unlink(ctx, &who, &ask, now),
        "take" => op_take(ctx, &who, &ask, now),
        "hand" => op_hand(ctx, &who, &ask, now),
        "profile" => op_profile(ctx, &who, &ask),
        "policy" => op_policy(ctx, &who, &ask),
        "work" => op_work(ctx, &who, &ask, now),
        "review" => super::review::op_review(registry, &home, &who, &ask, now),
        "prove" => super::close::op_prove(registry, &home, &ledger, &who, &ask, now),
        _ => Err("unknown task operation".into()),
    }
}

/// `task new` with additive `--parent`, `--ref`, `--request` (atomically idempotent by `request_id` per place).
pub(crate) fn create_task(
    ctx: TaskContext<'_>,
    who: &Who,
    ask: &TaskAsk,
    orderer: &str,
    now: u64,
) -> Result<Vec<Task>, String> {
    if !who.decides {
        return Err("only the coordinator of a place or the user may make a task".into());
    }
    let place = who
        .place
        .as_deref()
        .ok_or("name the project with --project")?;
    let params = ask.item.as_ref();
    let request_id = params.and_then(|p| p.request_id.as_deref());
    if request_id.is_some_and(|r| r.trim().starts_with("road-idea:")) {
        return Err("request id prefix road-idea: is reserved for plan ideas".into());
    }
    let ref_link = match params.and_then(|p| p.reference.as_deref()) {
        Some(r) => Some(parse_ref_link(r)?),
        None => None,
    };
    let (task, _) = ctx.ledger.make_item(
        place,
        who.lead.as_deref(),
        &ask.text,
        &ask.accept,
        false,
        Some(NewItem {
            parent: params.and_then(|p| p.parent.as_deref()),
            ref_link,
            request_id,
            after: &ask.after,
            orderer,
            work: who.work(ask),
            words: Some(super::card::Said {
                ctx,
                who,
                item: params.map(|p| &**p),
            }),
        }),
        now,
    )?;
    Ok(vec![task])
}

/// MF-3 (K8, §4.2 U6): `follows` names an earlier seat of the same task, not the seat itself, and one that no longer
/// runs (`busy`: live or unknown). Following a live seat would collapse it into a newer, stopped one; a seat that
/// already follows one keeps it.
pub(crate) fn check_follows(
    task: &Task,
    session: &str,
    follows: Option<&str>,
    busy: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let Some(f) = follows.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    if f == session || !task.seats.iter().any(|s| s.session == f) {
        return Err(format!(
            "--follows {f}: name an earlier seat of task {} other than this one",
            task.id
        ));
    }
    if busy(f) {
        return Err(format!(
            "--follows {f}: that seat still runs (or its state is unknown); stop it first"
        ));
    }
    if task
        .seats
        .iter()
        .any(|s| s.session == session && s.follows.as_deref().is_some_and(|o| o != f))
    {
        return Err(format!("session {session} already follows another seat"));
    }
    Ok(())
}

/// Matches a task by short id (`t5`) or dated plan key (`t5@<created>`).
pub(super) fn matches_task_id(t: &Task, id: &str) -> bool {
    t.id == id
        || id
            .split_once('@')
            .is_some_and(|(short, at)| t.id == short && t.created.to_string() == at)
}

/// Resolves the worktree for `task assign`: one already attached to `task`, or (for the owner only,
/// e.g. a session started from a plan card in a new worktree) an unowned live worktree of
/// `task.place` — either recorded in `worktrees.json` or verified on disk as a linked git worktree
/// of `task.place` (e.g. a `--worktree` start before adoption). Any worktree of another open task
/// is refused.
pub(super) fn assign_worktree(
    ctx: TaskContext<'_>,
    who: &Who,
    task: &Task,
    cwd: Option<&Path>,
    writes: bool,
) -> Result<Option<PathBuf>, String> {
    let Some(cwd) = cwd else {
        return Ok(None);
    };
    if let Some(wt) = task.worktrees.iter().find(|w| **w == cwd) {
        return Ok(Some(wt.clone()));
    }
    if let Some(other) = ctx.ledger.of_worktree(cwd)?.filter(|o| o.id != task.id) {
        return Err(format!(
            "this worktree belongs to open task {} ({})",
            other.id, other.title
        ));
    }
    if !writes || who.session.is_some() || cwd == task.place {
        return Ok(None);
    }
    let recorded = {
        let sessions = ctx
            .registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        sessions
            .recorded_worktree(cwd)
            .map(|w| w.project == task.place && !w.missing)
    };
    let ok = match recorded {
        Some(ok) => ok,
        None => crate::worktree_clean::linked_git_worktree(cwd)
            .is_some_and(|(_, parent)| parent == task.place),
    };
    if !ok {
        return Ok(None);
    }
    Ok(Some(cwd.to_path_buf()))
}

pub(super) struct SeatStamp {
    pub(super) follows: Option<String>,
    pub(super) keep_open: bool,
    pub(super) briefed_by: BriefBy,
    pub(super) attach_worktree: bool,
    pub(super) lines: Option<ItemParams>,
}

/// Builds the M2 seat metadata stamped atomically with `task assign`.
pub(super) fn seat_stamp(
    who: &Who,
    ask: &TaskAsk,
    keep_open_launched: bool,
    writes: bool,
) -> SeatStamp {
    let follows = ask
        .item
        .as_ref()
        .and_then(|p| p.follows.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    SeatStamp {
        follows,
        keep_open: keep_open_launched || ask.item.as_ref().is_some_and(|p| p.keep_open),
        briefed_by: match &who.session {
            None => BriefBy::Owner,
            Some(s) => BriefBy::Session(s.clone()),
        },
        attach_worktree: who.session.is_none() && writes,
        lines: ask.item.as_deref().filter(|p| p.has_lines()).cloned(),
    }
}

/// K5 verdict authority invariant (§2.2): true only when all 5 rules hold.
pub fn may_verdict(
    task: &Task,
    seat: &Seat,
    sessions: &crate::sessions::Sessions,
    is_lead: bool,
) -> Result<(), String> {
    if is_lead {
        return Err("this session is the place's coordinator or the task's lead: its review would be its own; another session reviews it".into());
    }
    if seat.writes || !seat.counts_as_verdict() {
        return Err(format!(
            "only a reviewer seat of task {} that is not the bot that wrote it reviews it (a \
             read-only seat: `nunchiro task staff <id> Reviewer` starts one)",
            task.id
        ));
    }
    let index: HashMap<&str, (usize, &Seat)> = task
        .seats
        .iter()
        .enumerate()
        .map(|(i, s)| (s.session.as_str(), (i, s)))
        .collect();
    let root = lineage_root(seat.session.as_str(), &index);
    let lineage_wrote = task
        .seats
        .iter()
        .any(|s| s.writes && lineage_root(s.session.as_str(), &index) == root);
    if lineage_wrote
        || task.writer_facts.iter().any(|w| {
            w.session == root
                || w.root == root
                || w.session == seat.session
                || seat.bot.is_some() && w.bot == seat.bot
        })
    {
        return Err(format!(
            "a seat whose lineage held write capability on task {} cannot record a verdict",
            task.id
        ));
    }
    let writers: Vec<&str> = task
        .seats
        .iter()
        .filter(|s| s.writes)
        .map(|s| s.session.as_str())
        .collect();
    if let Some(BriefBy::Session(briefer)) = &seat.briefed_by
        && (writers.contains(&briefer.as_str())
            || task.writer_facts.iter().any(|w| &w.session == briefer))
    {
        return Err(format!(
            "a seat briefed by a writer of task {} cannot record a verdict; use `nunchiro task review {}`",
            task.id, task.id
        ));
    }
    let place = Ledger::open(sessions.home()).try_place(&task.place)?;
    crate::sessions::launch_plan::verify_reviewer(sessions, task, seat, &place)?;
    let same_bot = seat.bot.is_some() && task.seats.iter().any(|w| w.writes && w.bot == seat.bot);
    let own = if seat.briefed_by == Some(BriefBy::Core) {
        same_bot
    } else {
        super::record::own_work(task, seat, sessions)
    };
    if own {
        return Err(format!(
            "only a reviewer seat of task {} that is not the bot that wrote it reviews it (a \
             read-only seat: `nunchiro task staff <id> Reviewer` starts one)",
            task.id
        ));
    }
    Ok(())
}

/// Checks verdict authority for `ops::serve`'s `pass | changes` arm.
pub(crate) fn check_verdict<G: std::ops::Deref<Target = crate::sessions::Sessions>>(
    task: &Task,
    who: &Who,
    lock: &dyn Fn() -> Result<G, String>,
    leads_it: &dyn Fn(&Task, &str) -> Result<bool, String>,
) -> Result<(String, bool), String> {
    let Some(session) = &who.session else {
        return Ok(("user".to_string(), false));
    };
    let is_lead = leads_it(task, session)?;
    let Some(seat) = task.seats.iter().find(|s| s.session == *session) else {
        if is_lead {
            return Err("this session is the place's coordinator or the task's lead: its review would be its own; another session reviews it".into());
        }
        return Err(format!(
            "only a reviewer seat of task {} that is not the bot that wrote it reviews it (a \
             read-only seat: `nunchiro task staff <id> Reviewer` starts one)",
            task.id
        ));
    };
    let sessions = lock()?;
    may_verdict(task, seat, &sessions, is_lead)?;
    Ok((session.clone(), false))
}

pub(super) fn resolve_item_pub(
    ledger: &Ledger,
    who: &Who,
    id: &Option<String>,
    allow_seat_default: bool,
) -> Result<Task, String> {
    resolve_item(ledger, who, id, allow_seat_default)
}

pub(super) fn require_open_participant_pub(
    task: &Task,
    who: &Who,
    verb: &str,
) -> Result<(), String> {
    require_open_participant(task, who, verb)
}

pub(super) fn resolve_item(
    ledger: &Ledger,
    who: &Who,
    id: &Option<String>,
    allow_seat_default: bool,
) -> Result<Task, String> {
    let mine = |t: &Task| who.place.as_ref().is_none_or(|p| *p == t.place);
    if allow_seat_default
        && id.is_none()
        && let Some(session) = &who.session
    {
        return ledger
            .of_seat(session)
            .filter(mine)
            .ok_or_else(|| "this session is no seat of a task of its place; name the task".into());
    }
    let id = id
        .as_deref()
        .ok_or("name the task: its id is in `nunchiro task list`")?;
    ledger
        .list()?
        .into_iter()
        .find(|t| matches_task_id(t, id) && mine(t))
        .ok_or_else(|| format!("no task {id} in this place"))
}

fn require_open_participant(task: &Task, who: &Who, verb: &str) -> Result<(), String> {
    if task.closed.is_some() {
        return Err(format!("task {} is closed", task.id));
    }
    let is_seat = who
        .session
        .as_ref()
        .is_some_and(|s| task.seats.iter().any(|seat| seat.session == *s));
    if who.decides || is_seat {
        Ok(())
    } else {
        Err(format!(
            "only a seat of task {}, the place coordinator, or the owner may {verb}",
            task.id
        ))
    }
}

pub(super) fn reply_task(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: Task,
) -> crate::api::Response {
    crate::events::tasks(&task.place);
    Ok(crate::api::Reply::Tasks {
        tasks: views(registry, home, vec![task], true)?,
        place: None,
    })
}

fn op_settle(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    who: &Who,
    ask: &TaskAsk,
    now: u64,
) -> crate::api::Response {
    let task = resolve_item(ledger, who, &ask.id, true)?;
    require_open_participant(&task, who, "settle it")?;
    let outcome = ask
        .item
        .as_ref()
        .and_then(|p| p.outcome)
        .ok_or("settle requires --outcome done|failed|blocked")?;
    let req_id = ask
        .item
        .as_ref()
        .and_then(|p| p.request_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let rev = (!task.worktrees.is_empty())
        .then(|| revision_of(&task))
        .flatten();
    let by = who.session.clone().unwrap_or_else(|| "user".into());
    let mut signal = Signal::new(&by, outcome, rev, &ask.text, now);
    signal.request_id = req_id.map(String::from);
    let outcome_word = match outcome {
        SignalOutcome::Done => "done",
        SignalOutcome::Failed => "failed",
        SignalOutcome::Blocked => "blocked",
    };
    let wake_to = wake_target(registry, &task, who.session.as_deref());
    let pen = super::card::hold_lines(
        || {
            registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())
        },
        who,
        ask.item.as_deref(),
    )?;
    let updated = ledger.change_task_with_wakes(&task.id, |t, owed| {
        require_open_participant(t, who, "settle it")?;
        if let Some(rid) = req_id
            && t.signal.as_ref().and_then(|s| s.request_id.as_deref()) == Some(rid)
        {
            super::card::check_replay(&pen, t)?;
            return Ok(false);
        }
        super::card::write_lines(&pen, t)?;
        let note_part = if signal.note.is_empty() {
            String::new()
        } else {
            format!(": <<<{}>>>", super::review::fence_text(&signal.note))
        };
        t.set_signal(signal.clone());
        t.updated = now;
        if let Some(to) = &wake_to {
            let line = redact::redact_secrets(&format!(
                "task {} settled as {outcome_word} by {}{note_part}",
                t.id, who.name
            ));
            owed.push(OwedWake {
                id: format!("settle-{}-{}", t.id, t.seq),
                to: to.clone(),
                line,
                at: now,
            });
        }
        Ok(true)
    })?;
    drop(pen);
    reply_task(registry, home, updated)
}

fn wake_target(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    task: &Task,
    caller_session: Option<&str>,
) -> Option<String> {
    let sessions = registry.lock().ok()?;
    let target = lead_seat(&sessions, task)?;
    (caller_session != Some(target.as_str())).then_some(target)
}

/// The seat that hears a task's news: its place's coordinator, else its lead (their live session when one runs).
fn lead_seat(sessions: &crate::sessions::Sessions, task: &Task) -> Option<String> {
    let key = sessions
        .coordinator_key(&task.place)
        .or_else(|| task.lead.clone())?;
    sessions
        .seat_in(&key, &task.place)
        .or_else(|| sessions.seat_bot(&key).is_none().then_some(key))
}

/// SF-3: who hears the owner's answer to an ask: its asker, but an ask the policy raised (`policy:<place>`, no
/// session) goes to the task's lead seat (`lead`, read before the ledger write), or to no one.
pub(super) fn answer_wake_to(by: &str, lead: Option<&String>) -> Option<String> {
    match by {
        "user" => None,
        by if by == "core" || by.starts_with("policy:") => lead.cloned(),
        by => Some(by.to_string()),
    }
}

fn op_wait(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk, now: u64) -> crate::api::Response {
    let task = resolve_item(ctx.ledger, who, &ask.id, false)?;
    require_open_participant(&task, who, "mark it waiting")?;
    let on = ask
        .item
        .as_ref()
        .and_then(|p| p.wait_on.clone())
        .ok_or("wait requires --on pr:<n>|item:<id>|until:<time>|other")?;
    if let WaitOn::Item(ref other) = on
        && other == &task.id
    {
        return Err("an item cannot wait on itself".into());
    }
    let by = who.session.clone().unwrap_or_else(|| "user".into());
    let wait = Wait::new(on, &ask.text, by, now)?;
    let said = super::card::Said {
        ctx,
        who,
        item: ask.item.as_deref(),
    };
    let pen = said.hold()?;
    let updated = ctx.ledger.change_task_with_wakes(&task.id, |t, _| {
        require_open_participant(t, who, "mark it waiting")?;
        super::card::write_lines(&pen, t)?;
        t.set_wait(wait.clone())?;
        t.updated = now;
        Ok(true)
    })?;
    drop(pen);
    reply_task(ctx.registry, ctx.home, updated)
}

fn op_resume(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    who: &Who,
    ask: &TaskAsk,
    now: u64,
) -> crate::api::Response {
    let task = resolve_item(ledger, who, &ask.id, false)?;
    require_open_participant(&task, who, "resume it")?;
    let is_owner = who.session.is_none();
    let mut breaker_cleared = false;
    let updated = ledger.change_task_with_wakes(&task.id, |t, _| {
        let mut changed = t.wait.take().is_some();
        // K7 (§2.3): owner explicit resume also resets an open start breaker and clears its ask.
        if is_owner && super::breaker::reset(t) {
            changed = true;
            breaker_cleared = true;
        }
        if !changed {
            return Ok(false);
        }
        t.updated = now;
        t.bump_seq();
        Ok(true)
    })?;
    if breaker_cleared && let Ok(mut sessions) = registry.lock() {
        let _ = sessions.retire_item_ask(&updated.id);
    }
    reply_task(registry, home, updated)
}

fn op_work(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk, now: u64) -> crate::api::Response {
    if !who.decides {
        return Err(
            "only the coordinator of a place or the user may change the kind of work".into(),
        );
    }
    let task = resolve_item(ctx.ledger, who, &ask.id, false)?;
    let set = |s: &mut Stored| {
        let at = s.tasks.iter().position(|t| t.id == task.id);
        let at = at.ok_or_else(|| format!("no task {}", task.id))?;
        let above = super::work::of(&s.tasks, s.tasks[at].parent.as_deref());
        let t = &mut s.tasks[at];
        if t.closed.is_some() {
            return Err(format!("task {} is closed", t.id));
        }
        let owner = who.session.is_none();
        let work = Work::change(t.work.as_ref(), &ask.text, owner, above.as_ref())?;
        if t.work.as_ref() == Some(&work) {
            return Ok(((), false));
        }
        t.work = Some(work);
        t.updated = now;
        Ok(((), true))
    };
    let updated = ctx
        .ledger
        .change_then(set, |s, ()| task_by_id(s, &task.id))?;
    if who.session.is_none()
        && let Some(old) = task.work.as_ref().filter(|old| !old.by_owner)
        && updated.work.as_ref().is_some_and(|new| new.row != old.row)
    {
        super::results::corrected(ctx.home, &old.row);
    }
    reply_task(ctx.registry, ctx.home, updated)
}

fn op_ask(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk, now: u64) -> crate::api::Response {
    let TaskContext {
        registry,
        home,
        ledger,
    } = ctx;
    let updated = store_ask(registry, ledger, who, ask, false, now)?;
    reply_task(registry, home, updated)
}

/// Stores the question on the item and shows it to the owner. `keep_open`: refused while another question is open,
/// read under the ledger's lock, since two threads of the core ask. Builds no reply: that would read git.
pub(crate) fn store_ask(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    ledger: &Ledger,
    who: &Who,
    ask: &TaskAsk,
    keep_open: bool,
    now: u64,
) -> Result<Task, String> {
    let task = resolve_item(ledger, who, &ask.id, false)?;
    require_open_participant(&task, who, "ask the owner on it")?;
    let by = who.session.clone().unwrap_or_else(|| "user".into());
    let ask_id = format!("ask-{}", crate::store::new_id()?);
    let item_ask = Ask::new(ask_id, &ask.text, ask.accept.clone(), &by, now)?;
    let pen = super::card::hold_lines(
        || {
            registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())
        },
        who,
        ask.item.as_deref(),
    )?;
    let updated = ledger.change_task_with_wakes(&task.id, |t, _| {
        require_open_participant(t, who, "ask the owner on it")?;
        if keep_open && t.ask.is_some() {
            return Err("a question is open already".into());
        }
        super::card::write_lines(&pen, t)?;
        t.set_ask(item_ask.clone())?;
        let stored = t.ask.as_mut().unwrap();
        stored.conversation.clone_from(&who.conversation);
        t.updated = now;
        Ok(true)
    })?;
    drop(pen);
    if let Some(saved_ask) = &updated.ask {
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        // Read again under this lock: the user may have answered it, and another thread shown a newer question, whose
        // card this one would replace. When the read fails, it is shown: a stored question must not stay unseen.
        let held = |t: &Task| (t.ask.as_ref()).is_some_and(|open| open.id == saved_ask.id);
        if ledger.list().map_or(true, |all| all.iter().any(held)) {
            sessions.ask_item(&by, &updated, saved_ask)?;
        }
    }
    Ok(updated)
}

/// What the words of a question bring from outside: the mark its card took when it was asked, else the asker's own.
fn answer_source(
    sessions: &Sessions,
    task: &str,
    ask_id: &str,
    by: Option<&str>,
) -> Option<crate::team::Source> {
    let marked = sessions
        .queue
        .card_of_ask(task, ask_id)
        .and_then(|id| sessions.queue.owner_decision(id))
        .and_then(|item| match item.owner {
            Some(OwnerAsk::ItemAsk { source, .. }) => source.or(item.after_reading),
            _ => None,
        });
    marked.or_else(|| by.and_then(|by| question_source(sessions, by)))
}

/// The core stopped after it stored the answer and before the task took it: the task takes it now, as `op_answer`
/// does. A question that is no longer open has its answer on the card already.
pub(crate) fn take_stored_answer(
    sessions: &Sessions,
    task: &str,
    ask: &Ask,
    answer: &str,
) -> Result<(), String> {
    let outside = answer_source(sessions, task, &ask.id, Some(&ask.by));
    let now = crate::queue::now_ms();
    let take = |t: &mut Task, _: &mut Vec<OwedWake>| {
        let Some(open) = t.ask.take_if(|open| open.id == ask.id) else {
            return Ok(false);
        };
        card::save_answer(t, &open, answer, now, outside);
        t.updated = now;
        t.bump_seq();
        Ok(true)
    };
    Ledger::open(sessions.home())
        .change_task_with_wakes(task, take)
        .map(drop)
}

fn op_answer(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    who: &Who,
    ask: &TaskAsk,
    now: u64,
) -> crate::api::Response {
    if who.session.is_some() {
        return Err("only the user may answer an item question".into());
    }
    let task = resolve_item(ledger, who, &ask.id, false)?;
    let ask_id = ask
        .item
        .as_ref()
        .and_then(|p| p.ask_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let unseen = |c: char| c.is_control() || crate::board::rights::hidden(c);
    let answer = review::masked(&redact::shown(&ask.text)).replace(unseen, " ");
    let answer = redact::redact_secrets(&answer).trim().to_string(); // as `item_answer`
    if let Some(ask_id) = ask_id.filter(|id| id.starts_with(crate::room::LEAD_FIRST)) {
        if answer.chars().count() > crate::queue::DENY_NOTE_MAX {
            return Err(
                "an answer holds at most 500 characters: write it to a file and send the path"
                    .into(),
            );
        }
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        let card = sessions.queue.card_of_ask(&task.id, ask_id);
        let item = card.map(String::from).ok_or_else(|| {
            format!(
                "item_changed: no question {ask_id} waits for you on task {}",
                task.id
            )
        })?;
        let answer = crate::queue::Answer::ChooseWith {
            index: 0,
            text: answer,
        };
        let request = crate::api::ApprovalReq::Answer {
            item,
            answer,
            confirmed: true,
        };
        sessions.handle(request.into())?;
        drop(sessions);
        return reply_task(registry, home, task);
    }
    let ask_id = ask_id.ok_or("answer requires --ask <ask-id>")?;
    if answer.is_empty() {
        return Err("an answer requires non-empty text".into());
    }
    let current = task.ask.as_ref();
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let outside = answer_source(&sessions, &task.id, ask_id, current.map(|a| a.by.as_str()));
    let lead = lead_seat(&sessions, &task);
    let _lock = task_answers::lock(home)?;
    let updated = ledger.change_task_with_wakes(&task.id, |t, owed| {
        if t.closed.is_some() {
            return Err(format!("task {} is closed", t.id));
        }
        let Some(open) = t.ask.as_ref() else {
            return Err(format!("item_changed: task {} has no open ask", t.id));
        };
        if open.id != ask_id || current.is_none_or(|a| a.id != open.id) {
            return Err(format!(
                "item_changed: ask {ask_id} is stale; current ask is {}",
                open.id
            ));
        }
        let stored = task_answers::save(home, t, open, &answer)?;
        let open = t.ask.take().unwrap();
        card::save_answer(t, &open, &ask.text, now, outside);
        if open.id.starts_with("breaker-") {
            super::breaker::reset(t);
        }
        t.updated = now;
        t.bump_seq();
        if !stored && let Some(to) = answer_wake_to(&open.by, lead.as_ref()) {
            owed.push(OwedWake {
                id: format!("answer-{}-{}", t.id, open.id),
                to,
                line: format!("Owner answered ask {} on task {}: {answer}", open.id, t.id),
                at: now,
            });
        }
        Ok(true)
    })?;
    drop(_lock);
    let _ = sessions.retire_item_ask(&updated.id);
    drop(sessions);
    reply_task(registry, home, updated)
}

fn op_link(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk, now: u64) -> crate::api::Response {
    let task = resolve_item(ctx.ledger, who, &ask.id, false)?;
    require_open_participant(&task, who, "add a link to it")?;
    let link = match ask.item.as_ref().and_then(|p| p.link.clone()) {
        Some(link) => {
            validate_link(&link)?;
            link
        }
        None => parse_link(&ask.text)?,
    };
    let updated = ctx.ledger.change_task_with_wakes(&task.id, |t, _| {
        let changed = t.add_link(link.clone())?;
        if changed {
            t.updated = now;
        }
        Ok(changed)
    })?;
    reply_task(ctx.registry, ctx.home, updated)
}

fn op_unlink(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk, now: u64) -> crate::api::Response {
    let task = resolve_item(ctx.ledger, who, &ask.id, false)?;
    require_open_participant(&task, who, "remove a link from it")?;
    let index = ask
        .item
        .as_ref()
        .and_then(|p| p.link_index)
        .or_else(|| ask.text.trim().parse::<usize>().ok())
        .filter(|&n| n >= 1)
        .ok_or("unlink requires a 1-based link number")?;
    let updated = ctx.ledger.change_task_with_wakes(&task.id, |t, _| {
        if index > t.links.len() {
            return Err(format!(
                "task {} has {} link(s); cannot unlink #{index}",
                t.id,
                t.links.len()
            ));
        }
        t.links.remove(index - 1);
        t.updated = now;
        t.bump_seq();
        Ok(true)
    })?;
    reply_task(ctx.registry, ctx.home, updated)
}

fn op_take(
    TaskContext {
        registry,
        home,
        ledger,
    }: TaskContext<'_>,
    who: &Who,
    ask: &TaskAsk,
    now: u64,
) -> crate::api::Response {
    if who.session.is_some() {
        return Err("only the user may take or hand custody of a task".into());
    }
    let task = resolve_item(ledger, who, &ask.id, false)?;
    if task.closed.is_some() {
        return Err(format!("task {} is closed", task.id));
    }
    let notify_to = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        task.seats
            .iter()
            .rev()
            .find(|s| s.writes && sessions.seat_now(&s.session).live)
            .map(|s| s.session.clone())
            .or_else(|| {
                sessions
                    .coordinator_key(&task.place)
                    .and_then(|k| sessions.seat_in(&k, &task.place))
            })
    };
    let updated = ledger.change_task_with_wakes(&task.id, |t, owed| {
        t.custody = Custody {
            holder: CustodyHolder::Owner,
            since: now,
            by: "owner".into(),
        };
        t.updated = now;
        t.bump_seq();
        if let Some(to) = &notify_to {
            owed.push(OwedWake {
                id: format!("take-{}-{}", t.id, t.seq),
                to: to.clone(),
                line: format!("The owner took custody of task {} ({}).", t.id, t.title),
                at: now,
            });
        }
        Ok(true)
    })?;
    reply_task(registry, home, updated)
}

struct HandTarget {
    new_lead: Option<String>,
    wake_to: String,
    by_label: String,
    new_seat: Option<Seat>,
}

fn op_hand(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk, now: u64) -> crate::api::Response {
    let TaskContext {
        registry,
        home,
        ledger,
    } = ctx;
    if who.session.is_some() {
        return Err("only the user may take or hand custody of a task".into());
    }
    let task = resolve_item(ledger, who, &ask.id, false)?;
    if task.closed.is_some() {
        return Err(format!("task {} is closed", task.id));
    }
    let target = ask
        .item
        .as_ref()
        .and_then(|p| p.to.as_deref())
        .or_else(|| (!ask.text.trim().is_empty()).then_some(ask.text.trim()))
        .ok_or("hand requires --to <seat>|<teammate>|new")?;
    let resolved = resolve_hand_target(ctx, &task, target, ask, now)?;
    let links_summary = format_links_brief(&task.links);
    let updated = ledger
        .change_task_with_wakes(&task.id, |t, owed| {
            if let Some(seat) = &resolved.new_seat {
                if t.closed.is_some() || t.seq != task.seq {
                    return Err("task changed during hand-off; try again".into());
                }
                t.seats.push(seat.clone());
            }
            t.custody = Custody {
                holder: CustodyHolder::Agent,
                since: now,
                by: resolved.by_label.clone(),
            };
            if let Some(lead) = &resolved.new_lead {
                t.lead = Some(lead.clone());
            }
            t.updated = now;
            t.bump_seq();
            let line = if links_summary.is_empty() {
                format!("The owner handed task {} ({}) to you.", t.id, t.title)
            } else {
                format!(
                    "The owner handed task {} ({}) to you. Links: {links_summary}",
                    t.id, t.title
                )
            };
            owed.push(OwedWake {
                id: format!("hand-{}-{}", t.id, t.seq),
                to: resolved.wake_to.clone(),
                line: redact::redact_secrets(&line),
                at: now,
            });
            Ok(true)
        })
        .inspect_err(|err| {
            if let Some(seat) = &resolved.new_seat {
                hand_failure(ctx, &task, seat.follows.as_deref(), err);
                writer::rollback(|| registry.lock().ok(), &seat.session);
                ledger.retire_unassigned(&task.id, &seat.session);
            }
        })?;
    reply_task(registry, home, updated)
}

fn resolve_hand_target(
    ctx: TaskContext<'_>,
    task: &Task,
    target: &str,
    ask: &TaskAsk,
    now: u64,
) -> Result<HandTarget, String> {
    let TaskContext { registry, home, .. } = ctx;
    if target == "new" {
        return start_hand_seat(ctx, task, ask, now);
    }
    let team = crate::team::Team::open(home);
    let place_proj = team.place(&task.place);
    if let Ok(all) = team.list()
        && let Some(mate) = all.into_iter().find(|m| {
            m.project == place_proj && (m.id == target || m.name.eq_ignore_ascii_case(target))
        })
    {
        let seat = registry
            .lock()
            .ok()
            .and_then(|s| s.seat_in(&mate.id, &task.place))
            .unwrap_or_else(|| mate.id.clone());
        return Ok(HandTarget {
            new_lead: Some(mate.id.clone()),
            wake_to: seat,
            by_label: mate.id,
            new_seat: None,
        });
    }
    let sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    if let Some(sid) = resolve_seat_in_place(&sessions, target, &task.place) {
        // Task.lead is strictly a teammate id (ledger/item.rs:26); never write a bare session id there.
        let lead_key = sessions.seat_bot(&sid).and_then(|(bot, _)| bot);
        return Ok(HandTarget {
            new_lead: lead_key,
            wake_to: sid.clone(),
            by_label: sid,
            new_seat: None,
        });
    }
    Err(format!(
        "unknown hand target {target:?}: name a live seat, a teammate, or new"
    ))
}

fn hand_failure(ctx: TaskContext<'_>, task: &Task, from: Option<&str>, reason: &str) {
    if let Some(from) = from {
        writer::record_handoff_failure(ctx.ledger, &task.id, &task.place, from, reason);
    }
}

/// Starts a fresh writing Builder seat in the item's place/worktree for `task hand --to new` (§3.6),
/// using the Builder role's default kind (or `--kind` if specified) and place seat permissions.
fn start_hand_seat(
    ctx: TaskContext<'_>,
    task: &Task,
    ask: &TaskAsk,
    now: u64,
) -> Result<HandTarget, String> {
    let TaskContext {
        registry,
        home,
        ledger,
    } = ctx;
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    let follows = writer::hand_writer(&*lock()?, task)?;
    let lead = task.lead.as_deref();
    let lead = lead.and_then(|key| lock().ok()?.legacy_role_seat(key));
    let seats = ledger.try_place(&task.place)?.seats;
    let reply = staff_plan(
        registry,
        home,
        task,
        "Builder",
        task.worktrees.first().cloned(),
        ask.level,
        ask.effort.clone(),
        ask.account.clone(),
        ask.item.as_ref().and_then(|p| p.kind),
        StaffFor::Hand {
            replacing: follows.as_ref(),
        },
    )?;
    let crate::api::Reply::Staff {
        folder,
        session: start,
        receipt,
        level,
        ..
    } = reply
    else {
        return Err("no seat to start".into());
    };
    let reservation = super::staff::take(
        &mut *lock()?,
        receipt.as_deref(),
        None,
        &start,
        folder.as_deref(),
    )?;
    let mut launch =
        writer::hand_launch(&*lock()?, start, follows.as_deref(), task.lead.as_deref())?
            .with_folder(folder.clone());
    // The lead that the staffing read can have ended since.
    launch.limit.lead(&*lock()?, lead.as_deref());
    let mut prepared = writer::prepare_hand_launch(super::staff::attach(launch, reservation)?)?;
    if let Some(from) = &follows {
        writer::check_hand_launch(&mut *lock()?, task, Some(from), &seats, &mut prepared, true)?;
        writer::stop_hand_writer(registry, task, from)?;
    }
    let mut start = || -> Result<_, String> {
        let mut sessions = lock()?;
        writer::check_hand_launch(
            &mut sessions,
            task,
            follows.as_deref(),
            &seats,
            &mut prepared,
            false,
        )?;
        let lead_seat = task
            .lead
            .as_deref()
            .and_then(|l| sessions.legacy_role_seat(l));
        let session = if let Some(old) = follows.as_deref() {
            prepared.limit.lead(&sessions, lead_seat.as_deref());
            prepared.replace(&mut sessions, old)?
        } else {
            prepared.name(&sessions, lead_seat.as_deref());
            let session = sessions.start_with_parent(&prepared, lead_seat.as_deref())?;
            if let Some(parent) = lead_seat.as_deref() {
                sessions.set_core_parent(&session.id, parent);
            }
            session
        };
        prepared.committed = true;
        if let Err(err) = sessions.seated(&session.id, level, Some("builder")) {
            drop(sessions);
            writer::rollback(|| registry.lock().ok(), &session.id);
            ledger.retire_unassigned(&task.id, &session.id);
            return Err(err);
        }
        let known = sessions.seat_bot(&session.id);
        Ok((session, known))
    };
    let (session, known) =
        start().inspect_err(|err| hand_failure(ctx, task, follows.as_deref(), err))?;
    Ok(build_hand_target(session, known, folder, follows, now))
}

fn build_hand_target(
    session: crate::api::Session,
    known: Option<(Option<String>, String)>,
    folder: Option<PathBuf>,
    follows: Option<String>,
    now: u64,
) -> HandTarget {
    let seat = Seat {
        session: session.id.clone(),
        name: session.label.clone(),
        role: "builder".into(),
        writes: true,
        briefed: true,
        worktree: folder,
        at: now,
        bot: known.as_ref().and_then(|k| k.0.clone()),
        family: known.map(|k| k.1),
        kind: Some(session.kind),
        follows,
        brief_delivery: None,
        briefed_by: Some(BriefBy::Owner),
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    };
    HandTarget {
        new_lead: None,
        wake_to: session.id.clone(),
        by_label: session.id,
        new_seat: Some(seat),
    }
}

fn format_links_brief(links: &[Link]) -> String {
    links
        .iter()
        .map(|l| match l {
            Link::Pr { repo, number, .. } => format!("pr:{repo}#{number}"),
            Link::File { path } => format!("file:{}", path.display()),
            Link::Url { url } => url.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The watch that refuses by time runs (`orch.kernel` is not off).
fn watch_on(ctx: TaskContext<'_>) -> Result<bool, String> {
    let sessions = ctx
        .registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let kernel = sessions.feature::<String>(crate::liveness::shadow::FEATURE);
    Ok(crate::liveness::shadow::on(kernel.as_deref()))
}

/// `task profile interactive --project DIR`: clears what an older version stored of a work mode. The owner's alone.
fn op_profile(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk) -> crate::api::Response {
    if who.session.is_some() {
        return Err(RULES_USER_ONLY.into());
    }
    if ask.text.trim() != "interactive" {
        return Err("Work modes are gone. The only word is interactive: it clears an old mode of this project.".into());
    }
    let place = who
        .place
        .as_deref()
        .ok_or("name the project with --project")?;
    let watch = watch_on(ctx)?;
    let was = ctx.ledger.change(|s| {
        let current = s.places.get(place).cloned().unwrap_or_default();
        if current.profile.is_none() && current.policy.is_empty() {
            return Ok((None, false));
        }
        let next = crate::policy::run::without_mode(&current);
        s.places.insert(place.to_path_buf(), next);
        Ok((Some(current), true))
    })?;
    let Some(was) = was else {
        return Ok(crate::api::Reply::Text {
            text: "This project has no old mode.".into(),
        });
    };
    crate::events::tasks(place);
    Ok(crate::api::Reply::Text {
        text: crate::policy::run::cleared(&was, watch),
    })
}

/// `task policy list [--project DIR]`: the refusal time and the proof rule in force at one place, or at every place with
/// stored rules. The owner's alone, as every rule of a place.
fn op_policy(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk) -> crate::api::Response {
    if who.session.is_some() {
        return Err(RULES_USER_ONLY.into());
    }
    if ask.text.trim() != "list" {
        return Err("policy takes list: nunchiro task policy list [--project DIR]".into());
    }
    let watch = watch_on(ctx)?;
    let places = match &who.place {
        Some(p) => vec![(p.clone(), ctx.ledger.try_place(p)?)],
        None => ctx.ledger.places()?,
    };
    Ok(crate::api::Reply::Text {
        text: crate::policy::run::listing(&places, watch),
    })
}

/// The words of the owner's answer to an item question: an option by its index (`Choose`), the owner's own words
/// (`ChooseWith`, any index: the words are the answer), or the legacy yes (the first option) and no.
pub(crate) fn item_answer(
    options: &[String],
    answer: &crate::queue::Answer,
) -> Result<String, String> {
    let text = match answer {
        crate::queue::Answer::AllowOnce => options
            .first()
            .cloned()
            .unwrap_or_else(|| "approved".into()),
        crate::queue::Answer::Deny => "declined".into(),
        Answer::DenyWith { text } | Answer::ChooseWith { text, .. } => {
            crate::queue::deny_note(&review::masked(&redact::shown(text)))
        }
        crate::queue::Answer::Choose { index } => {
            options.get(*index).cloned().ok_or("no such option")?
        }
        crate::queue::Answer::AllowAlways => {
            return Err("an item question takes an option or your own words".into());
        }
    };
    if text.is_empty() {
        return Err("an answer requires non-empty text".into());
    }
    Ok(redact::redact_secrets(&text).trim().to_string())
}

pub(crate) fn answer_item_ask(
    sessions: &mut crate::sessions::Sessions,
    decision_id: &str,
    answer: &crate::queue::Answer,
) -> Result<Option<crate::api::Reply>, String> {
    let Some(item) = sessions.queue.owner_decision(decision_id) else {
        return Ok(None);
    };
    let Some(OwnerAsk::ItemAsk {
        task,
        ask_id,
        options,
        by,
        source,
        ..
    }) = item.owner
    else {
        return Ok(None);
    };
    let answer_clean = item_answer(&options, answer)?;
    let raw = match answer {
        Answer::DenyWith { text } | Answer::ChooseWith { text, .. } => text,
        _ => &answer_clean,
    };
    let outside = source
        .or(item.after_reading)
        .or_else(|| question_source(sessions, &by));
    let now = crate::queue::now_ms();
    let ledger = Ledger::open(sessions.home());
    let lead = ledger
        .list()?
        .into_iter()
        .find(|t| t.id == task)
        .and_then(|t| lead_seat(sessions, &t));
    let _lock = task_answers::lock(sessions.home())?;
    let mut still_open = false;
    let updated = ledger.change_task_with_wakes(&task, |t, owed| {
        if let Some(open) = &t.ask
            && open.id == ask_id
            && t.closed.is_none()
        {
            let stored = task_answers::save(sessions.home(), t, open, &answer_clean)?;
            still_open = true;
            let open = t.ask.take().unwrap();
            card::save_answer(t, &open, raw, now, outside);
            if open.id.starts_with("breaker-") {
                super::breaker::reset(t);
            }
            t.updated = now;
            t.bump_seq();
            if !stored && let Some(to) = answer_wake_to(&open.by, lead.as_ref()) {
                owed.push(OwedWake {
                    id: format!("answer-{}-{}", t.id, open.id),
                    to,
                    line: format!(
                        "Owner answered ask {} on task {}: {answer_clean}",
                        open.id, t.id
                    ),
                    at: now,
                });
            }
            return Ok(true);
        }
        Ok(false)
    })?;
    // Answered or not, the card of a question that is no longer open goes; the owner is told, so the words they typed
    // are not dropped without a word.
    sessions.queue.answer_owner(|i| i.id == decision_id)?;
    crate::events::tasks(&updated.place);
    if !still_open {
        return Err("this question is no longer open".into());
    }
    Ok(Some(crate::api::Reply::Ack))
}

/// Inputs needed to derive a Work Item's §3.3 status uniformly across `task show` and the Board.
#[derive(Debug, Clone)]
pub(crate) struct DeriveFacts<'a> {
    pub blockers: &'a [Blocker],
    pub seat_needs_you: bool,
    pub merging: bool,
    pub any_working: bool,
    pub writer_working: bool,
    pub writer_live: bool,
    pub writer_unsettled: bool,
    /// The reviewer of an open review of the present files (`round::open`), as its session is now.
    pub reviewer: Option<Reviewer>,
    pub in_review: bool,
    pub review_stale: bool,
    pub lead_wait: bool,
}
pub(crate) const LEAD_WAIT: &str = "waits for its Lead";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reviewer {
    Working,
    Resting,
    Stopped,
}

/// Unified derived §3.3 status, explanation, next actor, and optional wait note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DerivedStatus {
    pub status: &'static str,
    pub why: String,
    pub next_actor: &'static str,
    /// The one word of `View.waits_for`.
    pub waits_for: &'static str,
    pub wait_note: Option<String>,
    pub lead_wait: bool,
}

/// Derives a Work Item's status in exact §3.3 priority order:
/// `done`/`dropped` -> `needs_you` -> `waiting` -> `working` -> `review` -> `planned`.
pub(crate) fn derive_item_status(task: &Task, facts: &DeriveFacts<'_>) -> DerivedStatus {
    if let Some(c) = &task.closed {
        let status = if c.how == "dropped" {
            "dropped"
        } else {
            "done"
        };
        return DerivedStatus {
            status,
            why: format!("closed ({})", c.how),
            next_actor: "none",
            waits_for: "none",
            wait_note: None,
            lead_wait: false,
        };
    }
    let owner_held = task.custody.holder == CustodyHolder::Owner;
    let held = |word| if owner_held { "owner" } else { word };
    if let Some(why) = needs_you_why(task, facts) {
        return DerivedStatus {
            status: "needs_you",
            why,
            next_actor: "owner",
            waits_for: "owner",
            wait_note: None,
            lead_wait: false,
        };
    }
    // The pass of an earlier review does not speak for the files of an open one.
    let old_pass = facts.review_stale || facts.reviewer.is_some();
    if let Some((why, note, on)) = derive_wait(task, facts.blockers, old_pass) {
        return DerivedStatus {
            status: "waiting",
            why,
            next_actor: held("external"),
            waits_for: held(on),
            wait_note: Some(note),
            lead_wait: false,
        };
    }
    if facts.lead_wait {
        return DerivedStatus {
            status: "waiting",
            why: LEAD_WAIT.into(),
            next_actor: "coordinator",
            waits_for: "lead",
            wait_note: Some(LEAD_WAIT.into()),
            lead_wait: true,
        };
    }
    // Between the brief and the verdict it is in review, whether the reviewer works or rests; a writer at work goes first.
    let reviewer = facts.reviewer.filter(|_| !facts.writer_working);
    if reviewer.is_none() && (facts.any_working || facts.writer_unsettled) {
        let why = if owner_held {
            "owner custody"
        } else if facts.any_working {
            "writer working"
        } else {
            "writer resting, unsettled"
        };
        return DerivedStatus {
            status: "working",
            why: why.into(),
            next_actor: held("writer"),
            waits_for: held("writer"),
            wait_note: None,
            lead_wait: false,
        };
    }
    // Asked changes go to a writer that is there: a normal step, no stop.
    let changes = !facts.review_stale && changes_asked(task) && facts.writer_live;
    let next = if changes { "writer" } else { "lead" };
    if facts.in_review || reviewer.is_some() {
        return DerivedStatus {
            status: "review",
            why: match reviewer {
                Some(Reviewer::Working) => "reviewer working, no verdict yet".into(),
                Some(Reviewer::Resting) => "reviewer resting, no verdict yet".into(),
                Some(Reviewer::Stopped) => "reviewer stopped with no verdict".into(),
                None if facts.review_stale => "review out of date".into(),
                None => review_why(task),
            },
            next_actor: held("coordinator"),
            waits_for: held(match reviewer {
                Some(Reviewer::Working | Reviewer::Resting) => "reviewer",
                _ => next,
            }),
            wait_note: None,
            lead_wait: false,
        };
    }
    DerivedStatus {
        status: "planned",
        why: if owner_held {
            "owner custody".into()
        } else {
            "no seat worked yet".into()
        },
        next_actor: held("coordinator"),
        waits_for: held(next),
        wait_note: None,
        lead_wait: false,
    }
}

/// Changes were asked, and the writer has not reported since.
fn changes_asked(task: &Task) -> bool {
    task.review
        .as_ref()
        .is_some_and(|r| !r.pass && task.signal.as_ref().is_none_or(|s| s.at <= r.at))
}

fn needs_you_why(task: &Task, facts: &DeriveFacts<'_>) -> Option<String> {
    let dropped = facts.blockers.iter().find(|b| b.dropped);
    if task.ask.is_some() {
        Some("open owner ask".into())
    } else if task.watch.breaker_open {
        Some("start breaker open".into())
    } else if facts.merging {
        Some("merge approval pending".into())
    } else if let Some(b) = dropped {
        Some(format!(
            "blocker {} {}",
            b.id,
            if b.stage == "missing" {
                "is missing"
            } else {
                "was dropped"
            }
        ))
    } else if facts.seat_needs_you {
        Some("seat needs decision".into())
    } else {
        None
    }
}

/// Why it waits, the note, and whether on another `task` or an outside `event`.
fn derive_wait(
    task: &Task,
    blks: &[Blocker],
    review_stale: bool,
) -> Option<(String, String, &'static str)> {
    if let Some(w) = &task.wait {
        let on = match w.on {
            WaitOn::Item(_) => "task",
            _ => "event",
        };
        return Some((format!("waiting: {}", w.note), w.note.clone(), on));
    }
    let open: Vec<&str> = blks
        .iter()
        .filter(|b| !b.dropped)
        .map(|b| b.id.as_str())
        .collect();
    if !open.is_empty() {
        let ids = open.join(", ");
        return Some((format!("blocked by {ids}"), format!("after {ids}"), "task"));
    }
    if task.review.as_ref().is_some_and(|r| r.pass)
        && !review_stale
        && let Some(num) = task.links.iter().find_map(|l| match l {
            Link::Pr {
                number,
                seen: PrSeen::Open | PrSeen::Draft,
                ..
            } => Some(*number),
            _ => None,
        })
    {
        return Some((
            format!("PR #{num} checks pending"),
            format!("PR #{num} checks"),
            "event",
        ));
    }
    None
}

fn review_why(task: &Task) -> String {
    if let Some(r) = &task.review {
        if r.pass {
            return if task.merge.is_some() {
                "merge approved".into()
            } else {
                "approved, awaiting merge".into()
            };
        }
        return "changes requested".into();
    }
    if let Some(sig) = &task.signal {
        let word = match sig.outcome {
            SignalOutcome::Done => "done",
            SignalOutcome::Failed => "failed",
            SignalOutcome::Blocked => "blocked",
        };
        return format!("settled as {word}");
    }
    "ready for review".into()
}

/// Enriches `View` rows with derived M2 `status`, `why`, `next_actor`, and collapsed `workers`.
pub(crate) fn enrich_views(views: &mut [View], now: &BTreeMap<String, SeatNow>) {
    for v in views {
        let collapsed = workers(&v.task, |sid| worker_state(now.get(sid)));
        let derived = derive_status_and_actor(v, now);
        v.status = Some(derived.status.to_string());
        v.why = Some(derived.why);
        v.next_actor = Some(derived.next_actor.to_string());
        v.waits_for = Some(derived.waits_for.to_string());
        v.workers = collapsed;
    }
}

pub(super) fn worker_state(now: Option<&SeatNow>) -> WorkerState {
    match now {
        Some(n) if n.live => WorkerState::Working,
        Some(n) if n.state == "failed" => WorkerState::Failed,
        Some(n) if n.state == "exited" => WorkerState::Completed,
        Some(n) if n.state == "lost" => WorkerState::Unknown,
        Some(n) if n.state == "closed" => WorkerState::Stopped,
        _ => WorkerState::Missing,
    }
}

fn derive_status_and_actor(v: &View, now: &BTreeMap<String, SeatNow>) -> DerivedStatus {
    let t = &v.task;
    let settled = t.signal.is_some() || t.review.is_some();
    let seat_needs_you = v.state == "needs"
        || t.seats.iter().any(|s| {
            now.get(&s.session).is_some_and(|n| {
                n.state == "failed" || (n.live && matches!(n.state, "question" | "permission"))
            })
        });
    let works = |s: &Seat| (now.get(&s.session)).is_some_and(|n| n.live && n.state == "working");
    let lives = |s: &Seat| now.get(&s.session).is_some_and(|n| n.live);
    let writer_live = t.seats.iter().any(|s| s.writes && lives(s));
    let reviewer = super::round::open(t)
        .filter(|_| t.closed.is_none() && !super::round::stale(t))
        .map(|s| match lives(s) {
            true if works(s) => Reviewer::Working,
            true => Reviewer::Resting,
            false => Reviewer::Stopped,
        });
    let any_working = v.state == "working";
    let writer_unsettled = writer_live && !settled;
    let any_seat_worked = t.seats.iter().any(|s| {
        !now.get(&s.session)
            .is_some_and(|n| n.live && n.state == "idle")
    });
    let in_review = settled
        || matches!(
            v.state.as_str(),
            "review" | "changes" | "approved" | "merge"
        )
        || any_seat_worked;
    derive_item_status(
        t,
        &DeriveFacts {
            blockers: &v.blockers,
            seat_needs_you,
            merging: false,
            any_working,
            writer_working: t.seats.iter().any(|s| s.writes && works(s)),
            writer_live,
            writer_unsettled,
            reviewer,
            in_review,
            review_stale: v.stale,
            lead_wait: !any_working
                && t.seats.iter().any(|s| {
                    now.get(&s.session)
                        .is_some_and(|n| n.live && n.state == "asks_lead")
                }),
        },
    )
}

#[cfg(test)]
#[path = "profile_clear_tests.rs"]
mod profile_clear_tests;
