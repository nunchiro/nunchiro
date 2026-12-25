//! The last commits of a repository's merged pull requests, for the proof of merged work (`worktree_clean::trunk`).
//! `gh` is asked at most every ten minutes, and only for a repository the window shows; the answer stays in memory.
use crate::pr_live;
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(600);
const AFTER_ERROR: Duration = Duration::from_secs(300);

/// A pull request's last commit, and its number.
pub(crate) type Heads = HashMap<String, u64>;

#[derive(Default)]
struct Kept {
    heads: Heads,
    next: Option<Instant>,
}
/// By `owner/repo` and default branch.
type Answers = HashMap<(String, String), Kept>;
static KEPT: LazyLock<Mutex<Answers>> = LazyLock::new(Default::default);
fn kept() -> MutexGuard<'static, Answers> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// What GitHub answered last; nothing while live status is off.
pub(crate) fn heads(repo: &str, base: &str) -> Heads {
    let on = pr_live::on();
    let mut kept = kept();
    if !on {
        kept.clear();
    }
    let answer = kept.get(&(repo.into(), base.into()));
    answer.map(|k| k.heads.clone()).unwrap_or_default()
}

/// Asks off the caller's thread, when it is time and the window may.
pub(crate) fn ask(repo: &str, base: &str) {
    let key = (repo.to_string(), base.to_string());
    if !pr_live::may_ask(repo) || !kept().entry(key.clone()).or_default().due(Instant::now()) {
        return;
    }
    std::thread::spawn(move || {
        let answer = pr_live::run_gh(&argv(&key.0, &key.1), TIMEOUT)
            .and_then(|out| parse(&key.0, &key.1, &out));
        if let Err(e) = &answer {
            eprintln!("merged pull requests of {}: {e}", key.0);
        }
        kept().entry(key).or_default().take(answer, Instant::now());
    });
}

impl Kept {
    fn due(&mut self, now: Instant) -> bool {
        let due = self.next.is_none_or(|at| now >= at);
        if due {
            self.next = Some(now + EVERY);
        }
        due
    }
    fn take(&mut self, answer: Result<Heads, String>, now: Instant) {
        match answer {
            Ok(heads) => self.heads = heads,
            Err(_) => self.next = Some(now + AFTER_ERROR),
        }
    }
}

fn argv(repo: &str, base: &str) -> Vec<String> {
    let fields = "number,url,state,baseRefName,headRefOid";
    [
        "pr", "list", "--repo", repo, "--state", "merged", "--base", base, "--limit", "300",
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
