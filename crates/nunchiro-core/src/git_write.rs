//! The Diff panel's Push, run by the app after the window's confirm strip (web/src/diff/PushStrip.tsx). The strip shows
//! the commits, the remote branch and the head commit; the request carries that head, and the core reads the branch
//! again before anything runs. The push names its remote and destination ref and pushes the confirmed commit itself
//! (`git push <remote> <head>:refs/heads/<branch>`), so neither the folder's push config nor a commit made meanwhile
//! changes what goes out. Never `--force`, never a bare `git push`. The folder's own hooks run, as in a terminal.
//! Window only (sessions.rs, sessions/agent_calls.rs, http/browser.rs); an agent's own `git push` is its normal work
//! and is not gated here (outward.rs).
//!
//! Behaviour after Orca (src/main/git/remotes/remote.ts:44-50, `--set-upstream <remote> HEAD:<branch>`) and T3 Code
//! (apps/server/src/vcs/GitVcsDriverCore.ts:2604-2611); idea only, no code taken. The head re-check is the Merge
//! button's rule (pr/mod.rs `PrMerge`).
use crate::{api::*, diff, sessions::Sessions};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Mutex, time::Duration};

/// How long a push may take: a slow network and a pre-push hook that runs the tests.
pub const PUSH_TIMEOUT: Duration = Duration::from_secs(120);
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Lines of git's own output kept under a refusal's sentence (a pre-push hook's test run is long).
const TAIL: usize = 20;

/// Where a push of the checked-out branch goes and how many commits it carries; part of `diff::GitFacts`, so the strip
/// shows what the core will push.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PushTo {
    pub remote: String,
    /// The branch name on the remote (`refs/heads/` stripped).
    pub branch: String,
    /// Commits on HEAD the remote branch lacks (against the upstream; without one, against every branch of the remote).
    pub ahead: u64,
    /// The branch has this upstream already; a first push sets it.
    pub upstream: bool,
    /// A fingerprint of the remote's push URL (never the URL, which may hold a token): a URL changed after the strip
    /// showed is caught.
    pub key: String,
}

/// What the strip showed and the window sends back: the push is refused unless all of it still holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Shown {
    #[serde(default)]
    pub head: String,
    #[serde(default)]
    pub remote: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub ahead: u64,
    #[serde(default)]
    pub key: String,
}

/// What the strip shows for `dir` now (the Diff list's git facts); `None` when there is nothing to push to.
pub fn shown(dir: &Path) -> Option<Shown> {
    let facts = diff::facts(dir)?;
    let to = facts.push_to?;
    Some(Shown {
        head: facts.head?,
        remote: to.remote,
        branch: to.branch,
        ahead: to.ahead,
        key: to.key,
    })
}

/// What a push did. `note`: the push went out but setting the branch's upstream failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pushed {
    pub pushed: u64,
    pub remote: String,
    pub branch: String,
    pub note: Option<String>,
}

/// A remote name the core puts on git's command line: no option look, no control characters, no spaces.
fn remote_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c))
}

/// The value of `key` in a `git config --get-regexp` listing (lowercased section and variable, the subsection as
/// written); the last one wins, as `git config --get` reads it.
fn value<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    config
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(' '))
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// The remotes a listing names (`remote.<name>.url`), sorted.
fn remotes(config: &str) -> Vec<&str> {
    let mut names: Vec<&str> = config
        .lines()
        .filter_map(|l| {
            l.split_once(' ')?
                .0
                .strip_prefix("remote.")?
                .strip_suffix(".url")
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Where `branch` pushes, from `facts`' config listing (`remote.*.url`, `branch.*.remote`, `branch.*.pushremote`,
/// `remote.pushdefault`): its upstream's remote and branch when it has one (`merge` is that upstream's exact ref), else
/// `branch.<b>.pushRemote`, `remote.pushDefault`, `origin`, or the only remote. `Err` says why there is none.
/// `ahead` counts against the upstream (`facts`' `branch.ab`); without one it is counted here.
pub(crate) fn target(
    dir: &Path,
    config: &str,
    branch: &str,
    merge: Option<&str>,
    ahead: Option<u64>,
) -> Result<PushTo, String> {
    let known = remotes(config);
    let has = |r: &str| known.contains(&r) && remote_name(r);
    let (remote, to, upstream) = match merge {
        Some(merge) => {
            let remote = value(config, &format!("branch.{branch}.remote")).unwrap_or_default();
            if !has(remote) {
                return Err(
                    "not pushed: this branch tracks a branch that is not on a remote".into(),
                );
            }
            let to = merge
                .strip_prefix("refs/heads/")
                .filter(|b| !b.is_empty())
                .ok_or("not pushed: where this branch pushes is unknown")?;
            (remote.to_string(), to.to_string(), true)
        }
        None => {
            let named = value(config, &format!("branch.{branch}.pushremote"))
                .or_else(|| value(config, "remote.pushdefault"));
            let remote = match named {
                Some(r) if has(r) => r,
                Some(_) => {
                    return Err(
                        "not pushed: the push remote this branch names is not a remote".into(),
                    );
                }
                None if has("origin") => "origin",
                None if known.len() == 1 && has(known[0]) => known[0],
                None if known.is_empty() => {
                    return Err("not pushed: this repository has no remote".into());
                }
                None => {
                    return Err(format!(
                        "not pushed: this branch has no remote set and there are several ({})",
                        known.join(", ")
                    ));
                }
            };
            (remote.to_string(), branch.to_string(), false)
        }
    };
    let ahead = match ahead.filter(|_| upstream) {
        Some(n) => n,
        // Commits no branch of that remote has, as far as this clone knows.
        None => crate::process::git_read(
            dir,
            &[
                "rev-list",
                "--count",
                "HEAD",
                "--not",
                &format!("--remotes={remote}"),
            ],
            READ_TIMEOUT,
        )
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o).trim().parse().ok())
        .ok_or("not pushed: git could not count the commits to push")?,
    };
    let url = crate::process::git_read(
        dir,
        &["remote", "get-url", "--push", "--all", "--", &remote],
        READ_TIMEOUT,
    )
    .map_err(|_| "not pushed: git could not read where the remote pushes")?;
    Ok(PushTo {
        // Every push URL (a push goes to all of them), without a user or password part.
        key: fingerprint(
            crate::process::without_userinfo(&String::from_utf8_lossy(&url)).as_bytes(),
        ),
        remote,
        branch: to,
        ahead,
        upstream,
    })
}

/// A stable fingerprint of `bytes` for this build (SipHash with fixed keys): it only has to tell two URLs apart.
fn fingerprint(bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// The last `TAIL` lines of git's error (after `git push: `).
fn tail(e: &str) -> String {
    let text = e.strip_prefix("git push:").unwrap_or(e).trim();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(TAIL)..].join("\n")
}

/// git's refusal as a sentence the window maps to its own line, git's lines under it.
fn refusal(e: &str, to: &PushTo, limit: Duration) -> String {
    let (remote, branch) = (&to.remote, &to.branch);
    let said = |s: &str| e.contains(s);
    let sentence = if said("command timed out") {
        return format!(
            "not pushed: git push did not finish in {} seconds",
            limit.as_secs()
        );
    } else if said("[rejected]") && (said("fetch first") || said("non-fast-forward")) {
        format!("not pushed: {remote} has newer commits on {branch}")
    } else if said("[remote rejected]") {
        format!("not pushed: {remote} refused the push")
    } else if said("Authentication failed")
        || said("could not read Username")
        || said("terminal prompts disabled")
        || said("Permission denied (publickey")
    {
        "not pushed: git needs you to sign in".to_string()
    } else if said("failed to push some refs") && !said(" -> ") {
        // A local pre-push hook stops the push before any ref is sent, so git prints no ref line.
        "not pushed: the pre-push hook failed".to_string()
    } else {
        "not pushed: git push failed".to_string()
    };
    format!("{sentence}\n{}", tail(e))
}

/// The branch of `dir` and where it pushes, when it is still what the window showed (`shown`: the head commit, the
/// remote, the remote branch, the count and the push URL) and a push from the app may run: a branch, not a default
/// one, not behind its remote. `ahead` may be 0 (the form's Create PR when the branch is pushed already).
fn checked(dir: &Path, shown: &Shown) -> Result<(String, PushTo), String> {
    let head = shown.head.as_str();
    if !diff::valid_sha(head) {
        return Err("push needs the confirmed head commit".into());
    }
    let facts = diff::facts(dir).ok_or("not pushed: git's state could not be read")?;
    let branch = facts
        .branch
        .as_deref()
        .ok_or("not pushed: HEAD is not on a branch")?;
    if facts.is_default {
        return Err("not pushed: this is the default branch".into());
    }
    let now = facts.head.as_deref().unwrap_or_default();
    if now != head {
        let short = now.get(..7).unwrap_or(now);
        return Err(format!(
            "nothing was sent: the branch changed after this was shown (new head {short})"
        ));
    }
    if facts.upstream_unknown {
        return Err("not pushed: where this branch pushes is unknown".into());
    }
    let to = match facts.push_to {
        Some(to) => to,
        None => {
            return Err(facts
                .push_why
                .unwrap_or_else(|| "not pushed: where this branch pushes is unknown".into()));
        }
    };
    if shown.remote.is_empty() || shown.branch.is_empty() || shown.key.is_empty() {
        return Err("push needs what the strip showed".into());
    }
    if (to.remote.as_str(), to.branch.as_str(), to.ahead)
        == (shown.remote.as_str(), shown.branch.as_str(), shown.ahead)
        && to.key != shown.key
    {
        return Err(format!(
            "nothing was sent: the push URL of {} changed after this was shown",
            to.remote
        ));
    }
    if (
        to.remote.as_str(),
        to.branch.as_str(),
        to.ahead,
        to.key.as_str(),
    ) != (
        shown.remote.as_str(),
        shown.branch.as_str(),
        shown.ahead,
        shown.key.as_str(),
    ) {
        return Err(format!(
            "nothing was sent: where this pushes changed after this was shown (now {}/{})",
            to.remote, to.branch
        ));
    }
    // The push remote's own default branch (its recorded HEAD), on any remote, besides the names `facts` guards.
    let remote_default = crate::process::git_read(
        dir,
        &[
            "symbolic-ref",
            "--quiet",
            &format!("refs/remotes/{}/HEAD", to.remote),
        ],
        READ_TIMEOUT,
    )
    .ok()
    .map(|o| String::from_utf8_lossy(&o).trim().to_string());
    if remote_default.is_some_and(|d| {
        d.strip_prefix(&format!("refs/remotes/{}/", to.remote)) == Some(to.branch.as_str())
    }) {
        return Err("not pushed: this is the default branch".into());
    }
    if facts.behind > 0 {
        return Err(format!(
            "not pushed: {} has newer commits on {}",
            to.remote, to.branch
        ));
    }
    Ok((branch.to_string(), to))
}

/// Pushes `head` to `to` and, on a first push, sets the branch's upstream; `Some` note when that setting failed (the
/// push already went out, so it is not a failed push).
fn send(
    dir: &Path,
    head: &str,
    branch: &str,
    to: &PushTo,
    limit: Duration,
) -> Result<Option<String>, String> {
    let refspec = format!("{head}:refs/heads/{}", to.branch);
    // No tags (push.followTags) and no submodule pushes (push.recurseSubmodules): only the shown commits go out.
    crate::process::git_write(
        dir,
        &[
            "push",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--",
            &to.remote,
            &refspec,
        ],
        limit,
    )
    .map_err(|e| refusal(&e, to, limit))?;
    // A first push sets the upstream as `--set-upstream` would; the source here is a commit, which `-u` skips.
    if !to.upstream {
        for (key, value) in [
            (format!("branch.{branch}.remote"), to.remote.clone()),
            (
                format!("branch.{branch}.merge"),
                format!("refs/heads/{}", to.branch),
            ),
        ] {
            if let Err(e) =
                crate::process::git_write(dir, &["config", "--", &key, &value], READ_TIMEOUT)
            {
                return Ok(Some(format!("the branch's upstream was not set: {e}")));
            }
        }
    }
    Ok(None)
}

/// Pushes the checked-out branch of `dir` when it is still what the window's strip showed: the head commit, the remote,
/// the remote branch, the count and the push URL.
pub fn push(dir: &Path, shown: &Shown) -> Result<Pushed, String> {
    push_within(dir, shown, PUSH_TIMEOUT)
}

/// `push` with its own time limit (a test's).
pub fn push_within(dir: &Path, shown: &Shown, limit: Duration) -> Result<Pushed, String> {
    let (branch, to) = checked(dir, shown)?;
    if to.ahead == 0 {
        return Err("not pushed: there are no new commits to push".into());
    }
    let note = send(dir, &shown.head, &branch, &to, limit)?;
    Ok(Pushed {
        pushed: to.ahead,
        remote: to.remote,
        branch: to.branch,
        note,
    })
}

/// A PR title: 1 to 256 characters, one line. A body: up to 60,000 characters; tabs and line ends are its only
/// control characters.
pub const TITLE_MAX: usize = 256;
pub const BODY_MAX: usize = 60_000;
/// Commits listed in a filled description, bases offered.
const COMMITS_MAX: usize = 30;
const BASES_MAX: usize = 100;
pub const CREATE_TIMEOUT: Duration = Duration::from_secs(60);
/// Where GitHub looks for a pull request template, in its order.
const TEMPLATES: [&str; 6] = [
    ".github/pull_request_template.md",
    ".github/PULL_REQUEST_TEMPLATE.md",
    "pull_request_template.md",
    "PULL_REQUEST_TEMPLATE.md",
    "docs/pull_request_template.md",
    "docs/PULL_REQUEST_TEMPLATE.md",
];

/// What the Create PR form starts with (`pr_draft`). All text is git's or the repository's: the window draws it as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Draft {
    pub title: String,
    pub body: String,
    /// The body is the repository's PR template.
    pub template: bool,
    /// Commits the PR holds (against the default branch).
    pub commits: usize,
    /// The default branch first, then the remote's other branches.
    pub bases: Vec<String>,
    pub head: String,
    /// Where the push goes first; `ahead` 0 when nothing needs pushing.
    pub push: PushTo,
    /// Why gh cannot create it now (not installed, not signed in); the form still opens.
    pub gh_why: Option<String>,
}

fn text(dir: &Path, args: &[&str]) -> Option<String> {
    crate::process::git_read(dir, args, READ_TIMEOUT)
        .ok()
        .map(|o| String::from_utf8_lossy(&o).trim().to_string())
}

/// `owner/repo` of `remote`'s GitHub URL.
fn github(dir: &Path, remote: &str) -> Result<(String, String), String> {
    text(dir, &["remote", "get-url", "--", remote])
        .and_then(|u| crate::pr::github_repo(&u))
        .ok_or_else(|| format!("no pull request: {remote} is not a GitHub repository"))
}

/// The remote's default branch: its recorded HEAD, else main or master when it has one.
pub(crate) fn default_base(dir: &Path, remote: &str) -> Option<String> {
    text(
        dir,
        &[
            "symbolic-ref",
            "--quiet",
            &format!("refs/remotes/{remote}/HEAD"),
        ],
    )
    .and_then(|d| {
        d.strip_prefix(&format!("refs/remotes/{remote}/"))
            .map(String::from)
    })
    .or_else(|| {
        ["main", "master"].into_iter().map(String::from).find(|b| {
            text(
                dir,
                &[
                    "rev-parse",
                    "--verify",
                    "-q",
                    &format!("refs/remotes/{remote}/{b}"),
                ],
            )
            .is_some()
        })
    })
}

/// A branch name made readable: `fix-lexer_panic` -> `Fix lexer panic`.
fn readable(branch: &str) -> String {
    let words: String = branch
        .rsplit('/')
        .next()
        .unwrap_or(branch)
        .chars()
        .map(|c| if c == '-' || c == '_' { ' ' } else { c })
        .collect();
    let mut c = words.trim().chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The repository's PR template, a regular file (no link) under its top folder, cut at `BODY_MAX`.
pub(crate) fn template(dir: &Path) -> Option<String> {
    let top = std::path::PathBuf::from(text(dir, &["rev-parse", "--show-toplevel"])?);
    TEMPLATES.iter().find_map(|t| {
        let path = top.join(t);
        // No link anywhere below the top folder (`.github` or `docs` linked elsewhere included).
        let mut at = top.clone();
        for part in Path::new(t).parent()?.components() {
            at.push(part);
            if std::fs::symlink_metadata(&at)
                .ok()?
                .file_type()
                .is_symlink()
            {
                return None;
            }
        }
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > (BODY_MAX * 4) as u64 {
            return None;
        }
        let body = std::fs::read_to_string(path).ok()?;
        Some(plain(&body.chars().take(BODY_MAX).collect::<String>()))
    })
}

/// Text as a PR carries it: no control characters but line ends and tabs, none of the shared hidden set (bidi
/// overrides, zero-width marks, tag characters: board/rights.rs `hidden`).
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !crate::board::rights::hidden(*c)
                && (!c.is_control() || matches!(c, '\n' | '\t' | '\r'))
        })
        .collect()
}

/// The Create PR form's start: checks as Push does (nothing ahead is fine: the branch may be pushed already).
pub fn draft(dir: &Path) -> Result<Draft, String> {
    let facts = diff::facts(dir).ok_or("not pushed: git's state could not be read")?;
    let head = facts
        .head
        .clone()
        .ok_or("no pull request: there is no commit yet")?;
    let now = shown(dir).unwrap_or(Shown {
        head: head.clone(),
        ..Default::default()
    });
    let (branch, push) = checked(dir, &now)?;
    let (_owner, _repo) = github(dir, &push.remote)?;
    let default = default_base(dir, &push.remote);
    let mut bases: Vec<String> = default.iter().cloned().collect();
    let listed = text(
        dir,
        &[
            "for-each-ref",
            "--format=%(refname:strip=3)",
            &format!("refs/remotes/{}/", push.remote),
        ],
    )
    .unwrap_or_default();
    for b in listed.lines() {
        if bases.len() >= BASES_MAX {
            break;
        }
        if b != "HEAD"
            && b != push.branch
            && crate::pr_live::piece(b)
            && !bases.iter().any(|x| x == b)
        {
            bases.push(b.to_string());
        }
    }
    let base_ref = default
        .as_ref()
        .map(|d| format!("refs/remotes/{}/{d}..HEAD", push.remote));
    let subjects: Vec<String> = text(
        dir,
        &[
            "log",
            "--format=%s",
            &format!("--max-count={}", COMMITS_MAX + 1),
            "--end-of-options",
            base_ref.as_deref().unwrap_or("HEAD"),
        ],
    )
    .unwrap_or_default()
    .lines()
    .map(plain)
    .collect();
    let commits = match &base_ref {
        Some(r) => text(dir, &["rev-list", "--count", "--end-of-options", r])
            .and_then(|n| n.parse().ok())
            .unwrap_or(subjects.len()),
        None => subjects.len(),
    };
    let title = match subjects.as_slice() {
        [one] => one.clone(),
        _ => readable(&branch),
    };
    let title: String = plain(&title)
        .chars()
        .filter(|c| !c.is_control())
        .take(TITLE_MAX)
        .collect();
    let found = template(dir);
    let body = found.clone().unwrap_or_else(|| {
        subjects
            .iter()
            .rev()
            .take(COMMITS_MAX)
            .map(|s| format!("- {s}"))
            .collect::<Vec<_>>()
            .join("\n")
    });
    // Signed in or not, without a network call beyond gh's own check.
    let gh_why = crate::pr_live::run_gh_in(
        Some(dir),
        &["auth", "status", "--hostname", "github.com"].map(String::from),
        READ_TIMEOUT,
    )
    .err();
    Ok(Draft {
        title,
        body,
        template: found.is_some(),
        commits,
        bases,
        head,
        push,
        gh_why,
    })
}

/// What `pr_create` did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    pub url: String,
    pub number: u64,
    /// Commits pushed first (0: none needed).
    pub pushed: u64,
}

/// The `gh pr create` arguments: constants and `--name=value` pieces, so no value reads as a flag. The body goes on
/// stdin (`--body-file -`).
pub fn create_argv(
    owner: &str,
    repo: &str,
    branch: &str,
    base: &str,
    title: &str,
    draft: bool,
) -> Vec<String> {
    let mut argv = vec![
        "pr".to_string(),
        "create".into(),
        format!("--repo={owner}/{repo}"),
        format!("--head={branch}"),
        format!("--base={base}"),
        format!("--title={title}"),
        "--body-file=-".into(),
    ];
    if draft {
        argv.push("--draft".into());
    }
    argv
}

/// `title` and `body` as a PR may carry them, else why not.
pub fn check_text(title: &str, body: &str) -> Result<(), String> {
    let n = title.chars().count();
    if n == 0 || n > TITLE_MAX || title.trim().is_empty() || title.chars().any(char::is_control) {
        return Err("no pull request: the title must be one line of 1 to 256 characters".into());
    }
    if body.chars().count() > BODY_MAX
        || body
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err(
            "no pull request: the description must be at most 60,000 characters of text".into(),
        );
    }
    Ok(())
}

/// Pushes when commits are ahead, then runs `gh pr create` in `dir` for the push remote's repository.
pub fn create(
    dir: &Path,
    shown: &Shown,
    title: &str,
    body: &str,
    base: &str,
    draft: bool,
) -> Result<Created, String> {
    // The owner's own words go as typed (an emoji joined with ZWJ, Persian or Indic text); only control characters are
    // refused, with a sentence. Repository text is filtered where the draft reads it (`plain`).
    check_text(title, body)?;
    if !crate::pr_live::piece(base) {
        return Err("no pull request: not a branch name".into());
    }
    let (branch, to) = checked(dir, shown)?;
    let (owner, repo) = github(dir, &to.remote)?;
    if base == to.branch {
        return Err("no pull request: the branch and the base are the same".into());
    }
    let pushed = if to.ahead > 0 {
        send(dir, &shown.head, &branch, &to, PUSH_TIMEOUT)?;
        to.ahead
    } else {
        0
    };
    let argv = create_argv(&owner, &repo, &to.branch, base, title, draft);
    let out = crate::pr_live::run_gh_with(
        Some(dir),
        &argv,
        CREATE_TIMEOUT,
        Some(body.as_bytes().to_vec()),
    )
    .map_err(|e| match existing(&e) {
        Some((n, url)) => format!("a pull request for this branch already exists: #{n} {url}"),
        None if pushed > 0 => format!("pushed, but the pull request was not created: {e}"),
        None => format!("no pull request: {e}"),
    })?;
    let text = String::from_utf8_lossy(&out);
    let url = text
        .lines()
        .rev()
        .find_map(|l| crate::pr_live::clean_url(l.trim()))
        .ok_or("the pull request was created, but gh printed no link to it")?;
    let number = url
        .rsplit('/')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    Ok(Created {
        url,
        number,
        pushed,
    })
}

/// A commit message as the Commit form sends it: a subject line of 1 to 256 characters, then up to 60,000 more;
/// tabs and line ends are its only control characters.
pub fn check_message(message: &str) -> Result<(), String> {
    let subject = message.lines().next().unwrap_or_default();
    if subject.trim().is_empty() || subject.chars().count() > TITLE_MAX {
        return Err("not committed: the first line must be 1 to 256 characters".into());
    }
    if message.chars().count() > TITLE_MAX + 2 + BODY_MAX
        || message
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err("not committed: the message must be at most 60,000 characters of text".into());
    }
    Ok(())
}

/// What a commit of `dir`'s repository would take, as one fingerprint: `git status` at the repository's top folder
/// and the bytes of every file it names (a link's target, not what it points to). The files are read directly, so no
/// filter or diff driver runs and no cap cuts a large change. The Commit form takes it when it opens and when Write
/// with AI reads its input; `commit` refuses when it differs, so a file an agent wrote meanwhile is never committed
/// unseen. shortcut: a submodule's own new commits do not change it; hash `git submodule status` if that matters.
pub fn changes(dir: &Path) -> Result<String, String> {
    Ok(look(dir)?.0)
}

/// One file of the Commit form's list, as `git status` names it (paths from the repository's top folder).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ChangedFile {
    pub path: String,
    /// A rename's old path: it goes with the new one.
    pub old_path: Option<String>,
    /// Not in the last commit.
    pub new: bool,
    /// Git does not know the file yet.
    #[serde(skip)]
    untracked: bool,
    /// Lines; null for a binary or a new file that Git does not know.
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

/// `changes` and the files behind it, from the same `git status`. No list when a name is not UTF-8: the window could
/// not send it back, so it offers only the whole commit.
fn look(dir: &Path) -> Result<(String, Option<Vec<ChangedFile>>), String> {
    use sha2::{Digest, Sha256};
    let unread = || "not committed: the changes could not be read".to_string();
    let top =
        std::path::PathBuf::from(text(dir, &["rev-parse", "--show-toplevel"]).ok_or_else(unread)?);
    let status = crate::process::git_read(
        &top,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        READ_TIMEOUT,
    )
    .map_err(|_| unread())?;
    let mut files: Option<Vec<ChangedFile>> = Some(vec![]);
    let mut h = Sha256::new();
    h.update(&status);
    let mut fields = status.split(|b| *b == 0);
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue; // the empty field after the last NUL
        }
        // `R`/`C` entries (staged, or in the folder after `add -N`) carry the old path as the next field; only the new
        // path is on disk.
        let is = |c: u8| entry[0] == c || entry[1] == c;
        let old = (is(b'R') || is(b'C')).then(|| fields.next().unwrap_or_default());
        let names = std::str::from_utf8(&entry[3..]).and_then(|p| {
            let old = old.filter(|_| is(b'R')).map(std::str::from_utf8);
            Ok((p, old.transpose()?))
        });
        if let (Some(f), Ok((p, old))) = (files.as_mut(), names) {
            // Staged as deleted, and there again: `git status` has two lines for one file.
            if !is(b'?') || f.iter().all(|f| f.path != p) {
                f.push(ChangedFile {
                    path: p.into(),
                    old_path: old.map(String::from),
                    new: is(b'A') || is(b'?'),
                    untracked: is(b'?'),
                    ..Default::default()
                });
            }
        } else {
            files = None;
        }
        let path = top.join(String::from_utf8_lossy(&entry[3..]).as_ref());
        h.update([0]);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => {
                h.update(b"l");
                h.update(
                    std::fs::read_link(&path)
                        .map_err(|_| unread())?
                        .as_os_str()
                        .as_encoded_bytes(),
                );
            }
            Ok(m) if m.is_file() => {
                h.update(m.len().to_le_bytes());
                let mut f = std::fs::File::open(&path).map_err(|_| unread())?;
                let mut buf = vec![0; 64 * 1024];
                loop {
                    match std::io::Read::read(&mut f, &mut buf).map_err(|_| unread())? {
                        0 => break,
                        n => h.update(&buf[..n]),
                    }
                }
            }
            Ok(_) => h.update(b"d"), // a folder (a submodule) or another kind: its status line says enough
            Err(_) => h.update(b"-"),
        }
    }
    let print = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((print, files))
}

/// The files chosen in the Commit form, with the fingerprint in place of `GitCommit`'s own `changes`: a core that does
/// not know this field finds no fingerprint and refuses, so it never commits every file instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Chosen {
    pub files: Vec<String>,
    pub changes: String,
}

/// The Commit form's list: `look`, with the line counts of the files Git knows.
pub fn draft_files(dir: &Path) -> Result<(String, Option<Vec<ChangedFile>>), String> {
    let (print, mut files) = look(dir)?;
    let top = text(dir, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
    if let Some(files) = &mut files
        && let Ok((counts, _)) = diff::tracked(Path::new(&top), "HEAD")
    {
        let counts: std::collections::HashMap<_, _> =
            counts.iter().map(|c| (c.path.as_str(), c)).collect();
        for f in files {
            if let Some(c) = counts.get(f.path.as_str()) {
                (f.additions, f.deletions) = (c.additions, c.deletions);
            }
        }
    }
    Ok((print, files))
}

/// Git's names for the `chosen` files: every path, then the ones it does not know yet. Only names of `files` pass. Two
/// changes at one place (a file where a folder was, a new file under a rename's old name) cannot be told apart in a
/// commit, so one without the other is refused. So is a rename when a file that the list does not show has its old name:
/// an ignored file would go in unseen, and a rename of letter case alone Git refuses by itself.
fn specs(dir: &Path, files: &[ChangedFile], chosen: &[String]) -> Result<[Vec<String>; 2], String> {
    use std::collections::HashSet;
    let chosen: HashSet<&str> = chosen.iter().map(String::as_str).collect();
    let (take, leave): (Vec<_>, Vec<_>) =
        (files.iter()).partition(|f| chosen.contains(f.path.as_str()));
    if chosen.is_empty() || take.len() != chosen.len() {
        return Err("not committed: a chosen file is not one the form showed".into());
    }
    let paths = |f: &[&ChangedFile]| -> Vec<String> {
        let both = |f: &&ChangedFile| [Some(f.path.clone()), f.old_path.clone()];
        f.iter().flat_map(both).flatten().collect()
    };
    let (mine, others) = (paths(&take), paths(&leave));
    let meets = |a: &[String], b: &[String]| {
        let b: HashSet<&Path> = b.iter().map(Path::new).collect();
        (a.iter()
            .find(|p| Path::new(p).ancestors().any(|p| b.contains(p))))
        .cloned()
    };
    if let Some(p) = meets(&mine, &others).or_else(|| meets(&others, &mine)) {
        return Err(format!(
            "not committed: {p} takes the place of another change; choose both"
        ));
    }
    let top = text(dir, &["rev-parse", "--show-toplevel"])
        .ok_or("not committed: the changes could not be read")?;
    let there = |old: &String| Path::new(&top).join(old).symlink_metadata().is_ok();
    let hidden = |old: &String| !chosen.contains(old.as_str()) && there(old);
    if let Some(f) = (take.iter()).find(|f| f.old_path.as_ref().is_some_and(hidden)) {
        let p = &f.path;
        return Err(format!(
            "not committed: there is a file at the old name of {p}; commit all files"
        ));
    }
    // Per path, not `--literal-pathspecs`: that one reaches the folder's hooks as a variable and changes their git.
    let spec = |p: &String| format!(":(top,literal){p}");
    let new = take.iter().filter(|f| f.untracked).map(|f| spec(&f.path));
    Ok([mine.iter().map(spec).collect(), new.collect()])
}

/// The fingerprint, and Git's names for the `chosen` files (none for every change), for Write with AI.
pub(crate) fn seen(dir: &Path, chosen: &[String]) -> Result<(String, Vec<String>), String> {
    let (print, files) = look(dir)?;
    if chosen.is_empty() {
        return Ok((print, vec![]));
    }
    let [paths, _] = specs(dir, &files.unwrap_or_default(), chosen)?;
    Ok((print, paths))
}

/// One git step of a commit, its refusal as a sentence.
fn run(dir: &Path, args: &[&str]) -> Result<(), String> {
    let refused = |e: String| {
        let sentence = if e.contains("nothing to commit") || e.contains("no changes added") {
            "not committed: there are no changes to commit"
        } else if e.contains("tell me who you are") || e.contains("user.email") {
            "not committed: git needs your name and email (git config user.name and user.email)"
        } else if e.contains("cannot do a partial commit") {
            "not committed: finish the merge first, or commit all files"
        } else if e.contains("command timed out") {
            "not committed: git did not finish in 120 seconds"
        } else {
            "not committed: git commit failed"
        };
        format!("{sentence}\n{}", tail(&e))
    };
    (crate::process::git_write(dir, args, PUSH_TIMEOUT).map(|_| ())).map_err(refused)
}

/// Commits the paths `all` and leaves the others as they are, staged or not. `git commit --only` does that: it commits
/// from an index of its own and touches the folder's index only for these paths, once the commit is made. An index of
/// ours would need a second step after the commit, and a failure there would show the commit's files as changed again.
/// `--only` takes known files, so the `new` ones get `add --intent-to-add` first, undone on a failure.
fn commit_only(dir: &Path, message: &str, all: &[String], new: &[String]) -> Result<(), String> {
    fn with<'a>(args: &[&'a str], paths: &'a [String]) -> Vec<&'a str> {
        (args.iter().copied().chain(paths.iter().map(String::as_str))).collect()
    }
    let on = |args: &[&str], paths: &[String]| match paths {
        [] => Ok(()),
        _ => run(dir, &with(args, paths)),
    };
    let stage = with(&["ls-files", "--stage", "-z", "--full-name", "--"], all);
    let before = text(dir, &stage).unwrap_or_default();
    on(&["add", "--intent-to-add", "--"], new)
        .and_then(|()| on(&["commit", "--quiet", "--only", message, "--"], all))
        .inspect_err(|_| {
            let _ = on(&["rm", "--cached", "--force", "--quiet", "--"], new);
            // `add` also drops the entries of a folder that a new file replaced, and of a file that a new folder did.
            let after = text(dir, &stage).unwrap_or_default();
            let kept = |e: &str| after.split('\0').any(|a| a == e);
            for e in before.split('\0').filter(|e| !kept(e)) {
                let entry = e.replacen(' ', ",", 1).replacen(" 0\t", ",", 1);
                let _ = run(dir, &["update-index", "--add", "--cacheinfo", &entry]);
            }
        })
}

/// Commits every change in `dir`'s repository (`git add --all -- :/`, then `git commit`) with `message`, when HEAD is
/// still `head` (empty on an unborn branch), the files are still `seen` (`changes`), and on a branch that is not the
/// default one. The folder's hooks run, as for a commit in a terminal. The new commit and its subject.
pub fn commit(
    dir: &Path,
    message: &str,
    head: &str,
    seen: &str,
) -> Result<(String, String), String> {
    commit_files(dir, message, head, seen, None)
}

/// `commit`, of the `chosen` files alone when given (`commit_only`).
pub fn commit_files(
    dir: &Path,
    message: &str,
    head: &str,
    seen: &str,
    chosen: Option<&[String]>,
) -> Result<(String, String), String> {
    check_message(message)?;
    if !head.is_empty() && !diff::valid_sha(head) {
        return Err("commit needs the head commit the form showed".into());
    }
    if seen.is_empty() {
        return Err("commit needs the changes the form showed".into());
    }
    let facts = diff::facts(dir).ok_or("not committed: git's state could not be read")?;
    if facts.branch.is_none() {
        return Err("not committed: HEAD is not on a branch".into());
    }
    if facts.is_default {
        return Err("not committed: this is the default branch".into());
    }
    let now = facts.head.as_deref().unwrap_or_default();
    if now != head {
        let short = now.get(..7).unwrap_or(now);
        return Err(format!(
            "not committed: the branch changed after this was shown (new head {short})"
        ));
    }
    if !facts.dirty {
        return Err("not committed: there are no changes to commit".into());
    }
    let (print, files) = look(dir)?;
    if print != seen {
        return Err("not committed: the files changed since you opened this; review again".into());
    }
    let specs = chosen
        .map(|c| specs(dir, files.as_deref().unwrap_or_default(), c))
        .transpose()?;
    let message_arg = format!("--message={message}");
    if let Some([all, new]) = &specs {
        commit_only(dir, &message_arg, all, new)?;
    } else {
        // A failed commit (a pre-commit hook) leaves the changes staged, as `git commit -a` in a terminal would.
        run(dir, &["add", "--all", "--", ":/"])?;
        run(dir, &["commit", "--quiet", &message_arg])?;
    }
    let commit = diff::facts(dir)
        .and_then(|f| f.head)
        .ok_or("committed, but the new commit could not be read")?;
    let subject = message
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    Ok((commit, subject))
}

/// gh's "already exists" refusal: the number and link of that PR.
fn existing(e: &str) -> Option<(u64, String)> {
    if !e.contains("already exists") {
        return None;
    }
    let url = e.split_whitespace().find_map(crate::pr_live::clean_url)?;
    let n = url.rsplit('/').next()?.parse().ok()?;
    Some((n, url))
}

fn folder(registry: &Mutex<Sessions>, session: &str) -> Result<std::path::PathBuf, String> {
    registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .session_folder(session)
}

/// The Diff panel's git ops, which `answer` takes.
pub(crate) fn form_op(r: &Request) -> bool {
    matches!(
        r,
        Request::GitPush { .. }
            | Request::GitCommit { .. }
            | Request::CommitDraft { .. }
            | Request::PrDraft { .. }
            | Request::PrCreate { .. }
            | Request::PrWrite { .. }
            | Request::PrWriteCancel { .. }
    )
}

/// The window's `git_push`, `git_commit`, `pr_draft` and `pr_create` (window only); they run git and gh, so off the
/// frame loop. `pr_write` (the Commit form's too) and its cancel go to `text_gen`, which runs the agent CLI for up to 60 s.
pub(crate) fn answer(registry: &Mutex<Sessions>, request: Request) -> Response {
    match request {
        Request::GitPush { session, shown } => {
            if !diff::valid_sha(&shown.head) {
                return Err("push needs the confirmed head commit".into());
            }
            let Pushed {
                pushed,
                remote,
                branch,
                note,
            } = push(&folder(registry, &session)?, &shown)?;
            Ok(Reply::GitPushed {
                pushed,
                remote,
                branch,
                note,
            })
        }
        Request::PrDraft { session } => Ok(Reply::PrDraft {
            draft: draft(&folder(registry, &session)?)?,
        }),
        Request::PrCreate {
            session,
            shown,
            title,
            body,
            base,
            draft,
        } => {
            if !diff::valid_sha(&shown.head) {
                return Err("push needs the confirmed head commit".into());
            }
            let made = create(
                &folder(registry, &session)?,
                &shown,
                &title,
                &body,
                &base,
                draft,
            )?;
            let (home, obs) = registry
                .lock()
                .ok()
                .map(|s| {
                    let obs =
                        s.session_meta(&session)
                            .ok()
                            .map(|m| crate::ledger::ObservedSession {
                                id: m.id,
                                label: m.label,
                                project: m.project,
                                cwd: m.cwd,
                                kind: m.kind,
                            });
                    (Some(s.home().to_path_buf()), obs)
                })
                .unwrap_or((None, None));
            if let Some(home) = home {
                crate::pr_live::note_made_observed(&home, obs.as_ref(), &session, &made.url, draft);
            } else {
                crate::pr_live::note_made(&session, &made.url, draft);
            }
            Ok(Reply::PrCreated {
                url: made.url,
                number: made.number,
                pushed: made.pushed,
            })
        }
        Request::CommitDraft { session } => {
            let dir = folder(registry, &session)?;
            let (changes, files) = draft_files(&dir)?;
            let head = diff::facts(&dir)
                .ok_or("not committed: git's state could not be read")?
                .head
                .unwrap_or_default();
            Ok(Reply::CommitDraft {
                head,
                changes,
                files,
            })
        }
        Request::GitCommit {
            session,
            message,
            head,
            changes,
            some,
        } => {
            let dir = folder(registry, &session)?;
            let (seen, files) = some.map_or((changes, None), |s| (s.changes, Some(s.files)));
            let (commit, subject) = commit_files(&dir, &message, &head, &seen, files.as_deref())?;
            Ok(Reply::GitCommitted { commit, subject })
        }
        r @ (Request::PrWrite { .. } | Request::PrWriteCancel { .. }) => {
            crate::text_gen::answer(registry, r)
        }
        _ => Err("not a git op".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_names_never_read_as_options() {
        assert!(remote_name("origin") && remote_name("my.fork") && remote_name("team/up"));
        for bad in ["", "-u", "--force", "a b", "a\nb", "a;b"] {
            assert!(!remote_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn git_errors_become_sentences() {
        let to = PushTo {
            remote: "origin".into(),
            branch: "fix".into(),
            ahead: 1,
            upstream: true,
            key: String::new(),
        };
        let r = |e: &str| {
            refusal(e, &to, PUSH_TIMEOUT)
                .lines()
                .next()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            r(
                "git push: ! [rejected] abc -> fix (fetch first)\nerror: failed to push some refs to 'x'"
            ),
            "not pushed: origin has newer commits on fix"
        );
        assert_eq!(
            r("git push: ! [remote rejected] abc -> fix (pre-receive hook declined)"),
            "not pushed: origin refused the push"
        );
        assert_eq!(
            r(
                "git push: fatal: could not read Username for 'https://github.com': terminal prompts disabled"
            ),
            "not pushed: git needs you to sign in"
        );
        assert_eq!(
            r("git push: tests failed\nerror: failed to push some refs to 'x'"),
            "not pushed: the pre-push hook failed"
        );
        assert_eq!(
            r("git push: fatal: something else"),
            "not pushed: git push failed"
        );
    }
}
