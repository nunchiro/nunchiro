//! The last commits of a repository's merged pull requests, for the proof of merged work (`worktree_clean::trunk`).
//! `gh` is asked ten minutes apart while the core runs, for a repository the window shows (`trunk::prove`); the answer
//! stays in memory and makes no repository known to `pr_live`, so it allows no merge and adds nothing to the PR list.
use crate::pr_live;
use serde::Deserialize;
use std::{
    collections::{BTreeSet, HashMap},
    sync::{LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(600);

/// A pull request's last commit, and its number.
pub(crate) type Heads = HashMap<String, u64>;

#[derive(Default)]
struct Kept {
    heads: Heads,
    next: Option<Instant>,
}
/// `owner/repo` in lower case, as GitHub ignores the case, and default branch.
type Key = (String, String);
type Answers = HashMap<Key, Kept>;
static KEPT: LazyLock<Mutex<Answers>> = LazyLock::new(Default::default);
fn kept() -> MutexGuard<'static, Answers> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// What GitHub answered last; nothing while live status is off.
pub(crate) fn heads(repo: &str, base: &str) -> Heads {
    let on = pr_live::on();
    let mut kept = kept();
    if !on {
        kept.values_mut().for_each(|k| k.heads.clear()); // the ten minutes still count
    }
    let answer = kept.get(&key(repo, base));
    answer.map(|k| k.heads.clone()).unwrap_or_default()
}

/// Asks off the caller's thread, when it is time, the window may, and both parts of `owner/repo` are plain names.
pub(crate) fn ask(repo: &str, base: &str) {
    let key = key(repo, base);
    let plain = |(owner, name)| pr_live::piece(owner) && pr_live::piece(name);
    let plain = repo.split_once('/').is_some_and(plain);
    if !plain || !pr_live::may_ask() || !due(&mut kept(), &key, Instant::now()) {
        return;
    }
    std::thread::spawn(move || {
        let answer = pr_live::run_gh(&argv(&key.0, &key.1), TIMEOUT)
            .and_then(|out| parse(&key.0, &key.1, &out));
        match answer {
            Ok(heads) => kept().entry(key).or_default().heads = heads,
            Err(e) => eprintln!("merged pull requests of {}: {e}", key.0),
        }
    });
}

fn key(repo: &str, base: &str) -> Key {
    (repo.to_ascii_lowercase(), base.into())
}

/// Whether `key` may be asked now; its ten minutes then start. They count for the repository, whatever its base, and
/// at most `MAX_REPOS` repositories have theirs running: one more waits until one of them ends.
fn due(kept: &mut Answers, key: &Key, now: Instant) -> bool {
    let running = kept
        .iter()
        .filter(|(_, k)| k.next.is_some_and(|at| now < at));
    let repos: BTreeSet<&str> = running.map(|((repo, _), _)| repo.as_str()).collect();
    let due = repos.len() < pr_live::MAX_REPOS && !repos.contains(key.0.as_str());
    if due {
        kept.entry(key.clone()).or_default().next = Some(now + EVERY);
    }
    due
}

fn argv(repo: &str, base: &str) -> Vec<String> {
    let repo = [pr_live::HOST, "/", repo].concat();
    let fields = "number,url,state,baseRefName,headRefOid";
    [
        "pr", "list", "--repo", &repo, "--state", "merged", "--base", base, "--limit", "300",
        "--json", fields,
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
}

fn parse(repo: &str, base: &str, stdout: &[u8]) -> Result<Heads, String> {
    let rows: Vec<Row> =
        serde_json::from_slice(stdout).map_err(|_| "gh output is not a PR list")?;
    let ours = |r: &Row| {
        let link = format!("https://github.com/{repo}/pull/{}", r.number);
        r.state == "MERGED"
            && r.base_ref_name == base
            && super::head_ok(&r.head_ref_oid)
            && pr_live::clean_url(&r.url).is_some_and(|u| u.eq_ignore_ascii_case(&link))
    };
    let rows = rows.into_iter().filter(ours);
    Ok(rows.map(|r| (r.head_ref_oid, r.number)).collect())
}

#[cfg(test)]
#[path = "merged_tests.rs"]
mod tests;
