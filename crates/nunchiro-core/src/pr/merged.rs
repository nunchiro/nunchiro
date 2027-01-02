//! The last commits of a repository's merged pull requests, for the proof of merged work (`worktree_clean::trunk`).
//! `gh` is asked ten minutes apart while the core runs, for a repository the window shows (`trunk::prove`); the answer
//! stays in memory and makes no repository known to `pr_live`, so it allows no merge and adds nothing to the PR list.
use crate::pr_live;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(600);

/// A pull request's last commit, and its number.
pub(crate) type Heads = HashMap<String, u64>;

#[derive(Default)]
struct Kept {
    /// By the branch that the pull requests were merged into.
    heads: HashMap<String, Heads>,
    next: Option<Instant>,
}
/// By `owner/repo` in lower case, as `github_repo` gives it.
type Answers = HashMap<String, Kept>;
static KEPT: LazyLock<Mutex<Answers>> = LazyLock::new(Default::default);
fn kept() -> MutexGuard<'static, Answers> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// What GitHub answered last about the pull requests merged into `base`; nothing while live status is off.
pub(crate) fn heads(repo: &str, base: &str) -> Heads {
    let on = pr_live::on();
    let mut kept = kept();
    if !on {
        kept.values_mut().for_each(|k| k.heads.clear()); // the ten minutes still count
    }
    let answer = kept.get(repo).and_then(|k| k.heads.get(base));
    answer.cloned().unwrap_or_default()
}

/// Asks off the caller's thread, when it is time, the window may, and both parts of `owner/repo` are plain names.
pub(crate) fn ask(repo: &str) {
    let plain = |(owner, name)| pr_live::piece(owner) && pr_live::piece(name);
    let plain = repo.split_once('/').is_some_and(plain);
    if !plain || !pr_live::may_ask() || !due(&mut kept(), repo, Instant::now()) {
        return;
    }
    let repo = repo.to_string();
    std::thread::spawn(move || {
        let answer = pr_live::run_gh(&argv(&repo), TIMEOUT).and_then(|out| parse(&repo, &out));
        match answer {
            Ok((heads, merges)) => {
                kept().entry(repo).or_default().heads = heads;
                pr_live::tell_merges(merges);
            }
            Err(e) => eprintln!("merged pull requests of {repo}: {e}"),
        }
    });
}

/// Whether `repo` may be asked about now; its ten minutes then start. At most `MAX_REPOS` repositories have theirs
/// running: one more waits until one of them ends.
fn due(kept: &mut Answers, repo: &str, now: Instant) -> bool {
    let runs = |k: &Kept| k.next.is_some_and(|at| now < at);
    let full = kept.values().filter(|k| runs(k)).count() >= pr_live::MAX_REPOS;
    let due = !full && !kept.get(repo).is_some_and(runs);
    if due {
        kept.entry(repo.into()).or_default().next = Some(now + EVERY);
    }
    due
}

/// The question names the repository; the branch is compared on this Mac (`heads`).
fn argv(repo: &str) -> Vec<String> {
    let repo = [pr_live::HOST, "/", repo].concat();
    let fields = "number,url,state,baseRefName,headRefOid,mergeCommit,mergedAt";
    [
        "pr", "list", "--repo", &repo, "--state", "merged", "--limit", "300", "--json", fields,
    ]
    .map(String::from)
    .to_vec()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    number: u64,
    url: String,
    state: String,
    base_ref_name: String,
    head_ref_oid: String,
    merge_commit: Option<Commit>,
    merged_at: Option<String>,
}
#[derive(Deserialize)]
struct Commit {
    oid: String,
}

/// The heads by base branch, and the facts of each merge for the history.
fn parse(repo: &str, stdout: &[u8]) -> Result<(HashMap<String, Heads>, Vec<Value>), String> {
    let rows: Vec<Row> =
        serde_json::from_slice(stdout).map_err(|_| "gh output is not a PR list")?;
    let ours = |r: &Row| {
        let link = format!("https://github.com/{repo}/pull/{}", r.number);
        r.state == "MERGED"
            && super::head_ok(&r.head_ref_oid)
            && pr_live::clean_url(&r.url).is_some_and(|u| u.eq_ignore_ascii_case(&link))
    };
    let (mut heads, mut merges) = (HashMap::<String, Heads>::new(), vec![]);
    for r in rows.into_iter().filter(ours) {
        let commit = r.merge_commit.as_ref().map(|c| c.oid.as_str());
        let facts = [Some(&*r.base_ref_name), commit, r.merged_at.as_deref()];
        merges.push(pr_live::merge_of(repo, r.number, facts));
        let base = heads.entry(r.base_ref_name).or_default();
        base.insert(r.head_ref_oid, r.number);
    }
    Ok((heads, merges))
}

#[cfg(test)]
#[path = "merged_tests.rs"]
mod tests;
