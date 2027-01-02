//! V2-8c: PR badge tier 2, live PR status through the user's own `gh` (ADR 0001 "outside services" block). Off until
//! the owner turns it on; then, only while the window is in front, every 60 s, one `gh api graphql` run per repository
//! for the PRs an agent created (tier-1 scan) or the owner pinned. `gh` owns auth and host: Nunchiro reads and stores
//! no token. The argument vector is constants plus validated pieces, no interpreter in between; only enum states, a
//! commit id and a URL rebuilt from those pieces reach the window.
use crate::{api::*, chat::pr::PrState, sessions::Sessions};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsString,
    path::Path,
    process::Stdio,
    sync::{LazyLock, Mutex, Once},
    thread,
    time::{Duration, Instant},
};

pub const EVERY: Duration = Duration::from_secs(60);
/// A window heartbeat older than this counts as not in front (the window sends one every 30 s while in front).
pub const STALE: Duration = Duration::from_secs(90);
const TIMEOUT: Duration = Duration::from_secs(15);
const TICK: Duration = Duration::from_secs(2);
/// A repository whose `gh` run failed (or found no gh or no login) waits this long before its next try.
pub const BACKOFF: Duration = Duration::from_secs(300);
/// A closed PR can be reopened: it is re-checked this long after it was last seen closed, inside a due poll (so the
/// MAX_REPOS and PER_REPO caps hold). A slow interval rather than "on the next focus", because the heartbeat carries no
/// focus edge and a window kept in front would otherwise never re-check it.
pub const RECHECK_CLOSED: Duration = Duration::from_secs(600);
const GH: &str = "gh";
const GLAB: &str = "glab";
pub(crate) const HOST: &str = "github.com";
const PULL_HEAD: &str = "https://github.com/";
/// shortcut: PRs past this many per repository are not polled; raise it if someone pins more.
const PER_REPO: usize = 50;
/// Repositories one poll runs `gh` for: 10 a minute is the owner packet's ~600 points an hour.
pub const MAX_REPOS: usize = 10;
/// What the owner may pin in total (stored in settings.json).
pub const MAX_PINNED: usize = 100;
/// Fields asked of each PR; titles and branch names are never asked, so they cannot reach the window.
const FIELDS: &str = "number url state isDraft reviewDecision mergedAt baseRefName mergeCommit{oid} commits(last:1){nodes{commit{oid statusCheckRollup{state}}}}";
/// The user environment `gh` keeps: PATH to find it, HOME for its config and keychain lookup, GH_CONFIG_DIR (and for
/// glab GLAB_CONFIG_DIR) when the user moved its config there. Everything else is cleared: tokens (gh's own login is the only auth), DO_NOT_TRACK
/// (telemetry is turned off explicitly instead), GH_HOST (tier-1 links are github.com only, pinned by `--hostname`).
const KEPT: [&str; 4] = ["PATH", "HOME", "GH_CONFIG_DIR", "GLAB_CONFIG_DIR"];

/// What the window gets for one PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Live {
    pub state: PrState,
    /// `https://github.com/<owner>/<repo>/pull/<n>`, rebuilt from validated pieces.
    pub url: String,
}

/// What the last answer said about one PR, for the card of its task. The checks belong to `head`: both come from one
/// commit of one answer. In memory only, like `Live`, so nothing old stands on a card after a restart or a failed look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PullNow {
    /// Beside its checks and its review, which `PrState` puts into one word with it.
    state: crate::ledger::PrSeen,
    checks: &'static str,
    head: String,
}

type Merges = BTreeMap<(String, u32), Value>;
static MERGES: LazyLock<Mutex<Merges>> = LazyLock::new(Default::default);

/// Each merged pull request that an answer of GitHub named, by `owner/name` in lower case and number. In memory;
/// `database::steps` keeps it with its task.
pub(crate) fn merges() -> Merges {
    MERGES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
/// `stdout`: the answer to `argv(owner, repo, numbers)`.
pub(crate) fn note_merges(owner: &str, repo: &str, numbers: &[u64], stdout: &[u8]) {
    let answer: Value = serde_json::from_slice(stdout).unwrap_or_default();
    for n in numbers {
        let pull = &answer["data"]["repository"][format!("p{n}")];
        let known = |v: &Value| v.as_str().filter(|s| s.len() <= 255).map(String::from);
        let (Some("MERGED"), Some(n), Ok(number)) = (
            pull["state"].as_str(),
            pull["number"].as_u64().filter(|said| said == n),
            u32::try_from(*n),
        ) else {
            continue;
        };
        let name = format!("{owner}/{repo}");
        let merge = serde_json::json!({
            "repo": name,
            "number": n,
            "base": known(&pull["baseRefName"]),
            "merge_commit": known(&pull["mergeCommit"]["oid"]),
            "merged_at": known(&pull["mergedAt"]),
        });
        let mut all = MERGES.lock().unwrap_or_else(|e| e.into_inner());
        all.insert((name.to_lowercase(), number), merge);
    }
}

/// `^[A-Za-z0-9._-]{1,100}$`, not `.`/`..`-shaped and not a leading `-`.
pub(crate) fn piece(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        && !s.starts_with('-')
        && !s.contains("..")
        && s != "."
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Pull {
    pub(crate) owner: String,
    pub(crate) repo: String,
    pub(crate) number: u64,
}
impl Pull {
    /// Only the exact `https://github.com/<owner>/<repo>/pull/<n>` shape tier 1 produces.
    pub(crate) fn parse(url: &str) -> Option<Self> {
        let rest = url.strip_prefix(PULL_HEAD)?;
        let [owner, repo, "pull", n] = rest.split('/').collect::<Vec<_>>()[..] else {
            return None;
        };
        let number = n
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| n.parse::<u64>().ok())??;
        (piece(owner) && piece(repo) && number > 0 && n.len() <= 10).then(|| Self {
            owner: owner.into(),
            repo: repo.into(),
            number,
        })
    }
    fn url(&self) -> String {
        format!(
            "{PULL_HEAD}{}/{}/pull/{}",
            self.owner, self.repo, self.number
        )
    }
}

/// `true` when `url` is a link `Poller` would accept; the window's watch op is refused otherwise.
pub fn valid_url(url: &str) -> bool {
    Pull::parse(url).is_some()
}

/// The `gh` arguments for one repository: constants, the validated pieces as `-f` (raw string, never `@file`)
/// variables and the PR numbers as integers in the query.
pub fn argv(owner: &str, repo: &str, numbers: &[u64]) -> Result<Vec<String>, String> {
    if !piece(owner) || !piece(repo) {
        return Err("invalid repository".into());
    }
    if numbers.is_empty() || numbers.contains(&0) {
        return Err("no pull request numbers".into());
    }
    let pulls: Vec<String> = numbers
        .iter()
        .map(|n| format!("p{n}:pullRequest(number:{n}){{{FIELDS}}}"))
        .collect();
    let query = format!(
        "query=query($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{{}}}}}",
        pulls.join(" ")
    );
    Ok([
        "api",
        "graphql",
        "--hostname",
        HOST,
        "-f",
        &query,
        "-f",
        &format!("owner={owner}"),
        "-f",
        &format!("name={repo}"),
    ]
    .map(String::from)
    .to_vec())
}

/// `gh`'s stdout for `argv(owner, repo, numbers)`: one `Live` per PR whose fields are all known values and whose URL
/// matches its piece; anything else is dropped. Not JSON, cut at the output cap, or no `repository`: an error.
pub fn parse(owner: &str, repo: &str, numbers: &[u64], stdout: &[u8]) -> Result<Vec<Live>, String> {
    let seen = read(owner, repo, numbers, stdout)?;
    Ok(seen.into_iter().map(|(live, _)| live).collect())
}

/// `parse`, and beside each `Live` its `PullNow`: `None` when the answer names no commit.
fn read(owner: &str, repo: &str, numbers: &[u64], stdout: &[u8]) -> Result<Vec<Seen>, String> {
    if stdout.len() >= crate::process::OUTPUT_CAP {
        return Err("gh output too large".into());
    }
    let v: Value = serde_json::from_slice(stdout).map_err(|_| "gh output is not JSON")?;
    let repository = v["data"]["repository"]
        .as_object()
        .ok_or("gh output has no repository")?;
    Ok(numbers
        .iter()
        .filter_map(|&n| {
            let p = repository.get(&format!("p{n}"))?;
            let url = Pull {
                owner: owner.into(),
                repo: repo.into(),
                number: n,
            }
            .url();
            let same =
                p["number"].as_u64() == Some(n) && p["url"].as_str()?.eq_ignore_ascii_case(&url);
            let draft = p["isDraft"].as_bool()?;
            let review = match &p["reviewDecision"] {
                Value::Null => None,
                Value::String(s)
                    if ["APPROVED", "CHANGES_REQUESTED", "REVIEW_REQUIRED"]
                        .contains(&s.as_str()) =>
                {
                    Some(s.as_str())
                }
                _ => return None,
            };
            let commit = &p["commits"]["nodes"][0]["commit"];
            let checks = match &commit["statusCheckRollup"]["state"] {
                Value::Null => None,
                Value::String(s)
                    if ["SUCCESS", "FAILURE", "ERROR", "PENDING", "EXPECTED"]
                        .contains(&s.as_str()) =>
                {
                    Some(s.as_str())
                }
                _ => return None,
            };
            // The order tier 1 reads a `gh pr view` in (chat::pr::state_of).
            let state = match p["state"].as_str()? {
                "MERGED" => PrState::Merged,
                "CLOSED" => PrState::Closed,
                "OPEN" if draft => PrState::Draft,
                "OPEN" if review == Some("APPROVED") => PrState::Approved,
                "OPEN" if matches!(checks, Some("FAILURE" | "ERROR")) => PrState::ChecksFail,
                "OPEN" if checks == Some("SUCCESS") => PrState::ChecksPass,
                "OPEN" => PrState::Open,
                _ => return None,
            };
            let head = commit["oid"].as_str().filter(|id| {
                matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
            });
            let now = head.map(|head| PullNow {
                state: pr_state_to_seen(state),
                checks: match checks {
                    Some("SUCCESS") => "pass",
                    Some("FAILURE" | "ERROR") => "fail",
                    Some(_) => "pending",
                    None => "none",
                },
                head: head.into(),
            });
            same.then_some((Live { state, url }, now))
        })
        .collect())
}

type Seen = (Live, Option<PullNow>);

enum Outcome {
    Live(Vec<Seen>),
    /// No live status at all; the text is the Settings hint.
    Hint(String),
    /// Logged; the last values stay.
    Failed(String),
}

struct Batch {
    owner: String,
    repo: String,
    numbers: Vec<u64>,
}
impl Batch {
    fn urls(&self) -> impl Iterator<Item = String> + '_ {
        self.numbers.iter().map(|&number| {
            Pull {
                owner: self.owner.clone(),
                repo: self.repo.clone(),
                number,
            }
            .url()
        })
    }
    fn run(&self, env: &[(OsString, OsString)]) -> Outcome {
        let args = match argv(&self.owner, &self.repo, &self.numbers) {
            Ok(a) => a,
            Err(e) => return Outcome::Failed(e),
        };
        let out = match gh_output(env, &args, TIMEOUT) {
            Ok(out) => out,
            Err(e) if e.contains("os error 2") => {
                return Outcome::Hint(
                    "gh was not found on PATH; live PR status needs the GitHub CLI.".into(),
                );
            }
            Err(e) => return Outcome::Failed(e),
        };
        // A partial answer (one PR not found) still carries the others.
        if let Ok(live) = read(&self.owner, &self.repo, &self.numbers, &out.stdout) {
            note_merges(&self.owner, &self.repo, &self.numbers, &out.stdout);
            return Outcome::Live(live);
        }
        let err = String::from_utf8_lossy(&out.stderr);
        if out.status.code() == Some(4) || err.contains("gh auth login") {
            return Outcome::Hint("gh is not logged in; run `gh auth login` in a terminal.".into());
        }
        Outcome::Failed(format!("exit {:?}: {err}", out.status.code()))
    }
}

/// `gh` with `args` and only `env` of the user's environment, never prompting: the one spawn here.
fn gh_output(
    env: &[(OsString, OsString)],
    args: &[String],
    timeout: Duration,
) -> Result<std::process::Output, String> {
    gh_output_in(None, env, args, timeout)
}
/// Ticket 373: `gh_output` run in `dir` (the by-branch lookup lets gh find the repository from the worktree's remotes).
fn gh_output_in(
    dir: Option<&Path>,
    env: &[(OsString, OsString)],
    args: &[String],
    timeout: Duration,
) -> Result<std::process::Output, String> {
    gh_output_with(GH, dir, env, args, timeout, None)
}
/// `gh_output_in` with `input` on gh's stdin (`--body-file -`).
fn gh_output_with(
    cli: &str,
    dir: Option<&Path>,
    env: &[(OsString, OsString)],
    args: &[String],
    timeout: Duration,
    input: Option<Vec<u8>>,
) -> Result<std::process::Output, String> {
    let program = crate::process::resolve_program(cli, crate::process::env_path(env));
    let mut c = crate::process::command(program);
    std::os::unix::process::CommandExt::arg0(&mut c, cli); // argv[0] stays the bare name
    if let Some(dir) = dir {
        c.current_dir(dir);
    }
    c.args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        // gh 2.x sends usage telemetry by default; the ADR block allows no data about the user to leave.
        .env("GH_TELEMETRY", "0")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null());
    if cli == GLAB {
        // glab's own: no prompt, no update check, and its usage telemetry off as gh's.
        c.env("GLAB_NO_PROMPT", "1")
            .env("GLAB_CHECK_UPDATE", "false")
            .env("GLAB_SEND_TELEMETRY", "false");
    }
    match input {
        Some(bytes) => crate::process::output_with_input(c, timeout, bytes),
        None => crate::process::output(c, timeout),
    }
}

/// V2.5-8/9: one `gh` run for the PR view, list or merge, with the poller's environment; stdout, or the error
/// text (the not-found and not-logged-in cases worded as the Settings hint).
pub(crate) fn run_gh(args: &[String], timeout: Duration) -> Result<Vec<u8>, String> {
    run_gh_in(None, args, timeout)
}
/// Ticket 373: `run_gh` in `dir`.
pub(crate) fn run_gh_in(
    dir: Option<&Path>,
    args: &[String],
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    run_gh_with(dir, args, timeout, None)
}
/// `run_gh_in` with `input` on gh's stdin.
pub(crate) fn run_gh_with(
    dir: Option<&Path>,
    args: &[String],
    timeout: Duration,
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let env = shared().env.clone();
    let out = gh_output_with(GH, dir, &env, args, timeout, input).map_err(|e| {
        if e.contains("os error 2") {
            "gh was not found on PATH; the PR view needs the GitHub CLI.".to_string()
        } else {
            e
        }
    })?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if out.status.code() == Some(4) || err.contains("gh auth login") {
        return Err("gh is not logged in; run `gh auth login` in a terminal.".into());
    }
    Err(format!("gh failed: {}", masked(&err)))
}

/// An error text of a forge tool. It becomes one line first, so the secret mask reads exactly the text that `excerpt`
/// alone would mask, and the step for the user part of an address can only take away. The excerpt cuts last, so no cut
/// stands inside an address.
fn masked(err: &str) -> String {
    let text = crate::logs::mask(err.replace(['\n', '\r'], " ").as_bytes());
    crate::logs::excerpt(&crate::process::without_userinfo(&String::from_utf8_lossy(
        &text,
    )))
}

/// `run_gh` for `glab` (the Issues tab's GitLab source): stdout, or the error text.
pub(crate) fn run_glab(args: &[String], timeout: Duration) -> Result<Vec<u8>, String> {
    let env = shared().env.clone();
    let out = gh_output_with(GLAB, None, &env, args, timeout, None).map_err(|e| {
        if e.contains("os error 2") {
            "glab was not found on PATH; GitLab issues need the GitLab CLI.".to_string()
        } else {
            e
        }
    })?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if err.contains("glab auth login") {
        return Err("glab is not logged in; run `glab auth login` in a terminal.".into());
    }
    Err(format!("glab failed: {}", masked(&err)))
}

/// The hosts glab is signed in to (Settings › Git's probe), with the environment glab runs get here.
pub(crate) fn glab_hosts() -> Vec<String> {
    let env = shared().env.clone();
    crate::git_providers::glab_hosts(&env)
}

/// V2.5-8/9: the rebuilt link when `url` is a pull link the poller would accept.
pub(crate) fn clean_url(url: &str) -> Option<String> {
    Pull::parse(url).map(|p| p.url())
}

/// V2.5-9: the repositories of the PRs the core knows (agent-created or pinned), at most MAX_REPOS.
pub(crate) fn known_repos() -> Vec<(String, String)> {
    let p = shared();
    let set: BTreeSet<_> = p
        .pinned
        .iter()
        .chain(&p.created)
        .chain(&p.found) // ticket 373: listed and viewed, never merged
        .map(|x| (x.owner.clone(), x.repo.clone()))
        .collect();
    set.into_iter().take(MAX_REPOS).collect()
}

/// V2.5-8/9: `url`'s repository holds a PR an agent created or the owner pinned.
pub(crate) fn known_repo(url: &str) -> bool {
    let Some(pull) = Pull::parse(url) else {
        return false;
    };
    let p = shared();
    p.pinned
        .iter()
        .chain(&p.created)
        .any(|x| x.owner == pull.owner && x.repo == pull.repo)
}

/// Ticket 373 round 2 (owner rule): merge only for this very PR when an agent made it or the owner pinned it; a PR only
/// the by-branch lookup found is never merged, even beside agent PRs in its repository.
pub(crate) fn mergeable(url: &str) -> bool {
    let Some(pull) = Pull::parse(url) else {
        return false;
    };
    let p = shared();
    p.pinned.contains(&pull) || p.created.contains(&pull)
}

/// Ticket 373: `known_repo`, or the repository of a PR the by-branch lookup found. The view and list only: merge keeps
/// to `known_repo`.
pub(crate) fn shown_repo(url: &str) -> bool {
    let Some(pull) = Pull::parse(url) else {
        return false;
    };
    known_repo(url)
        || shared()
            .found
            .iter()
            .any(|x| x.owner == pull.owner && x.repo == pull.repo)
}

pub(crate) fn on() -> bool {
    shared().on
}
/// Whether `gh` may be asked now: live status on, the window in front.
pub(crate) fn may_ask() -> bool {
    shared().in_front(Instant::now())
}

/// V2.5-9: the stored pins, so the list knows repositories before the first poll.
pub(crate) fn sync_pins(on: bool, pinned: &[String]) {
    shared().sync(on, pinned);
}

/// The poll state. `step` runs at most one `gh` on a caller's clock and `tick` a whole poll; the core's thread
/// (`start`) runs `take` and `apply` itself so `gh` runs outside the lock.
pub struct Poller {
    env: Vec<(OsString, OsString)>,
    on: bool,
    pinned: BTreeSet<Pull>,
    created: BTreeSet<Pull>,
    /// Ticket 373: PRs the by-branch lookup found; shown, never polled and never a reason to allow a merge.
    found: BTreeSet<Pull>,
    front: Option<Instant>,
    last: Option<Instant>,
    live: BTreeMap<String, Seen>,
    hint: Option<String>,
    /// The rest of the current poll, one `gh` run each.
    pending: VecDeque<Batch>,
    /// Per repository, the earliest next try after an error.
    backoff: BTreeMap<(String, String), Instant>,
    /// Merged: the state is final, not polled again while the core runs.
    done: BTreeSet<Pull>,
    /// Closed, and when it was last seen so: skipped until RECHECK_CLOSED has passed.
    closed: BTreeMap<Pull, Instant>,
}
impl Poller {
    /// `env` is all `gh` will see of the user's environment.
    pub fn new(env: Vec<(OsString, OsString)>) -> Self {
        Self {
            env,
            on: false,
            pinned: BTreeSet::new(),
            created: BTreeSet::new(),
            found: BTreeSet::new(),
            front: None,
            last: None,
            live: BTreeMap::new(),
            hint: None,
            pending: VecDeque::new(),
            backoff: BTreeMap::new(),
            done: BTreeSet::new(),
            closed: BTreeMap::new(),
        }
    }
    fn from_env() -> Self {
        Self::new(
            KEPT.iter()
                .filter_map(|k| std::env::var_os(k).map(|v| (OsString::from(k), v)))
                // A relative or empty PATH entry would resolve `gh` against the core's working folder.
                .map(|(k, v)| {
                    if k != "PATH" {
                        return (k, v);
                    }
                    let abs = std::env::split_paths(&v).filter(|p| p.is_absolute());
                    (k, std::env::join_paths(abs).unwrap_or_default())
                })
                .collect(),
        )
    }
    /// The stored setting and pins, as the settings store holds them now; invalid links are ignored.
    pub fn sync(&mut self, on: bool, pinned: &[String]) {
        self.on = on;
        self.pinned = pinned.iter().filter_map(|u| Pull::parse(u)).collect();
    }
    /// The PRs an agent created (`chat::pr::created`); kept while the core runs.
    pub fn created(&mut self, urls: impl IntoIterator<Item = String>) {
        // shortcut: links past MAX_PINNED are dropped until the core restarts; agent transcripts are untrusted text.
        for pull in urls.into_iter().filter_map(|u| Pull::parse(&u)) {
            if self.created.len() >= MAX_PINNED {
                break;
            }
            self.created.insert(pull);
        }
    }
    /// The window's heartbeat: `false` (blur, hidden) stops polling at once.
    pub fn front(&mut self, now: Instant, front: bool) {
        self.front = front.then_some(now);
    }
    fn in_front(&self, now: Instant) -> bool {
        let fresh = |t| now.saturating_duration_since(t) < STALE;
        self.on && self.front.is_some_and(fresh)
    }
    pub fn live(&self, url: &str) -> Option<Live> {
        self.seen(url).map(|(live, _)| live.clone())
    }
    fn seen(&self, url: &str) -> Option<&Seen> {
        let pull = Pull::parse(url)?;
        let watched = self.pinned.contains(&pull) || self.created.contains(&pull);
        (self.on && watched).then(|| self.live.get(url))?
    }
    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }
    /// One whole poll on the caller's clock, `gh` runs included; returns the log lines it wrote.
    pub fn tick(&mut self, now: Instant) -> Vec<String> {
        let mut logged = vec![];
        while let Some(lines) = self.step(now) {
            logged.extend(lines);
        }
        logged
    }
    /// At most one `gh` run; `None` when none may start now.
    pub fn step(&mut self, now: Instant) -> Option<Vec<String>> {
        let batch = self.take(now)?;
        let outcome = batch.run(&self.env);
        Some(self.apply(batch, outcome, now))
    }
    /// The next repository to run, checked right before its spawn: the setting on and the window in front, else the
    /// rest of the poll is dropped.
    fn take(&mut self, now: Instant) -> Option<Batch> {
        if !self.in_front(now) {
            self.pending.clear();
            return None;
        }
        if self.pending.is_empty() {
            self.pending = self.due(now);
        }
        self.pending.pop_front()
    }
    /// The batches of a new poll when one is due (and marks it), or none.
    fn due(&mut self, now: Instant) -> VecDeque<Batch> {
        let waited = self
            .last
            .is_none_or(|t| now.saturating_duration_since(t) >= EVERY);
        if !waited {
            return VecDeque::new();
        }
        let mut repos: BTreeMap<(String, String), Vec<u64>> = BTreeMap::new();
        // Pinned first: the owner's own picks win the MAX_REPOS slots over agent-created ones.
        for p in self
            .pinned
            .iter()
            .chain(self.created.difference(&self.pinned))
        {
            let key = (p.owner.clone(), p.repo.clone());
            let waiting = self.backoff.get(&key).is_some_and(|t| now < *t);
            let closed = self
                .closed
                .get(p)
                .is_some_and(|t| now.saturating_duration_since(*t) < RECHECK_CLOSED);
            if self.done.contains(p) || closed || waiting {
                continue;
            }
            if !repos.contains_key(&key) && repos.len() >= MAX_REPOS {
                continue;
            }
            let numbers = repos.entry(key).or_default();
            if numbers.len() < PER_REPO {
                numbers.push(p.number);
            }
        }
        if !repos.is_empty() {
            self.last = Some(now);
        }
        repos
            .into_iter()
            .map(|((owner, repo), numbers)| Batch {
                owner,
                repo,
                numbers,
            })
            .collect()
    }
    fn apply(&mut self, b: Batch, outcome: Outcome, now: Instant) -> Vec<String> {
        let key = (b.owner.clone(), b.repo.clone());
        match outcome {
            Outcome::Live(live) => {
                self.backoff.remove(&key);
                for url in b.urls() {
                    self.live.remove(&url);
                    if let Some(pull) = Pull::parse(&url) {
                        self.closed.remove(&pull);
                    }
                }
                for (l, now_seen) in live {
                    if let Some(pull) = Pull::parse(&l.url) {
                        match l.state {
                            PrState::Merged => {
                                self.done.insert(pull);
                            }
                            PrState::Closed => {
                                self.closed.insert(pull, now);
                            }
                            _ => {}
                        }
                    }
                    self.live.insert(l.url.clone(), (l, now_seen));
                }
                self.hint = None;
                vec![]
            }
            Outcome::Hint(h) => {
                self.backoff.insert(key, now + BACKOFF);
                // A merged PR cannot change back, so its chip stays; every other live state falls back to tier 1.
                self.live.retain(|_, (l, _)| l.state == PrState::Merged);
                self.hint = Some(h);
                vec![]
            }
            Outcome::Failed(e) => {
                self.backoff.insert(key, now + BACKOFF);
                // The chips fall back to tier 1 (with its age) rather than show a stale live state.
                for url in b.urls() {
                    self.live.remove(&url);
                }
                let line = format!("pr_live: gh for {}/{}: {}", b.owner, b.repo, masked(&e));
                eprintln!("{line}");
                vec![line]
            }
        }
    }
}

static SHARED: LazyLock<Mutex<Poller>> = LazyLock::new(|| Mutex::new(Poller::from_env()));
static LEDGER_HOME: LazyLock<Mutex<Option<std::path::PathBuf>>> = LazyLock::new(Default::default);
pub(crate) fn set_home(home: &Path) {
    if let Ok(mut slot) = LEDGER_HOME.lock() {
        *slot = Some(home.to_path_buf());
    }
}
fn shared() -> std::sync::MutexGuard<'static, Poller> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}
/// What the last look said about `number` of `repo` (`owner/name`); it asks for nothing itself.
pub(crate) fn pull_now(repo: &str, number: u32) -> Option<PullNow> {
    let url = format!("{PULL_HEAD}{repo}/pull/{number}");
    shared().seen(&url)?.1.clone()
}
/// The core's poll thread, started by the first heartbeat with the setting on; `gh` runs outside the lock.
fn start() {
    static THREAD: Once = Once::new();
    THREAD.call_once(|| {
        thread::spawn(|| {
            loop {
                // One `gh` at a time; `take` re-checks the setting and the front before each.
                loop {
                    let (batch, env) = {
                        let mut p = shared();
                        match p.take(Instant::now()) {
                            Some(b) => (b, p.env.clone()),
                            None => break,
                        }
                    };
                    let outcome = batch.run(&env);
                    let observed = extract_observed_prs(&outcome);
                    shared().apply(batch, outcome, Instant::now());
                    notify_reopened_prs(&observed);
                }
                thread::sleep(TICK);
            }
        });
    });
}

fn extract_observed_prs(outcome: &Outcome) -> BTreeMap<(String, u32), crate::ledger::PrSeen> {
    let Outcome::Live(live) = outcome else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (item, _) in live {
        if let Some(pull) = Pull::parse(&item.url)
            && let Ok(num) = u32::try_from(pull.number)
        {
            out.insert(
                (format!("{}/{}", pull.owner, pull.repo), num),
                pr_state_to_seen(item.state),
            );
        }
    }
    out
}

fn notify_reopened_prs(observed: &BTreeMap<(String, u32), crate::ledger::PrSeen>) {
    if observed.is_empty() {
        return;
    }
    let home = LEDGER_HOME.lock().ok().and_then(|g| g.clone());
    let Some(home) = home else {
        return;
    };
    let ledger = crate::ledger::Ledger::open(&home);
    let team = crate::team::Team::open(&home);
    let _ = crate::ledger::note_prs_reopened(
        &home,
        observed,
        &|place| {
            ledger
                .coordinator(place)
                .or_else(|| team.lead_of(team.place(place).as_deref()).map(|t| t.id))
        },
        crate::queue::now_ms(),
    );
}

/// Ticket 373: a PR the by-branch lookup found for a worktree's own branch: the PR view and list accept it, merge does
/// not (owner decision 11-10: merge stays with PRs an agent made or the owner pinned).
pub(crate) fn note_found(url: &str) {
    let mut p = shared();
    // shortcut: past MAX_PINNED found links are dropped until the core restarts.
    if let Some(pull) = Pull::parse(url)
        && p.found.len() < MAX_PINNED
    {
        p.found.insert(pull);
    }
}

/// A PR the app created for `session` (the Diff panel's Create PR): it joins the created ones (live status, the PR view,
/// merge) and is that session's chip until its transcript names one. Kept in memory: a core restart drops it.
pub(crate) fn note_made(session: &str, url: &str, draft: bool) {
    note(session, url, draft, None);
}
/// O2-07 Trigger 2 (PR open, §3.2): records the PR in memory (`note_made`) and, when `orch.items != "off"`,
/// attaches `Link::Pr` to the session's open Work Item or creates an observed Work Item (`auto = true`).
pub fn observe_pr_url(
    home: &std::path::Path,
    session: &crate::ledger::ObservedSession,
    url: &str,
    draft: bool,
    now: u64,
) -> Result<Option<crate::ledger::Task>, String> {
    if !crate::ledger::items_enabled(home) {
        return Ok(None);
    }
    let Some(pull) = Pull::parse(url) else {
        return Ok(None);
    };
    let Ok(number) = u32::try_from(pull.number) else {
        return Ok(None);
    };
    let repo = format!("{}/{}", pull.owner, pull.repo);
    let task =
        crate::ledger::Ledger::open(home).observe_pr_open(session, &repo, number, draft, now)?;
    crate::events::tasks(&task.place);
    Ok(Some(task))
}
pub(crate) fn note_made_observed(
    home: &std::path::Path,
    session: Option<&crate::ledger::ObservedSession>,
    session_id: &str,
    url: &str,
    draft: bool,
) {
    note_made(session_id, url, draft);
    if let Some(obs) = session
        && let Err(e) = observe_pr_url(home, obs, url, draft, crate::queue::now_ms())
    {
        eprintln!("pr_live: observed item not updated for PR: {e}");
    }
}
/// `note_made` for a PR found in `agent`'s terminal output (`link_later`): never over a PR the app made itself.
fn note_linked(session: &str, url: &str, draft: bool, agent: String) {
    let app_made = MADE.lock().ok().is_some_and(|m| {
        m.get(session)
            .is_some_and(|(_, _, linked)| linked.is_none())
    });
    if !app_made {
        note(session, url, draft, Some(agent));
    }
}
fn note(session: &str, url: &str, draft: bool, linked: Option<String>) {
    let Some(pull) = Pull::parse(url) else {
        return;
    };
    shared().created.insert(pull.clone());
    if let Ok(mut made) = MADE.lock() {
        // shortcut: past MAX_PINNED sessions the map is emptied; a session's chip then waits for its transcript.
        if made.len() >= MAX_PINNED {
            made.clear();
        }
        made.insert(session.to_string(), (pull.url(), draft, linked));
    }
}
/// Per session: the PR link, whether it is a draft, and the agent whose output it was linked from (`None`: the app made it).
type Made = BTreeMap<String, (String, bool, Option<String>)>;
static MADE: std::sync::LazyLock<Mutex<Made>> = std::sync::LazyLock::new(Default::default);
/// How often one session's terminal output is looked at for a PR link it printed, when the last look found one (its
/// gh check ran).
const LINK_EVERY: Duration = Duration::from_secs(30);
/// When the last look found no PR link (the agent printed none yet), the next look is due this soon: the early look a
/// window makes as a session starts must not hold a link the agent prints a moment later for the whole LINK_EVERY.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// Per session: the last look and how long the next one waits after it.
static LINK_TRIED: std::sync::LazyLock<Mutex<BTreeMap<String, (Instant, Duration)>>> =
    std::sync::LazyLock::new(Default::default);
/// Links looked at in one output.
const LINKS_MAX: usize = 20;

/// The pull request links in terminal `output`, rebuilt from validated pieces, at most `LINKS_MAX`.
pub fn pr_links(output: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(output);
    let mut found: Vec<String> = vec![];
    for (at, _) in text.match_indices(PULL_HEAD) {
        let link: String = text[at..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || "/:._-".contains(*c))
            .collect();
        if let Some(url) = clean_url(link.trim_end_matches(['.', ':']))
            && !found.contains(&url)
        {
            found.push(url);
        }
        if found.len() >= LINKS_MAX {
            break;
        }
    }
    found
}

/// Auto-link (no agent command): a PR link a session's agent printed in its terminal becomes that session's PR once the
/// by-branch lookup (`gh pr view <branch>` in its folder) names that very PR. At most once per `LINK_EVERY` per
/// session, off the caller's thread, and only with live PR status on (outside traffic only then).
/// Whether `session`'s output may be looked at now (at most once per `LINK_EVERY`); a yes counts as the look. The caller
/// asks before it copies the output.
pub(crate) fn link_due(session: &str) -> bool {
    let Ok(mut tried) = LINK_TRIED.lock() else {
        return false;
    };
    if tried
        .get(session)
        .is_some_and(|(t, wait)| t.elapsed() < *wait)
    {
        return false;
    }
    if tried.len() >= MAX_PINNED {
        tried.clear();
    }
    tried.insert(session.to_string(), (Instant::now(), LINK_EVERY));
    true
}

/// The look `link_due` allowed found no PR link: the next one is due after LOOK_AGAIN, not LINK_EVERY.
fn link_none(session: &str) {
    if let Ok(mut tried) = LINK_TRIED.lock()
        && let Some(entry) = tried.get_mut(session)
    {
        entry.1 = LOOK_AGAIN;
    }
}

/// `link_due` said yes: when the branch's own PR (gh, by branch) is one `agent` printed and not the session's PR yet, it
/// becomes the session's PR, also after an earlier linked one (a new PR on another branch).
pub(crate) fn link_later(
    home: std::path::PathBuf,
    obs: Option<crate::ledger::ObservedSession>,
    session: &str,
    agent: String,
    dir: std::path::PathBuf,
    output: &[u8],
) {
    let links = pr_links(output);
    if links.is_empty() {
        link_none(session);
        return;
    }
    let session = session.to_string();
    thread::spawn(move || {
        if let Ok(Some(pr)) = crate::pr::branch_pr(&dir)
            && links.contains(&pr.url)
            && made_chip(&session).is_none_or(|c| c.url != pr.url)
        {
            let draft = pr.state == PrState::Draft;
            note_linked(&session, &pr.url, draft, agent);
            if let Some(obs) = obs.as_ref()
                && let Err(e) = observe_pr_url(&home, obs, &pr.url, draft, crate::queue::now_ms())
            {
                eprintln!("pr_live: observed item not updated for linked PR: {e}");
            }
        }
    });
}

/// The auto-link's input: with no PR chip yet, or one linked from the output, the agent may have opened a new PR (on
/// another branch): with live PR status on, the session's terminal output is looked at; the gh check runs off this thread.
pub(crate) fn link_from_output(
    registry: &Mutex<Sessions>,
    id: &str,
    chip: Option<&crate::chat::pr::PrChip>,
) {
    if chip.is_some_and(|c| c.linked.is_none()) {
        return;
    }
    let Ok(mut sessions) = registry.lock() else {
        return;
    };
    let on = sessions
        .pr_live(None, None, None)
        .is_ok_and(|(on, _, _)| on);
    // The rate limit before the output is copied under the lock.
    if !on || !link_due(id) {
        return;
    }
    let home = sessions.home().to_path_buf();
    let meta = sessions.session_meta(id).ok();
    let agent = meta.as_ref().map(|m| match m.kind {
        AgentKind::Claude => "Claude".to_string(),
        AgentKind::Codex => "Codex".to_string(),
        AgentKind::Acp => m.acp_agent.clone().unwrap_or_else(|| "the agent".into()),
        AgentKind::Shell => "Shell".to_string(),
    });
    let obs = meta.map(|m| crate::ledger::ObservedSession {
        id: m.id,
        label: m.label,
        project: m.project,
        cwd: m.cwd,
        kind: m.kind,
    });
    if let (Some(agent), Some((dir, output))) = (agent, sessions.output_tail(id)) {
        drop(sessions);
        link_later(home, obs, id, agent, dir, &output);
    }
}

/// The chip of the PR the app made for `session`, if any.
pub(crate) fn made_chip(session: &str) -> Option<crate::chat::pr::PrChip> {
    let (url, draft, linked) = MADE.lock().ok()?.get(session)?.clone();
    Some(crate::chat::pr::PrChip {
        state: if draft { PrState::Draft } else { PrState::Open },
        url,
        at: None,
        linked,
    })
}

/// The PRs a session's agent created, from the events the tier-1 chip read scanned.
pub(crate) fn note_created(events: &[Value]) {
    shared().created(crate::chat::pr::created(events));
}

/// The window's `pr_live`, `pr_live_set`, `pr_watch` and `pr_front` ops (window only, see `sessions.rs`).
pub(crate) fn answer(registry: &Mutex<Sessions>, request: Request) -> Response {
    let (url, on, offered, watch, front) = match request {
        Request::PrLive { url } => (url, None, None, None, None),
        Request::PrLiveSet { on, offered } => (None, on, offered, None, None),
        Request::PrWatch { url, on } => {
            if !valid_url(&url) {
                return Err("not a GitHub pull request link".into());
            }
            (Some(url.clone()), None, None, Some((url, on)), None)
        }
        Request::PrFront { front } => (None, None, None, None, Some(front)),
        _ => return Err("not a live PR op".into()),
    };
    let (on, offered, pinned) = {
        let mut s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        set_home(s.home());
        s.pr_live(on, offered, watch)?
    };
    let mut p = shared();
    p.sync(on, &pinned);
    if let Some(front) = front {
        p.front(Instant::now(), front);
        if front && on {
            start();
        }
    }
    Ok(Reply::PrLive {
        on,
        offered,
        watched: url.as_ref().is_some_and(|u| pinned.contains(u)),
        live: url.as_deref().and_then(|u| p.live(u)),
        hint: on.then(|| p.hint().map(String::from)).flatten(),
    })
}

/// Close-guard PR refresh timeout per repository batch (§3.5: 8 s limit).
pub(crate) const CLOSE_GUARD_TIMEOUT: Duration = Duration::from_secs(8);

/// Maps a live `PrState` from `gh` to the persisted `ledger::PrSeen` state (§3.5).
pub(crate) fn pr_state_to_seen(state: PrState) -> crate::ledger::PrSeen {
    match state {
        PrState::Merged => crate::ledger::PrSeen::Merged,
        PrState::Closed => crate::ledger::PrSeen::Closed,
        PrState::Draft => crate::ledger::PrSeen::Draft,
        PrState::Open | PrState::Approved | PrState::ChecksPass | PrState::ChecksFail => {
            crate::ledger::PrSeen::Open
        }
    }
}

type CloseBatchKey = (String, String, Vec<u64>);
type CloseFlightResult = BTreeMap<(String, u32), crate::ledger::PrSeen>;
type CloseFlightSlot = std::sync::Arc<(Mutex<CloseFlight>, std::sync::Condvar)>;
type CloseFlightMap = Mutex<BTreeMap<CloseBatchKey, CloseFlightSlot>>;

/// Single-flight coalescing state for concurrent close-guard `gh` lookups (§3.5).
struct CloseFlight {
    done: bool,
    result: CloseFlightResult,
}

static CLOSE_FLIGHTS: LazyLock<CloseFlightMap> = LazyLock::new(Default::default);

/// Refreshes linked PRs once via the user's `gh` with an 8 s limit, coalescing identical concurrent
/// batches and never holding ledger or registry locks (§3.5). Failed lookups omit their PR from the
/// returned map so callers preserve the last seen state (fail closed).
pub(crate) fn refresh_prs_for_close(links: &[(String, u32)]) -> CloseFlightResult {
    let env = shared().env.clone();
    refresh_close_with(
        links,
        CLOSE_GUARD_TIMEOUT,
        &|owner, repo, numbers, limit| run_close_batch(&env, owner, repo, numbers, limit),
    )
}

/// One batch's `gh` lookup within `limit`: (owner, repo, numbers, limit).
type CloseBatch<'a> = &'a (dyn Fn(&str, &str, &[u64], Duration) -> CloseFlightResult + Sync);

/// SF-4: every repository's batch shares one `total` deadline, so a close waits at most `total` however many
/// repositories its links name; a repository the deadline leaves no time for is omitted (its last seen state stays).
fn refresh_close_with(
    links: &[(String, u32)],
    total: Duration,
    run: CloseBatch,
) -> CloseFlightResult {
    let deadline = Instant::now() + total;
    let mut by_repo: BTreeMap<(String, String), BTreeSet<u64>> = BTreeMap::new();
    for (repo, number) in links {
        if *number == 0 {
            continue;
        }
        if let Some((owner, name)) = repo.split_once('/')
            && piece(owner)
            && piece(name)
        {
            by_repo
                .entry((owner.to_string(), name.to_string()))
                .or_default()
                .insert(u64::from(*number));
        }
    }
    let mut out = CloseFlightResult::new();
    for ((owner, repo), set) in by_repo {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let numbers: Vec<u64> = set.into_iter().take(PER_REPO).collect();
        out.extend(refresh_repo_batch_coalesced(
            owner, repo, numbers, deadline, run,
        ));
    }
    out
}

/// SF-4: the leader's batch ends its flight however it ends, a panic included: the key leaves the map and every
/// follower wakes, or followers of a panicked leader would wait forever.
struct FlightEnd {
    key: CloseBatchKey,
    flight: CloseFlightSlot,
    result: CloseFlightResult,
}

impl Drop for FlightEnd {
    fn drop(&mut self) {
        CLOSE_FLIGHTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
        let (lock, cv) = &*self.flight;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.result = std::mem::take(&mut self.result);
        guard.done = true;
        cv.notify_all();
    }
}

fn refresh_repo_batch_coalesced(
    owner: String,
    repo: String,
    numbers: Vec<u64>,
    deadline: Instant,
    run: CloseBatch,
) -> CloseFlightResult {
    let key = (owner.clone(), repo.clone(), numbers.clone());
    let (flight, leader) = {
        let mut map = CLOSE_FLIGHTS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = map.get(&key) {
            (existing.clone(), false)
        } else {
            let created = std::sync::Arc::new((
                Mutex::new(CloseFlight {
                    done: false,
                    result: BTreeMap::new(),
                }),
                std::sync::Condvar::new(),
            ));
            map.insert(key.clone(), created.clone());
            (created, true)
        }
    };
    if !leader {
        // A follower waits no longer than its own deadline either; what it did not get stays as last seen.
        let (lock, cv) = &*flight;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while !guard.done {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return CloseFlightResult::new();
            }
            guard = cv
                .wait_timeout(guard, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        return guard.result.clone();
    }
    let mut end = FlightEnd {
        key,
        flight,
        result: CloseFlightResult::new(),
    };
    let left = deadline.saturating_duration_since(Instant::now());
    let result = run(&owner, &repo, &numbers, left);
    end.result = result.clone();
    result
}

fn run_close_batch(
    env: &[(OsString, OsString)],
    owner: &str,
    repo: &str,
    numbers: &[u64],
    limit: Duration,
) -> CloseFlightResult {
    let Ok(args) = argv(owner, repo, numbers) else {
        return BTreeMap::new();
    };
    let Ok(out) = gh_output(env, &args, limit) else {
        return BTreeMap::new();
    };
    let Ok(live) = parse(owner, repo, numbers, &out.stdout) else {
        return BTreeMap::new();
    };
    note_merges(owner, repo, numbers, &out.stdout);
    let full_repo = format!("{owner}/{repo}");
    let mut mapped = BTreeMap::new();
    for item in live {
        if let Some(pull) = Pull::parse(&item.url)
            && let Ok(num) = u32::try_from(pull.number)
        {
            mapped.insert((full_repo.clone(), num), pr_state_to_seen(item.state));
        }
    }
    mapped
}

#[cfg(test)]
#[path = "pr_live_tests.rs"]
mod tests;

#[cfg(test)]
mod link_tests {
    use super::*;

    /// SF-4: the repositories of one close share one deadline; a later batch gets only what is left of it.
    #[test]
    fn sf4_close_refresh_shares_one_deadline_across_repositories() {
        let limits = Mutex::new(Vec::new());
        let links: Vec<(String, u32)> = (0..4).map(|i| (format!("sf4-o/r{i}"), 1)).collect();
        let total = Duration::from_millis(400);
        let started = Instant::now();
        refresh_close_with(&links, total, &|_, _, _, limit| {
            limits.lock().unwrap().push(limit);
            std::thread::sleep(Duration::from_millis(150).min(limit));
            BTreeMap::new()
        });
        let limits = limits.into_inner().unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(1000),
            "{limits:?}"
        );
        assert!(limits.iter().all(|l| *l <= total), "{limits:?}");
        assert!(
            limits.len() < 4,
            "SF-4: every batch got a fresh limit: {limits:?}"
        );
    }

    /// SF-4: a leader that panics still ends its flight, so a follower of the same batch returns.
    #[test]
    fn sf4_panicking_leader_releases_its_followers() {
        let links = vec![("sf4-panic/r".to_string(), 7)];
        let (go, ready) = std::sync::mpsc::channel();
        let leader = {
            let links = links.clone();
            std::thread::spawn(move || {
                refresh_close_with(&links, Duration::from_secs(30), &|_, _, _, _| {
                    go.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(200));
                    panic!("gh lookup panicked");
                })
            })
        };
        ready.recv().unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let got = refresh_close_with(&links, Duration::from_secs(30), &|_, _, _, _| {
                BTreeMap::from([(("sf4-panic/r".to_string(), 7), crate::ledger::PrSeen::Open)])
            });
            done.send(got).unwrap();
        });
        assert!(leader.join().is_err());
        let got = finished
            .recv_timeout(Duration::from_secs(5))
            .expect("SF-4: the follower of a panicked leader hangs");
        assert!(got.is_empty() || got.len() == 1);
    }

    #[test]
    fn pr_links_read_terminal_text() {
        let out = b"\x1b[32mhttps://github.com/develku/nunchiro/pull/12\x1b[0m\r\n\
            see https://user:token@github.com/develku/nunchiro/pull/13 and https://github.com/other/thing/pull/7.\n\
            https://github.com/develku/nunchiro/pull/12 again, https://gitlab.com/o/r/pull/1";
        assert_eq!(
            pr_links(out),
            vec![
                "https://github.com/develku/nunchiro/pull/12".to_string(),
                "https://github.com/other/thing/pull/7".to_string(),
            ]
        );
        let many: String = (1..=50)
            .map(|n| format!("https://github.com/o/r/pull/{n} "))
            .collect();
        assert_eq!(pr_links(many.as_bytes()).len(), LINKS_MAX);
    }

    #[test]
    fn link_checks_are_rate_limited_per_session() {
        assert!(link_due("rate-a"));
        assert!(!link_due("rate-a"), "a second look within 30 s");
        assert!(link_due("rate-b"));
    }

    /// A look that finds no PR link waits only LOOK_AGAIN; the 30 s is for the gh check a found link starts.
    #[test]
    fn a_look_with_no_link_comes_back_soon() {
        assert!(link_due("soon-a"));
        link_none("soon-a");
        assert!(!link_due("soon-a"), "not at once");
        std::thread::sleep(LOOK_AGAIN + Duration::from_millis(100));
        assert!(link_due("soon-a"), "again after LOOK_AGAIN");
        assert!(
            !link_due("soon-a"),
            "a look that found a link waits LINK_EVERY"
        );
    }
}
