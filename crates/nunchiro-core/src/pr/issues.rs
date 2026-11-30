//! The PR dialog's Issues tab: the open issues of the repositories the PR list shows (`pr_live::known_repos`: those of
//! PRs an agent opened, the owner pinned or the by-branch lookup found), one issue's text and comments, and the local
//! project whose `origin` is that repository, so the window can start a session on it. Read-only on GitHub: the user's
//! own `gh issue list` and `gh issue view`, cut by `--jq` to the fields shown and parsed into fixed types, as text.
use crate::pr_live;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);
const GIT: Duration = Duration::from_secs(5);
/// Per-repository list length, as the PR list.
const LIST: &str = "30";
const LIST_FIELDS: &str = "number,title,url,author,updatedAt,labels,comments";
const VIEW_FIELDS: &str = "number,title,url,state,author,body,createdAt,labels,comments";

/// One row of the Issues tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Issue {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub updated_at: String,
    pub labels: Vec<String>,
    pub comments: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "IssueComment"))]
pub struct Comment {
    pub at: String,
    pub who: String,
    pub text: String,
}

/// One issue as the view shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct IssueView {
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: String,
    pub author: String,
    /// Cut to 8,000 characters.
    pub body: String,
    pub created_at: String,
    pub labels: Vec<String>,
    /// The last 20, oldest first, each cut to 1,000 characters.
    pub comments: Vec<Comment>,
    /// A known project folder whose `origin` remote is this repository; `None` when none is.
    pub project: Option<String>,
}

/// `(owner, repo, number)` of `https://github.com/<owner>/<repo>/issues/<n>`, nothing more.
pub fn issue_url(url: &str) -> Option<(String, String, u64)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, repo, kind, n) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || kind != "issues" || !pr_live::piece(owner) || !pr_live::piece(repo)
    {
        return None;
    }
    if n.is_empty() || n.len() > 9 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((owner.into(), repo.into(), n.parse().ok()?))
}

/// The repository is one the PR list shows (case as GitHub ignores it).
fn known(owner: &str, repo: &str) -> bool {
    pr_live::known_repos()
        .iter()
        .any(|(o, r)| o.eq_ignore_ascii_case(owner) && r.eq_ignore_ascii_case(repo))
}

pub fn list_argv(owner: &str, repo: &str) -> Vec<String> {
    let jq = r#"[.[]|{number,title,url,author:(.author.login // ""),updatedAt,labels:[(.labels // [])[].name][0:10],comments:((.comments // [])|length)}]"#;
    [
        "issue",
        "list",
        "--repo",
        &format!("{owner}/{repo}"),
        "--state",
        "open",
        "--limit",
        LIST,
        "--json",
        LIST_FIELDS,
        "--jq",
        jq,
    ]
    .map(String::from)
    .to_vec()
}

pub fn view_argv(url: &str) -> Vec<String> {
    let jq = r#"{number,title,url,state,author:(.author.login // ""),body:((.body // "")[0:8000]),createdAt,labels:[(.labels // [])[].name][0:30],comments:[(.comments // [])[]|{at:(.createdAt // ""),who:(.author.login // ""),text:((.body // "")[0:1000])}][-20:]}"#;
    ["issue", "view", url, "--json", VIEW_FIELDS, "--jq", jq]
        .map(String::from)
        .to_vec()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawIssue {
    number: u64,
    title: String,
    url: String,
    author: String,
    updated_at: String,
    labels: Vec<String>,
    comments: u64,
}

/// The rows of `list_argv(owner, repo)`'s stdout; a row whose link is not an issue of that repository is dropped.
pub fn parse_list(owner: &str, repo: &str, stdout: &[u8]) -> Result<Vec<Issue>, String> {
    super::too_big(stdout)?;
    let rows: Vec<RawIssue> =
        serde_json::from_slice(stdout).map_err(|_| "gh output is not an issue list")?;
    Ok(rows
        .into_iter()
        .filter(|r| {
            issue_url(&r.url).is_some_and(|(o, p, n)| {
                o.eq_ignore_ascii_case(owner) && p.eq_ignore_ascii_case(repo) && n == r.number
            })
        })
        .map(|r| Issue {
            repo: format!("{owner}/{repo}"),
            number: r.number,
            title: r.title,
            url: r.url,
            author: r.author,
            updated_at: r.updated_at,
            labels: r.labels,
            comments: r.comments,
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawView {
    number: u64,
    title: String,
    url: String,
    state: String,
    author: String,
    body: String,
    created_at: String,
    labels: Vec<String>,
    comments: Vec<Comment>,
}

/// `view_argv(url)`'s stdout, checked to be the issue asked for.
pub fn parse_view(url: &str, stdout: &[u8]) -> Result<IssueView, String> {
    super::too_big(stdout)?;
    let r: RawView = serde_json::from_slice(stdout).map_err(|_| "gh output is not an issue")?;
    let (owner, repo, number) = issue_url(url).ok_or("not a GitHub issue link")?;
    if r.number != number || issue_url(&r.url) != Some((owner.clone(), repo.clone(), number)) {
        return Err("gh answered another issue".into());
    }
    Ok(IssueView {
        repo: format!("{owner}/{repo}"),
        number,
        title: r.title,
        url: r.url,
        state: r.state,
        author: r.author,
        body: r.body,
        created_at: r.created_at,
        labels: r.labels,
        comments: r.comments,
        project: None,
    })
}

/// The open issues of every repository the PR list shows.
pub(crate) fn list() -> (Vec<Issue>, Option<String>) {
    let (mut issues, mut hint) = (vec![], None);
    for (owner, repo) in pr_live::known_repos() {
        match pr_live::run_gh(&list_argv(&owner, &repo), TIMEOUT)
            .and_then(|out| parse_list(&owner, &repo, &out))
        {
            Ok(rows) => issues.extend(rows),
            Err(e) => hint = Some(e),
        }
    }
    (issues, hint)
}

/// One issue of a repository the PR list shows, with the known project of that repository.
pub(crate) fn view(url: &str, projects: &[PathBuf]) -> Result<IssueView, String> {
    let (owner, repo, _) = issue_url(url).ok_or("not a GitHub issue link")?;
    if !known(&owner, &repo) {
        return Err("not a repository of a PR an agent created or you watch".into());
    }
    let out = pr_live::run_gh(&view_argv(url), TIMEOUT)?;
    let mut issue = parse_view(url, &out)?;
    issue.project = projects
        .iter()
        .find(|p| origin_is(p, &owner, &repo))
        .map(|p| p.display().to_string());
    Ok(issue)
}

/// `dir`'s `origin` remote is github.com/`owner`/`repo`.
fn origin_is(dir: &Path, owner: &str, repo: &str) -> bool {
    crate::process::git_read(dir, &["remote", "get-url", "--", "origin"], GIT)
        .ok()
        .and_then(|o| super::github_repo(String::from_utf8_lossy(&o).trim()))
        .is_some_and(|(o, r)| o.eq_ignore_ascii_case(owner) && r.eq_ignore_ascii_case(repo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_issue_link_is_an_issue() {
        assert_eq!(
            issue_url("https://github.com/acme/app/issues/412"),
            Some(("acme".into(), "app".into(), 412))
        );
        for bad in [
            "https://github.com/acme/app/pull/412",
            "https://github.com/acme/app/issues/412/",
            "https://github.com/acme/app/issues/412#x",
            "https://github.com/acme/app/issues/",
            "https://github.com/acme/app/issues/1234567890",
            "http://github.com/acme/app/issues/1",
            "https://github.com/acme/../issues/1",
            "https://example.com/acme/app/issues/1",
        ] {
            assert_eq!(issue_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_list_keeps_only_issues_of_its_repository() {
        let out = br#"[
          {"number":3,"title":"Crash on start","url":"https://github.com/acme/app/issues/3","author":"amy","updatedAt":"2026-11-01T00:00:00Z","labels":["bug"],"comments":2},
          {"number":4,"title":"elsewhere","url":"https://github.com/evil/app/issues/4","author":"x","updatedAt":"","labels":[],"comments":0},
          {"number":5,"title":"a pull","url":"https://github.com/acme/app/pull/5","author":"x","updatedAt":"","labels":[],"comments":0},
          {"number":6,"title":"number mismatch","url":"https://github.com/acme/app/issues/7","author":"x","updatedAt":"","labels":[],"comments":0}
        ]"#;
        let rows = parse_list("acme", "app", out).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Crash on start");
        assert_eq!(rows[0].repo, "acme/app");
        assert!(parse_list("acme", "app", b"not json").is_err());
    }

    #[test]
    fn a_view_must_be_the_issue_asked_for() {
        let url = "https://github.com/acme/app/issues/3";
        let out = br#"{"number":3,"title":"Crash","url":"https://github.com/acme/app/issues/3","state":"OPEN","author":"amy","body":"<b>x</b>","createdAt":"2026-11-01T00:00:00Z","labels":["bug"],"comments":[{"at":"t","who":"bob","text":"same here"}]}"#;
        let v = parse_view(url, out).unwrap();
        assert_eq!(
            (v.number, v.body.as_str(), v.comments.len()),
            (3, "<b>x</b>", 1)
        );
        assert_eq!(v.project, None);
        let other = String::from_utf8_lossy(out).replace("issues/3", "issues/9");
        assert!(parse_view(url, other.as_bytes()).is_err());
        assert!(parse_view("https://github.com/acme/app/pull/3", out).is_err());
    }

    #[test]
    fn the_argv_is_constants_and_the_checked_repository() {
        let a = list_argv("acme", "app");
        assert_eq!(
            a[..8],
            [
                "issue", "list", "--repo", "acme/app", "--state", "open", "--limit", "30"
            ]
        );
        let v = view_argv("https://github.com/acme/app/issues/3");
        assert_eq!(
            v[..3],
            ["issue", "view", "https://github.com/acme/app/issues/3"]
        );
    }
}
