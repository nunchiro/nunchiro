//! Route, judge, and place-rule helpers for the ledger's merge and coordinator operations.
use super::super::*;

/// Every commit a yes let merge into the branch `place`'s checkout is on, whose `tip` the caller read (each task keeps
/// its own): the user's yes on a card counts on any branch, a no-card yes of the rules only on the branch it named. A
/// yes for the working branch ("Task work: ask me" is off by default) has no judge behind it, so its commit merged
/// into main is no reviewed work there. With a checkout that is not on a branch at `tip` (detached, or moved since
/// `tip` was read) no rules' yes counts.
pub(crate) fn granted_of(ledger: &Ledger, place: &Path, tip: &str) -> Result<Vec<String>, String> {
    let here = super::super::checkout::branch_at(place, tip);
    Ok(ledger
        .list()?
        .into_iter()
        .filter(|t| t.place == place)
        .flat_map(|t| {
            let ruled = t.granted_into.into_iter();
            let ruled = ruled.filter(|(_, into)| here.as_ref() == Some(into));
            t.granted.into_iter().chain(ruled.map(|(c, _)| c))
        })
        .collect())
}

/// The project checkout's HEAD commit; `None` when it has none or does not read.
pub(crate) fn head_of(project: &Path) -> Option<String> {
    crate::process::git_read(
        project,
        &["rev-parse", "HEAD"],
        std::time::Duration::from_secs(10),
    )
    .ok()
    .map(|o| String::from_utf8_lossy(&o).trim().to_string())
    .filter(|c| !c.is_empty())
}

pub(super) use super::super::checkout::branch_tip;
pub(crate) use super::super::checkout::checkout_branch;
#[cfg(test)]
pub(crate) use super::super::checkout::working_branch;
use super::super::checkout::{current_branch, default_by_name};

pub(crate) use super::super::remotes::{Remotes, remotes};

/// The remotes of `place` as git reads them now, with the core's memory kept: a remote on a host is remembered
/// (`Ledger::see_host`), and only that: a read that failed is careful for this pass (`Remotes::host`) and stores
/// nothing. Not remembered (the write failed): this pass is on the host's route all the same, and the next read of a
/// hosted remote stores it. Called at every merge ask and whenever the user's rules for the place are set.
pub(crate) fn seen_remotes(ledger: &Ledger, place: &Path) -> Remotes {
    let now = remotes(place);
    if now == Remotes::Hosted
        && let Err(e) = ledger.see_host(place)
    {
        eprintln!(
            "ledger: the hosted remote of {} was not remembered: {e}",
            place.display()
        );
    }
    now
}

/// Where reviewed work goes in `place`, by the user's rules (`merge_route`) and its remotes, from one read of the
/// checkout: the route, whether its branch is the default one, and, with the card, why the card is asked though the
/// rules asked for none (`OwnerAsk::Merge`). A caller takes the flag from here and never reads the branch again for
/// the same decision: a checkout that moves between two reads would give a route into main with the flag of a
/// working branch, and the judge would be skipped.
pub(super) fn route_here(
    ledger: &Ledger,
    rules: &Place,
    place: &Path,
) -> (Route, bool, Option<&'static str>) {
    let branch = checkout_branch(place, rules.default_branch.as_deref());
    let main = branch.as_ref().is_some_and(|(_, main)| *main);
    let hosted = seen_remotes(ledger, place).host();
    match merge_route(rules, branch, hosted) {
        // A project the core has seen with a remote on a host never merges into its default branch locally by the
        // rules: a session can remove that remote or turn it into a folder. The user's card, whose yes is the way.
        Route::Merge(_) if main && ledger.host_seen(place) => {
            (Route::Card, main, Some("host_gone"))
        }
        route => (route, main, None),
    }
}

/// What the user's merge rules give a reviewed task.
pub(super) enum Ruled {
    /// No card: the yes is stored, and this line tells the coordinator the route.
    Line(String),
    /// The owner decides by rule, by mode (`manual`), or on a fallback (`no_judge` or `host_gone`).
    Card { reason: Option<&'static str> },
}

/// Route a revision after the policy gate. An owner-only change never inherits a no-card route.
/// A proof must also match the destination judge before merging into the default branch.
pub(super) fn ruled(
    ledger: &Ledger,
    home: &Path,
    task: &Task,
    revision: &str,
    rules: &Place,
    need: &review::Need,
    now: u64,
) -> Result<Ruled, String> {
    if *need == review::Need::OwnerCard {
        return Ok(Ruled::Card {
            reason: Some("manual"),
        });
    }
    // One read of the checkout gives the route and whether it goes into the default branch.
    let (route, into_main, reason) = route_here(ledger, rules, &task.place);
    let Some(line) = route_line(&route, into_main, task, revision) else {
        return Ok(Ruled::Card { reason });
    };
    let (into, pr) = match &route {
        Route::Merge(b) => (b.clone(), false),
        Route::PullRequest(b) => (b.clone(), true),
        Route::Card => unreachable!("a card has no line"),
    };
    if into_main {
        // Into main with no card only behind a check that depends on no model: with no judge (none set, and no test
        // command committed on the branch the work goes into) the user's card stays, on either route, and says why.
        let Some(judge) = judge_on(rules, &task.place, &into) else {
            return Ok(Ruled::Card {
                reason: Some("no_judge"),
            });
        };
        // The core runs the user's judge on the reviewed files first: in each worktree at exactly its reviewed
        // commit, sandboxed, never as the owner (judge.rs); files that moved while it ran are no longer the ones the
        // review and the judge saw.
        if *need == review::Need::Proof {
            review::require_proof(task, Some(revision), Some(&judge))?;
        } else {
            judge_task(home, task, &judge, revision)?;
        }
        if revision_of(task).as_deref() != Some(revision) {
            // After the judge ran (only its log is written): no yes is stored and no note says it passed, so nothing
            // may merge. The files are not the reviewed ones any more: the next pass is a new review of them and a
            // new ask, which runs the judge again.
            return Err(format!(
                "task {}'s files changed while the judge ran: nothing was merged; have them reviewed again",
                task.id
            ));
        }
    }
    // The judge may have run for minutes: the rules and the checkout are read again, and only the route they still
    // give is stored. Changed to the card, the card is raised; changed to another route, the coordinator asks again.
    let rules_now = ledger.try_place(&task.place)?;
    if rules_now.review_paths != rules.review_paths
        || review::effective_way(&rules_now) != review::effective_way(rules)
        || rules_now.default_branch != rules.default_branch
        || revision_of(task).as_deref() != Some(revision)
    {
        return Err(
            "the user's merge rules changed while this was decided: nothing was merged; ask again"
                .into(),
        );
    }
    if *need == review::Need::Proof {
        review::require_proof(
            task,
            close::prove_revision(task).as_deref(),
            judge_of(&rules_now, &task.place).as_deref(),
        )?;
    }
    let (route_now, main_now, reason_now) = route_here(ledger, &rules_now, &task.place);
    // The same route means the same branch, the same default-branch flag and the same judge as the one that ran.
    if route_now == route && main_now == into_main && rules_now.judge == rules.judge {
        // After the judge ran (only its log is written). Failing, no yes is stored and no note says it passed, so
        // nothing may merge and the coordinator hears the error; its next ask runs the judge again.
        grant_checked(ledger, task, revision, &into, pr, &rules_now, now)?;
        // The note only once the yes is stored: "Test command passed" never stands for a pass that let nothing merge. The
        // note is best effort (project_notes logs a failed write); the yes does not depend on it.
        if into_main {
            let line = format!("Test command passed · {}", task.title);
            crate::project_notes::progress(home, &task.place, &line, "core", false);
        }
        crate::events::tasks(&task.place);
        return Ok(Ruled::Line(line));
    }
    if route_now != Route::Card {
        // After the judge ran (only its log is written): no yes is stored and no note says it passed. The next ask
        // reads the rules and the checkout in force then, and runs the judge again.
        return Err(format!(
            "the user's rules or the checkout changed while the judge ran: nothing was merged; ask to merge task {} again",
            task.id
        ));
    }
    Ok(Ruled::Card { reason: reason_now })
}

/// Turning on owner approval during a judge run should raise a card. Only changes to
/// the task or the evidence required for approval invalidate the check behind that card.
pub(super) fn card_current(ledger: &Ledger, task: &Task, rules: &Place) -> Result<bool, String> {
    let stored = ledger.read()?;
    let current = stored.places.get(&task.place).cloned().unwrap_or_default();
    Ok(
        review::effective_way(&current) == review::effective_way(rules)
            && current.review_paths == rules.review_paths
            && current.default_branch == rules.default_branch
            && current.judge == rules.judge
            && stored
                .tasks
                .iter()
                .any(|t| t.id == task.id && t.seq == task.seq && close::mergeable(t)),
    )
}

/// Recheck the task and the policy in the same ledger transaction as the no-card grant.
fn grant_checked(
    ledger: &Ledger,
    task: &Task,
    revision: &str,
    into: &str,
    pr: bool,
    rules: &Place,
    now: u64,
) -> Result<(), String> {
    ledger.change(|stored| {
        let current = stored.places.get(&task.place).cloned().unwrap_or_default();
        let t = stored.tasks.iter_mut()
            .find(|t| t.id == task.id && t.seq == task.seq && close::mergeable(t))
            .filter(|_| current == *rules)
            .ok_or("the user's merge rules changed while this was decided: nothing was merged; ask again")?;
        for sha in revision.split_whitespace() {
            let pair = (sha.to_owned(), into.to_owned());
            if !t.granted_into.contains(&pair) {t.granted_into.push(pair);}
        }
        t.merge = Some(MergeOk {revision: revision.into(), at: now, into: Some(into.into()), pr, reopened: false});
        t.updated = now;
        Ok(((), true))
    })
}

/// The no-card line of `route` for `task`. Into the default branch of a repository whose remotes are all folders on
/// this Mac the merge stays local, so the line also says never to push.
pub(super) fn route_line(
    route: &Route,
    into_main: bool,
    task: &Task,
    revision: &str,
) -> Option<String> {
    let line = route.line(&task.id, &task.title, revision)?;
    Some(match route {
        Route::Merge(branch) if into_main && remotes(&task.place) == Remotes::Local => {
            format!(
                "{line} The remote here is a folder on this Mac, no pull-request host: the merge stays local, never push {branch}."
            )
        }
        _ => line,
    })
}

/// Where reviewed task work goes, by the user's rules.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// The user's card first.
    Card,
    /// Merged locally into this branch, with no card.
    Merge(String),
    /// Into this default branch through a pull request and its green checks, with no card; never a direct push.
    PullRequest(String),
}

/// The route for a checkout on `branch` (`(name, default)`, `None` when unreadable): the working branch follows "Task
/// work: ask me", the default branch "Into main: ask me". A repository with a remote on a host (`remotes`) changes its
/// default branch only through a pull request.
pub(crate) fn merge_route(p: &Place, branch: Option<(String, bool)>, remote: bool) -> Route {
    match branch {
        Some((b, false)) if !p.ask_merge => Route::Merge(b),
        Some((b, true)) if !p.ask_main && remote => Route::PullRequest(b),
        Some((b, true)) if !p.ask_main => Route::Merge(b),
        _ => Route::Card,
    }
}

impl Route {
    /// What the coordinator is told when no card is needed; `None` for the card.
    pub(crate) fn line(&self, task: &str, title: &str, revision: &str) -> Option<String> {
        Some(match self {
            Route::Card => return None,
            Route::Merge(branch) => format!(
                "No card needed: the user's rules here let approved task work merge into {branch}. Merge task {task} \
                 ({title}) now into {branch}, exactly the approved commit as a merge commit (`git merge --no-ff {revision}`), with the message \
                 \"Merge task {task}: {title}\"."
            ),
            Route::PullRequest(branch) => format!(
                "No card needed: the user's rules here let approved work go into {branch}, through a pull request. Open a \
                 pull request of exactly the approved commit {revision} into {branch}, titled \"{title}\", and merge it \
                 only once its required checks are green. Never push to {branch} directly."
            ),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileChange {
    pub path: String,
    pub status: char,
    pub lines: u32,
    pub binary: bool,
}

/// Both listings must be complete and agree on every literal path.
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(PartialEq))]
pub(crate) enum Diff {
    Known { files: Vec<FileChange> },
    Unknown,
}

impl Diff {
    pub(crate) fn kind(&self) -> Option<String> {
        match self {
            Self::Known { files } => crate::team::track::kind_of(
                &files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
            ),
            Self::Unknown => None,
        }
    }
    pub(crate) fn lines(&self) -> Option<u32> {
        match self {
            Self::Known { files } => {
                Some(files.iter().fold(0u32, |n, f| n.saturating_add(f.lines)))
            }
            Self::Unknown => None,
        }
    }
}

#[cfg(test)]
pub(crate) fn touched<'a>(diff: &'a Diff, paths: &[String]) -> Option<&'a str> {
    match diff {
        Diff::Known { files } => files
            .iter()
            .find(|f| under(&f.path, paths))
            .map(|f| f.path.as_str()),
        Diff::Unknown => (!paths.is_empty()).then_some("unknown files (could not read the diff)"),
    }
}

fn parse_changes(names: &str, stats: &str) -> Option<Vec<FileChange>> {
    if [names, stats]
        .iter()
        .any(|s| !s.is_empty() && !s.ends_with('\0'))
    {
        return None;
    }
    let mut names = names.split_terminator('\0');
    let mut files = Vec::new();
    for stat in stats.split_terminator('\0') {
        let status = match names.next()?.as_bytes() {
            [s @ (b'A' | b'M' | b'D' | b'T')] => char::from(*s),
            _ => return None,
        };
        let mut parts = stat.splitn(3, '\t');
        let (added, deleted, path) = (parts.next()?, parts.next()?, parts.next()?);
        if path.is_empty() || names.next()? != path {
            return None;
        }
        let binary = (added, deleted) == ("-", "-");
        let lines = if binary {
            0
        } else {
            added
                .parse::<u32>()
                .ok()?
                .checked_add(deleted.parse().ok()?)?
        };
        files.push(FileChange {
            path: path.into(),
            status,
            lines,
            binary,
        });
    }
    names.next().is_none().then_some(files)
}

/// One commit per worktree in revision order. A missing or dirty pin must never fall back to HEAD.
pub(crate) fn changed(task: &Task, revision: Option<&str>) -> Diff {
    match changed_files(task, revision) {
        Some(files) => Diff::Known { files },
        None => Diff::Unknown,
    }
}

fn changed_files(task: &Task, revision: Option<&str>) -> Option<Vec<FileChange>> {
    let mut files = Vec::new();
    let mut pins = revision.unwrap_or_default().split_whitespace();
    let base = head_of(&task.place).filter(|s| crate::diff::valid_sha(s))?;
    for wt in &task.worktrees {
        // Git would otherwise walk up from an empty replacement folder into a parent checkout.
        if !wt.is_dir() || !wt.join(".git").exists() {
            return None;
        }
        let read = |args: &[&str]| {
            let bytes =
                crate::process::git_read(wt, args, std::time::Duration::from_secs(10)).ok()?;
            String::from_utf8(bytes).ok()
        };
        let tip = match revision {
            Some(_) => pins.next()?.to_owned(),
            None => head_of(wt)?,
        };
        if !crate::diff::valid_sha(&tip) {
            return None;
        }
        let fork = read(&["merge-base", &base, &tip])?;
        if !crate::diff::valid_sha(fork.trim()) {
            return None;
        }
        let diff = |format| {
            read(&[
                "diff",
                "--no-renames",
                "-z",
                format,
                "--no-relative",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=none",
                fork.trim(),
                &tip,
                "--",
            ])
        };
        files.extend(parse_changes(&diff("--name-status")?, &diff("--numstat")?)?);
    }
    pins.next().is_none().then_some(files)
}

/// A changed parent can replace a protected subtree with a symlink or gitlink.
pub(crate) fn under(file: &str, paths: &[String]) -> bool {
    fn normalize(path: &str) -> String {
        path.split(['/', '\\'])
            .filter(|part| !part.is_empty() && *part != ".")
            .collect::<Vec<_>>()
            .join("/")
            .to_lowercase()
            .to_uppercase()
    }
    fn ancestor(parent: &str, child: &str) -> bool {
        child
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('/'))
    }
    let file = normalize(file);
    paths.iter().any(|path| {
        let path = normalize(path);
        path.is_empty() || file == path || ancestor(&path, &file) || ancestor(&file, &path)
    })
}

/// The user's judge on `task`'s worktrees, each at its reviewed commit: `revision` names one commit per worktree, in
/// their order (`revision_of`). The commits come from the review, never from what is checked out when this runs: the
/// judge refuses a tree that is anywhere else (judge.rs), so what passes is what the review saw. Its output is in
/// `judge/<task>.log`.
pub(crate) fn judge_task(
    home: &Path,
    task: &Task,
    judge: &str,
    revision: &str,
) -> Result<(), String> {
    let commits: Vec<&str> = revision.split_whitespace().collect();
    if commits.len() != task.worktrees.len() {
        return Err(format!(
            "task {}'s review names {} commits for {} worktrees: nothing was judged; have it reviewed again",
            task.id,
            commits.len(),
            task.worktrees.len()
        ));
    }
    let trees: Vec<_> = task
        .worktrees
        .iter()
        .zip(commits)
        .map(|(w, commit)| crate::judge::Tree {
            repo: w.clone(),
            commit: commit.to_string(),
        })
        .collect();
    let log = home.join("judge").join(format!("{}.log", task.id));
    crate::judge::run(judge, &trees, home, crate::judge::LIMIT, &log)
        .inspect_err(|e| Ledger::open(home).judged(&task.id, judge, e))
}

/// The room line a session gets when the user names it the coordinator: its place, the rules and where to start.
pub(crate) fn coordinator_line(name: &str, p: &Place, project: &Path) -> String {
    format!(
        "The user made this session the coordinator of {name}. {} Run `nunchiro task list` first.",
        rule_sentences(p, project)
    )
}

/// "Open as file": the playbook file's path, the file written from the rules in force when it is not there yet.
pub(crate) fn playbook_file(ledger: &Ledger, place: &Path) -> crate::api::Reply {
    let file = crate::playbook::path(place);
    if !file.exists() {
        crate::playbook::written(ledger.home(), place, &ledger.place(place));
    }
    crate::api::Reply::Text {
        text: file.display().to_string(),
    }
}

/// The one refusal of every rule a session asks to change: the invariant.
pub(crate) const RULES_USER_ONLY: &str = "only the user changes this place's rules (Settings > Projects, on the project's page: Worktrees for merging, General for machines, Lead and rules for reviews, tests and runs); an agent cannot change them";

fn apply_place_machine_rule(p: &mut Place, op: &str, text: &str) -> Result<(), String> {
    match op {
        "default-machine" => {
            p.default_machine = if text.is_empty() || text == "this-mac" {
                None
            } else {
                Some(text.to_string())
            };
        }
        "runs-on" => match text {
            "" | "default" => {
                p.runs_on = None;
                p.default_machine = None;
            }
            "this" | "this-mac" => {
                p.runs_on = Some("this".into());
                p.default_machine = None;
            }
            "any" => {
                p.runs_on = Some("any".into());
                p.default_machine = None;
            }
            alias => {
                p.runs_on = None;
                p.default_machine = Some(alias.to_string());
            }
        },
        "needs" => {
            let items: Vec<String> = text
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            p.needs = if items.is_empty() {
                vec![]
            } else {
                crate::machines::policy::validate_needs(&items)?
            };
        }
        _ => {}
    }
    Ok(())
}

/// One rule of `p` from the user's words, checked. `coordinator` is the session `ops` already checked for that op.
pub(crate) fn rule(
    p: &mut Place,
    op: &str,
    text: &str,
    coordinator: Option<String>,
) -> Result<(), String> {
    let on_off = |what: &str| match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("{what} is on or off")),
    };
    match op {
        "main-ask" => p.ask_main = on_off("asking before merging into main")?,
        // Both merge rules as one choice, so two windows never leave a mix of two choices.
        "merge-rule" => {
            (p.ask_main, p.ask_merge) = match text {
                "default" => (true, false),
                "every" => (true, true),
                "never" => (false, false),
                _ => return Err("asking before a merge is default, every or never".into()),
            }
        }
        // Empty: none named again. That the branch exists is the caller's check (it has the project).
        "default-branch" => p.default_branch = Some(text.to_string()).filter(|t| !t.is_empty()),
        "default-machine" | "runs-on" | "needs" => apply_place_machine_rule(p, op, text)?,
        "small-fixes" => p.small_fixes = on_off("small fixes")?,
        "heavy" => {
            p.one_heavy = match text {
                "one" => true,
                "auto" => false,
                _ => return Err("heavy work on this Mac is auto or one".into()),
            }
        }
        "reviewer-family" => p.reviewer_family = on_off("a reviewer from another model family")?,
        "coordinator" => p.coordinator = coordinator,
        // `default`: the project's test command again; an empty judge is none.
        "judge" => {
            p.judge = match text {
                "default" => None,
                t if t.chars().count() > JUDGE_MAX || t.contains('\n') => {
                    return Err(format!(
                        "a judge is one command line of at most {JUDGE_MAX} characters"
                    ));
                }
                t => Some(t.to_string()),
            }
        }
        "review-paths" => {
            let paths: Vec<String> = text
                .lines()
                .map(|l| l.trim().trim_start_matches("./").to_string())
                .filter(|l| !l.is_empty())
                .collect();
            if paths.len() > REVIEW_PATHS_MAX
                || paths
                    .iter()
                    .any(|l| l.len() > 200 || l.starts_with('/') || l.split('/').any(|c| c == ".."))
            {
                return Err(format!(
                    "required review paths are at most {REVIEW_PATHS_MAX} paths inside the project"
                ));
            }
            p.review_paths = paths;
        }
        "unattended" => {
            if !["card", "act"].contains(&text) {
                return Err("before an unattended run: card or act".into());
            }
            p.unattended = text.into();
        }
        "proof" => {
            if !["claim", "core"].contains(&text) {
                return Err("proof must be claim or core".into());
            }
            p.proof = text.into();
        }
        _ => return Err("unknown rule".into()),
    }
    Ok(())
}
const JUDGE_MAX: usize = 300;
const REVIEW_PATHS_MAX: usize = 20;

/// The judge of the place's goal run: the one the user set on its card, else the place's.
pub(crate) fn run_judge_of(p: &Place, project: &Path) -> Option<String> {
    match p.direction.as_ref().and_then(|d| d.judge.as_ref()) {
        Some(j) => Some(j.clone()).filter(|j| !j.trim().is_empty()),
        None => judge_of(p, project),
    }
}

/// The judge a place uses: the user's, else the project's test command; `None` when there is none.
pub(crate) fn judge_of(p: &Place, project: &Path) -> Option<String> {
    match &p.judge {
        Some(j) => Some(j.clone()).filter(|j| !j.trim().is_empty()),
        None if p.default_branch.is_some() => {
            let pin = branch_tip(project, p.default_branch.as_deref()?)?;
            manifests_at(project, &pin)
        }
        None => judge_default(project),
    }
}

/// The judge for work that goes into `branch`, the checked-out default branch a merge ask read (`route_here`): the
/// user's, else the test command of the manifests committed on that very branch. The branch being merged into, never
/// one found by a name a session can point elsewhere (`origin/HEAD` is a local ref; a branch called `main` can be
/// made beside the real default branch), so a task's own commit never supplies the judge of its own merge.
fn judge_on(p: &Place, project: &Path, branch: &str) -> Option<String> {
    match &p.judge {
        Some(j) => Some(j.clone()).filter(|j| !j.trim().is_empty()),
        None => manifests_at(project, &format!("refs/heads/{branch}")),
    }
}

/// The project's test command as the rule sentences and Settings' Judge row name it: read from the checked-out branch
/// when its name makes it the default one (what a merge ask would use, `judge_on`), else from the default branch found
/// by name (`default_head`), else, when no branch has such a name, from the checked-out one (in doubt it is the
/// default branch, as for the route).
pub(crate) fn judge_default(project: &Path) -> Option<String> {
    let head = |branch: String| format!("refs/heads/{branch}");
    let at = match current_branch(project) {
        Some(branch) if default_by_name(project, &branch) => head(branch),
        here => default_head(project).or(here.map(head))?,
    };
    manifests_at(project, &at)
}

/// The test command the manifests committed at `at` (a branch or a commit) name: Cargo, then a `test` script of
/// package.json (run with pnpm when a pnpm lock is committed too, else npm). Both: one after the other. Never the
/// working tree: a file a session wrote names no judge.
fn manifests_at(project: &Path, at: &str) -> Option<String> {
    // `./`: the project's own folder, also when it is a folder inside a larger repository.
    let git = |how: &str, file: &str| {
        crate::process::git_read(
            project,
            &["cat-file", how, &format!("{at}:./{file}")],
            std::time::Duration::from_secs(10),
        )
    };
    let node = git("-p", "package.json")
        .ok()
        .and_then(|t| serde_json::from_slice::<serde_json::Value>(&t).ok())
        .filter(|v| v["scripts"]["test"].is_string())
        .map(|_| {
            if git("-e", "pnpm-lock.yaml").is_ok() {
                "pnpm test"
            } else {
                "npm test"
            }
        });
    let cargo = git("-e", "Cargo.toml").is_ok().then_some("cargo test");
    let both: Vec<&str> = node.into_iter().chain(cargo).collect();
    (!both.is_empty()).then(|| both.join(" && "))
}

/// The commit of the project's default branch found by name: the local branch named like origin's default one, else
/// `main`, else `master`. A fallback for words only (`judge_default`): a session can move these names, so no merge is
/// judged by it. `None` when there is none.
fn default_head(project: &Path) -> Option<String> {
    let origin = crate::auto_pull::origin_default(project).ok();
    origin
        .iter()
        .map(String::as_str)
        .chain(["main", "master"])
        .find_map(|name| branch_tip(project, name))
}

/// The rule sentences a coordinator is told: the switchboard's values in words (its brief and its room line when the
/// user changes one). No method: how to plan and split the work is the coordinator's own.
pub(crate) fn rule_sentences(p: &Place, project: &Path) -> String {
    let mut out = vec![if p.ask_main {
        "Merging into main asks the user (`nunchiro task ask-merge <id>` raises the card)."
            .to_string()
    } else if judge_of(p, project).is_none() {
        "Merging into main asks the user while no test command is set for this place (`nunchiro task ask-merge <id>` raises the card); only the user sets one.".to_string()
    } else {
        "Merging into main needs no card: the review and the judge must pass. A repository with a remote on a host goes through a pull request and its green checks, never a direct push; where the only remote is a folder on this Mac the merge stays local: never push it.".to_string()
    }];
    out.push(if p.ask_merge {
        "Merging task work into your working branch asks the user.".into()
    } else if p.default_branch.is_none() {
        "Every branch counts as the default one, under the rule for main, until the user names the default branch (`nunchiro task default-branch <name> --project DIR` in the user's shell).".into()
    } else {
        "Reviewed task work merges into your working branch without a card.".into()
    });
    out.push(if p.small_fixes {
        "Small fixes: you may make them yourself on your own branch.".into()
    } else {
        "Small fixes go to a task like any other work.".into()
    });
    out.push(crate::team::guide::reviewer_family(p.reviewer_family).into());
    out.push(match judge_of(p, project) {
        Some(j) => {
            format!("The judge is `{j}`: work is done only when it passes. You cannot change it.")
        }
        None => "There is no judge command here.".into(),
    });
    if !p.review_paths.is_empty() {
        out.push(format!(
            "A Reviewer must pass every change under {}.",
            p.review_paths.join(", ")
        ));
    }
    if let Some(d) = p.direction.as_ref().filter(|d| d.runs()) {
        out.push(goal::sentence(d, run_judge_of(p, project).as_deref()));
    }
    out.push("Only the user changes these rules, your permissions or the judge, and only the user approves for the user.".into());
    out.join(" ")
}

#[cfg(test)]
pub(crate) fn policy_git(repo: &Path, args: &[&str]) {
    let out = crate::process::command("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

#[test]
fn diff_stats_keep_literal_paths_and_reject_partial_results() {
    let files = parse_changes("M\0a\tb\0D\0image\0", "2\t3\ta\tb\0-\t-\timage\0").unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(
        (files[0].path.as_str(), files[0].status, files[0].lines),
        ("a\tb", 'M', 5)
    );
    assert!(files[1].binary);
    assert_eq!(files[1].status, 'D');
    for (names, stats) in [
        ("A\0x\0", "1\t0\ty\0"),
        ("A\0x\0", "1\t0\tx"),
        ("A\0x\0", "-\t0\tx\0"),
        ("M\0x\0", ""),
        ("", "0\t1\tx\0"),
        ("M\0x\0", "4294967295\t1\tx\0"),
    ] {
        assert!(parse_changes(names, stats).is_none());
    }
}

// Keep unreviewed stretches separate: a reviewed landing must neither add its paths
// to another task nor hide a protected touch made just before or after it.
pub(crate) fn checkout_changes(task: &Task, pin: Option<&str>, all: &[Task]) -> Diff {
    checkout_files(task, pin, all).map_or(Diff::Unknown, |files| Diff::Known { files })
}

fn checkout_read(task: &Task, args: &[&str]) -> Option<String> {
    String::from_utf8(
        crate::process::git_read(&task.place, args, std::time::Duration::from_secs(10)).ok()?,
    )
    .ok()
}

fn checkout_files(task: &Task, pin: Option<&str>, all: &[Task]) -> Option<Vec<FileChange>> {
    let tip = pin.filter(|p| crate::diff::valid_sha(p))?;
    let base = task
        .checkout_base
        .as_deref()
        .filter(|p| crate::diff::valid_sha(p))?;
    if base == tip {
        return Some(vec![]);
    }
    let here = super::super::checkout::branch_at(&task.place, tip);
    let accounted = |sha: &str| {
        all.iter()
            .filter(|t| {
                t.place == task.place && t.id != task.id && t.checkout_base.as_deref() != Some(sha)
            })
            .any(|t| {
                review::passed(t, Some(sha))
                    || t.granted.iter().any(|s| s == sha)
                    || t.granted_into
                        .iter()
                        .any(|(s, b)| s == sha && here.as_ref() == Some(b))
            })
    };
    let history = checkout_read(
        task,
        &[
            "log",
            "--first-parent",
            "--format=%H %P",
            &format!("{base}..{tip}"),
            "--",
        ],
    )?;
    let mut end = tip;
    let mut files = vec![];
    let mut previous = tip;
    for row in history.lines() {
        let mut fields = row.split_whitespace();
        let commit = fields.next()?;
        let parent = fields.next()?;
        if commit != previous {
            return None;
        }
        previous = parent;
        // A merge may carry edits beyond the reviewed side. Compare against Git's
        // automatic remerge, and keep the entire merge on conflict or probe failure.
        let covered = accounted(commit)
            || fields.next().is_some_and(|side| {
                fields.next().is_none()
                    && accounted(side)
                    && checkout_read(task, &["merge-tree", "--write-tree", parent, side])
                        .is_some_and(|merged| {
                            checkout_read(task, &["rev-parse", &format!("{commit}^{{tree}}")])
                                .is_some_and(|tree| merged == tree)
                        })
            });
        if covered {
            if end != commit {
                files.extend(checkout_span(task, commit, end)?);
            }
            end = parent;
        }
    }
    if previous != base {
        return None;
    }
    if end != base {
        files.extend(checkout_span(task, base, end)?);
    }
    Some(files)
}

fn checkout_span(task: &Task, base: &str, tip: &str) -> Option<Vec<FileChange>> {
    let read = |args: &[&str]| checkout_read(task, args);
    let diff = |format| {
        read(&[
            "diff",
            "--no-renames",
            "-z",
            format,
            "--no-relative",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=none",
            base,
            tip,
            "--",
        ])
    };
    let mut files = parse_changes(&diff("--name-status")?, &diff("--numstat")?)?;
    let range = format!("{base}..{tip}");
    let touched = read(&[
        "log",
        "--first-parent",
        "--diff-merges=first-parent",
        "--format=",
        "--name-only",
        "--no-renames",
        "-z",
        "--no-relative",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        &range,
        "--",
    ])?;
    let mut seen: std::collections::BTreeSet<_> = files.iter().map(|f| f.path.clone()).collect();
    for path in touched.split_terminator('\0').filter(|s| !s.is_empty()) {
        if seen.insert(path.to_owned()) {
            files.push(FileChange {
                path: path.into(),
                status: 'M',
                lines: 0,
                binary: false,
            });
        }
    }
    Some(files)
}
