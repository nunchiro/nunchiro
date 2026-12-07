//! The PR dialog's Issues tab: the open issues of the repositories the PR list shows (`pr_live::known_repos`: those of
//! PRs an agent opened, the owner pinned or the by-branch lookup found), one issue's text and comments, and the local
//! project whose `origin` is that repository, so the window can start a session on it. Read-only on GitHub: the user's
//! own `gh issue list` and `gh issue view`, cut by `--jq` to the fields shown and parsed into fixed types, as text.
//! GitLab, also read only: the open issues of each known project whose `origin` is a GitLab project, by the user's own
//! `glab issue list` and `glab issue view` (`--output json`, GitLab's issue objects), into the same types.
use crate::git_providers::Id;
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
    /// Where the issue lives: `github` or `gitlab`.
    pub source: Id,
    /// `owner/repo`, or the GitLab project path (`group/sub/project`).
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
    pub source: Id,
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

/// GitLab projects listed at most, as the PR list's repositories.
const GITLAB_MAX: usize = 10;

/// A plain DNS host name (no user, port or IP form), as the GitLab remote's host must be.
fn dns_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            (1..=63).contains(&l.len())
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
}

/// The origins glab may read, and a hint for the rest: only hosts `glab auth status` reports signed in, because for any
/// other host glab can send a root-level token from its config to whoever runs that host (an agent can set any
/// `origin`). A `gitlab.*` host not signed in gets the hint; another host (github.com, …) is simply not GitLab here.
fn readable(
    origins: std::collections::BTreeSet<(String, String)>,
    signed: &[String],
) -> (Vec<(String, String)>, Option<String>) {
    let mut hint = None;
    let run = origins
        .into_iter()
        .filter(|(host, _)| {
            let ok = signed.iter().any(|s| s.eq_ignore_ascii_case(host));
            if !ok && (host == "gitlab.com" || host.starts_with("gitlab.")) {
                hint = Some(format!(
                    "glab is not logged in to {host}; run `glab auth login` in a terminal."
                ));
            }
            ok
        })
        .take(GITLAB_MAX)
        .collect();
    (run, hint)
}

/// `(host lowercased, path)` when `path` is `group[/subgroup…]/project` of plain pieces on a GitLab host.
fn gitlab_project(host: &str, path: &str) -> Option<(String, String)> {
    let pieces = path.split('/').count();
    ((2..=20).contains(&pieces) && path.split('/').all(pr_live::piece) && dns_host(host))
        .then(|| (host.to_ascii_lowercase(), path.into()))
}

/// `(host, path)` of a remote in its https, ssh or scp form on a plain host; whether it is GitLab is `readable`'s call.
pub fn gitlab_remote(remote: &str) -> Option<(String, String)> {
    let (host, rest) = match remote
        .strip_prefix("https://")
        .or_else(|| remote.strip_prefix("ssh://git@"))
    {
        Some(r) => r.split_once('/')?,
        None => remote.strip_prefix("git@")?.split_once(':')?,
    };
    let rest = rest.trim_end_matches('/');
    gitlab_project(host, rest.strip_suffix(".git").unwrap_or(rest))
}

/// `(host, path, number)` of `https://<host>/<path>/-/issues/<n>` or `/-/work_items/<n>`, nothing more.
pub fn gitlab_issue_url(url: &str) -> Option<(String, String, u64)> {
    let (host, rest) = url.strip_prefix("https://")?.split_once('/')?;
    let (path, n) = rest
        .split_once("/-/issues/")
        .or_else(|| rest.split_once("/-/work_items/"))?;
    if n.is_empty() || n.len() > 9 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (host, path) = gitlab_project(host, path)?;
    Some((host, path, n.parse().ok()?))
}

fn same_issue(url: &str, host: &str, path: &str, number: u64) -> bool {
    gitlab_issue_url(url)
        .is_some_and(|(h, p, n)| h == host && p.eq_ignore_ascii_case(path) && n == number)
}

/// `-R` takes the project's full URL, so a self-managed host needs no glab default.
pub fn gitlab_list_argv(host: &str, path: &str) -> Vec<String> {
    let repo = format!("https://{host}/{path}");
    [
        "issue",
        "list",
        "-R",
        &repo,
        "--output",
        "json",
        "--per-page",
        LIST,
    ]
    .map(String::from)
    .to_vec()
}

pub fn gitlab_view_argv(host: &str, path: &str, number: u64) -> Vec<String> {
    let (repo, n) = (format!("https://{host}/{path}"), number.to_string());
    // glab --comments reads the oldest notes first, one page.
    // shortcut: past 100 notes the newest are not read; page once someone needs it
    [
        "issue",
        "view",
        &n,
        "-R",
        &repo,
        "--comments",
        "--per-page",
        "100",
        "--output",
        "json",
    ]
    .map(String::from)
    .to_vec()
}

/// The fields read of GitLab's issue object (and, with `--comments`, its `Notes`); `null` reads as empty.
#[derive(Deserialize)]
struct GlIssue {
    iid: u64,
    title: String,
    web_url: String,
    author: Option<GlUser>,
    state: Option<String>,
    description: Option<String>,
    created_at: Option<String>,
    updated_at: Option<String>,
    labels: Option<Vec<String>>,
    user_notes_count: Option<u64>,
    #[serde(rename = "Notes")]
    notes: Option<Vec<GlNote>>,
}
#[derive(Deserialize)]
struct GlUser {
    username: Option<String>,
}
#[derive(Deserialize)]
struct GlNote {
    body: Option<String>,
    author: Option<GlUser>,
    created_at: Option<String>,
    system: Option<bool>,
}

fn who(user: Option<GlUser>) -> String {
    user.and_then(|u| u.username).unwrap_or_default()
}
fn cut(text: Option<String>, chars: usize) -> String {
    text.unwrap_or_default().chars().take(chars).collect()
}

/// The rows of `gitlab_list_argv(host, path)`'s stdout; a row whose link is not an issue of that project is dropped.
pub fn parse_gitlab_list(host: &str, path: &str, stdout: &[u8]) -> Result<Vec<Issue>, String> {
    super::too_big(stdout)?;
    let rows: Vec<GlIssue> =
        serde_json::from_slice(stdout).map_err(|_| "glab output is not an issue list")?;
    Ok(rows
        .into_iter()
        .filter(|r| same_issue(&r.web_url, host, path, r.iid))
        .map(|r| Issue {
            source: Id::Gitlab,
            repo: path.into(),
            number: r.iid,
            title: r.title,
            url: r.web_url,
            author: who(r.author),
            updated_at: r.updated_at.unwrap_or_default(),
            labels: r.labels.unwrap_or_default().into_iter().take(10).collect(),
            comments: r.user_notes_count.unwrap_or(0),
        })
        .collect())
}

/// `gitlab_view_argv`'s stdout for `url`: the issue asked for and the newest 20 of its user comments (no system notes)
/// among the notes glab read, oldest first.
pub fn parse_gitlab_view(url: &str, stdout: &[u8]) -> Result<IssueView, String> {
    super::too_big(stdout)?;
    let r: GlIssue = serde_json::from_slice(stdout).map_err(|_| "glab output is not an issue")?;
    let (host, path, number) = gitlab_issue_url(url).ok_or("not a GitLab issue link")?;
    if r.iid != number || !same_issue(&r.web_url, &host, &path, number) {
        return Err("glab answered another issue".into());
    }
    let mut notes: Vec<GlNote> = r
        .notes
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n.system != Some(true))
        .collect();
    notes.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    let skip = notes.len().saturating_sub(20);
    Ok(IssueView {
        source: Id::Gitlab,
        repo: path,
        number,
        title: r.title,
        url: r.web_url,
        state: r.state.unwrap_or_default(),
        author: who(r.author),
        body: cut(r.description, 8000),
        created_at: r.created_at.unwrap_or_default(),
        labels: r.labels.unwrap_or_default().into_iter().take(30).collect(),
        comments: notes
            .into_iter()
            .skip(skip)
            .map(|n| Comment {
                at: n.created_at.unwrap_or_default(),
                who: who(n.author),
                text: cut(n.body, 1000),
            })
            .collect(),
        project: None,
    })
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
            source: Id::Github,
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
        source: Id::Github,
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

/// The open issues of every repository the PR list shows, and of every GitLab project that is a known project's origin.
pub(crate) fn list(projects: &[PathBuf]) -> (Vec<Issue>, Option<String>) {
    let mut issues = vec![];
    let origins: std::collections::BTreeSet<_> = projects
        .iter()
        .filter_map(|p| origin(p).and_then(|o| gitlab_remote(&o)))
        .collect();
    let signed = if origins.is_empty() {
        vec![]
    } else {
        pr_live::glab_hosts()
    };
    let (gitlab, mut hint) = readable(origins, &signed);
    for (host, path) in gitlab {
        match pr_live::run_glab(&gitlab_list_argv(&host, &path), TIMEOUT)
            .and_then(|out| parse_gitlab_list(&host, &path, &out))
        {
            Ok(rows) => issues.extend(rows),
            Err(e) => hint = Some(e),
        }
    }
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

/// One issue of a repository the PR list shows, or of a known project's GitLab origin, with that project.
pub(crate) fn view(url: &str, projects: &[PathBuf]) -> Result<IssueView, String> {
    if let Some((host, path, number)) = gitlab_issue_url(url) {
        let project = projects
            .iter()
            .find(|p| {
                origin(p)
                    .and_then(|o| gitlab_remote(&o))
                    .is_some_and(|(h, r)| h == host && r.eq_ignore_ascii_case(&path))
            })
            .ok_or("no project here has this GitLab project as its origin")?;
        let origin = [(host.clone(), path.clone())].into_iter().collect();
        if let (run, hint) = readable(origin, &pr_live::glab_hosts())
            && run.is_empty()
        {
            return Err(hint.unwrap_or_else(|| format!("glab is not logged in to {host}")));
        }
        let out = pr_live::run_glab(&gitlab_view_argv(&host, &path, number), TIMEOUT)?;
        let mut issue = parse_gitlab_view(url, &out)?;
        issue.project = Some(project.display().to_string());
        return Ok(issue);
    }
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

fn origin(dir: &Path) -> Option<String> {
    crate::process::git_read(dir, &["remote", "get-url", "--", "origin"], GIT)
        .ok()
        .map(|o| String::from_utf8_lossy(&o).trim().to_string())
}

/// `dir`'s `origin` remote is github.com/`owner`/`repo`.
fn origin_is(dir: &Path, owner: &str, repo: &str) -> bool {
    origin(dir)
        .and_then(|o| super::github_repo(&o))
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
    fn only_a_gitlab_project_remote_is_a_gitlab_origin() {
        for (remote, want) in [
            (
                "https://gitlab.com/acme/app.git",
                ("gitlab.com", "acme/app"),
            ),
            (
                "git@gitlab.com:acme/sub/app.git",
                ("gitlab.com", "acme/sub/app"),
            ),
            (
                "ssh://git@gitlab.example.org/acme/app",
                ("gitlab.example.org", "acme/app"),
            ),
            ("https://GitLab.com/Acme/App/", ("gitlab.com", "Acme/App")),
            (
                "https://code.corp.example/team/app.git",
                ("code.corp.example", "team/app"),
            ),
        ] {
            assert_eq!(
                gitlab_remote(remote),
                Some((want.0.into(), want.1.into())),
                "{remote}"
            );
        }
        for bad in [
            "https://gitlab.com/app",
            "https://gitlab.com/acme/../app",
            "https://gitlab.com/acme/-/app",
            "https://gitlab.com/acme/-app",
            "https://user:pw@gitlab.com/acme/app",
            "https://gitlab.com:8443/acme/app",
            "https://gitlab.com/acme/app?x=1",
            "https://gitlab.com/acme app/x",
            "http://gitlab.com/acme/app",
            "https://gitlab.-x.com/acme/app",
            "https://gitlab/acme/app",
            "git@gitlab.com:--upload-pack=x/app",
        ] {
            assert_eq!(gitlab_remote(bad), None, "{bad}");
        }
    }

    #[test]
    fn glab_runs_only_for_hosts_it_is_signed_in_to() {
        let o = |h: &str, p: &str| (h.to_string(), p.to_string());
        let origins = [
            o("gitlab.com", "acme/app"),
            o("gitlab.attacker.tld", "a/b"),
            o("code.corp.example", "team/app"),
            o("github.com", "x/y"),
        ];
        let signed = ["gitlab.com".to_string(), "Code.Corp.Example".to_string()];
        let (run, hint) = readable(origins.into_iter().collect(), &signed);
        assert_eq!(
            run,
            [
                o("code.corp.example", "team/app"),
                o("gitlab.com", "acme/app")
            ],
            "an origin glab is not signed in to is never read"
        );
        assert!(
            hint.as_deref()
                .is_some_and(|h| h.contains("gitlab.attacker.tld") && h.contains("not logged in")),
            "{hint:?}"
        );
        let (run, hint) = readable([o("github.com", "x/y")].into_iter().collect(), &[]);
        assert!(
            run.is_empty() && hint.is_none(),
            "a GitHub origin is not a GitLab one"
        );
    }

    #[test]
    fn only_a_plain_gitlab_issue_link_is_a_gitlab_issue() {
        assert_eq!(
            gitlab_issue_url("https://gitlab.com/acme/sub/app/-/issues/7"),
            Some(("gitlab.com".into(), "acme/sub/app".into(), 7))
        );
        for bad in [
            "https://gitlab.com/acme/app/-/merge_requests/7",
            "https://gitlab.com/acme/app/-/issues/7/",
            "https://gitlab.com/acme/app/-/issues/7#note_1",
            "https://gitlab.com/acme/app/-/issues/",
            "https://gitlab.com/acme/app/-/issues/1234567890",
            "https://gitlab.com/acme/app/issues/7",
            "https://gitlab.com/app/-/issues/7",
            "https://gitlab.com/acme/../-/issues/7",
            "http://gitlab.com/acme/app/-/issues/7",
            "https://github.com/acme/app/issues/7",
        ] {
            assert_eq!(gitlab_issue_url(bad), None, "{bad}");
        }
    }

    // The shape `glab issue list --output json` prints: GitLab's issue objects as the API gives them.
    const GL_LIST: &[u8] = br#"[
      {"id":901,"iid":7,"project_id":5,"title":"Login breaks","description":"x","state":"opened","created_at":"2026-11-03T09:00:00.000Z","updated_at":"2026-11-03T10:00:00.000Z","labels":["bug","ui"],"author":{"id":1,"username":"carol","name":"Carol"},"user_notes_count":2,"web_url":"https://gitlab.com/acme/sub/app/-/issues/7"},
      {"id":902,"iid":8,"title":"elsewhere","state":"opened","labels":[],"author":null,"user_notes_count":0,"web_url":"https://gitlab.com/evil/app/-/issues/8","updated_at":null},
      {"id":903,"iid":9,"title":"an MR","state":"opened","web_url":"https://gitlab.com/acme/sub/app/-/merge_requests/9"},
      {"id":904,"iid":10,"title":"number mismatch","state":"opened","web_url":"https://gitlab.com/acme/sub/app/-/issues/11"}
    ]"#;

    #[test]
    fn a_gitlab_list_keeps_only_issues_of_its_project() {
        let rows = parse_gitlab_list("gitlab.com", "acme/sub/app", GL_LIST).unwrap();
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (
                r.repo.as_str(),
                r.number,
                r.title.as_str(),
                r.author.as_str()
            ),
            ("acme/sub/app", 7, "Login breaks", "carol")
        );
        assert_eq!((r.comments, r.labels.len()), (2, 2));
        assert_eq!(r.updated_at, "2026-11-03T10:00:00.000Z");
        assert_eq!(r.source, Id::Gitlab);
        assert!(parse_gitlab_list("gitlab.com", "acme/sub/app", b"not json").is_err());
    }

    #[test]
    fn a_gitlab_view_is_the_issue_asked_for_with_its_user_notes() {
        let url = "https://gitlab.com/acme/sub/app/-/issues/7";
        // `glab issue view --comments --output json`: the issue's fields and its notes under "Notes".
        let out = br#"{"id":901,"iid":7,"title":"Login breaks","description":"<b>x</b>","state":"opened","created_at":"2026-11-03T09:00:00.000Z","updated_at":"2026-11-03T10:00:00.000Z","labels":["bug"],"author":{"username":"carol"},"user_notes_count":1,"web_url":"https://gitlab.com/acme/sub/app/-/issues/7",
          "Notes":[{"id":2,"body":"me too","author":{"username":"dave"},"created_at":"2026-11-03T11:00:00.000Z","system":false},
                   {"id":1,"body":"added ~bug label","author":{"username":"carol"},"created_at":"2026-11-03T09:30:00.000Z","system":true}]}"#;
        let v = parse_gitlab_view(url, out).unwrap();
        assert_eq!(
            (v.number, v.body.as_str(), v.repo.as_str(), v.source),
            (7, "<b>x</b>", "acme/sub/app", Id::Gitlab)
        );
        assert_eq!(
            v.comments,
            [Comment {
                at: "2026-11-03T11:00:00.000Z".into(),
                who: "dave".into(),
                text: "me too".into()
            }],
            "system notes are not comments"
        );
        let other = String::from_utf8_lossy(out).replace("issues/7", "issues/9");
        assert!(parse_gitlab_view(url, other.as_bytes()).is_err());
        assert!(
            parse_gitlab_view("https://gitlab.com/acme/sub/app/-/merge_requests/7", out).is_err()
        );
        let long = format!(
            r#"{{"iid":7,"title":"t","web_url":"{url}","description":"{}"}}"#,
            "é".repeat(9000)
        );
        assert_eq!(
            parse_gitlab_view(url, long.as_bytes())
                .unwrap()
                .body
                .chars()
                .count(),
            8000
        );
    }

    #[test]
    fn gitlab_work_items_urls_are_accepted_as_issues() {
        let url = "https://gitlab.com/acme/sub/app/-/work_items/40";
        assert_eq!(
            gitlab_issue_url(url),
            Some(("gitlab.com".into(), "acme/sub/app".into(), 40))
        );
        for bad in [
            "https://gitlab.com/acme/sub/app/-/work_items/40/",
            "https://gitlab.com/acme/sub/app/-/work_items/40#note_1",
            "https://gitlab.com/acme/sub/app/-/work_items/",
            "https://gitlab.com/acme/sub/app/-/work_items/1234567890",
            "https://gitlab.com/acme/sub/app/work_items/40",
            "https://gitlab.com/app/-/work_items/40",
            "https://gitlab.com/acme/../-/work_items/40",
            "http://gitlab.com/acme/sub/app/-/work_items/40",
        ] {
            assert_eq!(gitlab_issue_url(bad), None, "{bad}");
        }

        let list_out = br#"[
          {"id":940,"iid":40,"title":"Work item issue","state":"opened","updated_at":"2026-11-04T10:00:00.000Z","labels":["bug"],"author":{"username":"carol"},"user_notes_count":1,"web_url":"https://gitlab.com/acme/sub/app/-/work_items/40"},
          {"id":941,"iid":41,"title":"wrong project","state":"opened","web_url":"https://gitlab.com/evil/app/-/work_items/41"},
          {"id":942,"iid":42,"title":"bad trailing slash","state":"opened","web_url":"https://gitlab.com/acme/sub/app/-/work_items/42/"}
        ]"#;
        let rows = parse_gitlab_list("gitlab.com", "acme/sub/app", list_out).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (
                rows[0].repo.as_str(),
                rows[0].number,
                rows[0].url.as_str(),
                rows[0].source
            ),
            ("acme/sub/app", 40, url, Id::Gitlab)
        );

        let view_out = br#"{"id":940,"iid":40,"title":"Work item issue","description":"details","state":"opened","created_at":"2026-11-04T09:00:00.000Z","labels":["bug"],"author":{"username":"carol"},"web_url":"https://gitlab.com/acme/sub/app/-/work_items/40"}"#;
        let v = parse_gitlab_view(url, view_out).unwrap();
        assert_eq!(
            (v.number, v.url.as_str(), v.repo.as_str(), v.source),
            (40, url, "acme/sub/app", Id::Gitlab)
        );
        let other = String::from_utf8_lossy(view_out).replace("work_items/40", "work_items/41");
        assert!(parse_gitlab_view(url, other.as_bytes()).is_err());
    }

    #[test]
    fn the_glab_argv_is_constants_and_the_checked_project() {
        assert_eq!(
            gitlab_list_argv("gitlab.com", "acme/app"),
            [
                "issue",
                "list",
                "-R",
                "https://gitlab.com/acme/app",
                "--output",
                "json",
                "--per-page",
                "30"
            ]
        );
        assert_eq!(
            gitlab_view_argv("gitlab.com", "acme/app", 7),
            [
                "issue",
                "view",
                "7",
                "-R",
                "https://gitlab.com/acme/app",
                "--comments",
                "--per-page",
                "100",
                "--output",
                "json"
            ]
        );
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
