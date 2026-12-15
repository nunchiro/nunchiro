//! `nunchiro tree list|remove|prune`: inspect and clean up projects in the sidebar tree
//! exclusively through the running core RPC (never mutating `tree.toml` directly on disk).
use nunchiro_core::{
    api::*,
    tree::{FOLDER_CHECK_BOUND, FolderState, Tree, TreeEdit, folder_state_within},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};

pub const USAGE: &str = "nunchiro tree list [--json]\nnunchiro tree remove <PATH> [--close-sessions]\nnunchiro tree prune [--close-sessions] [--dry-run]";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Help,
    List { json: bool },
    Remove { path: String, close_sessions: bool },
    Prune { close_sessions: bool, dry_run: bool },
}

pub(crate) fn parse(args: &[String]) -> Result<Command, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["--help"] | ["-h"] => Ok(Command::Help),
        ["list", rest @ ..] => parse_list(rest),
        ["remove", rest @ ..] => parse_remove(rest),
        ["prune", rest @ ..] => parse_prune(rest),
        _ => Err(format!("usage:\n{USAGE}")),
    }
}

fn parse_list(args: &[&str]) -> Result<Command, String> {
    let mut json = false;
    for &arg in args {
        match arg {
            "--help" | "-h" => return Ok(Command::Help),
            "--json" => json = true,
            other => return Err(format!("unknown tree list option {other}\n{USAGE}")),
        }
    }
    Ok(Command::List { json })
}

fn parse_remove(args: &[&str]) -> Result<Command, String> {
    let (mut path, mut close_sessions) = (None::<String>, false);
    for &arg in args {
        match arg {
            "--help" | "-h" => return Ok(Command::Help),
            "--close-sessions" => close_sessions = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown tree remove option {other}\n{USAGE}"));
            }
            raw => {
                if path.is_some() {
                    return Err("usage: nunchiro tree remove <PATH> [--close-sessions]".into());
                }
                path = Some(raw.to_string());
            }
        }
    }
    let path = path.ok_or("usage: nunchiro tree remove <PATH> [--close-sessions]")?;
    Ok(Command::Remove {
        path,
        close_sessions,
    })
}

fn parse_prune(args: &[&str]) -> Result<Command, String> {
    let (mut close_sessions, mut dry_run) = (false, false);
    for &arg in args {
        match arg {
            "--help" | "-h" => return Ok(Command::Help),
            "--close-sessions" => close_sessions = true,
            "--dry-run" => dry_run = true,
            other => return Err(format!("unknown tree prune option {other}\n{USAGE}")),
        }
    }
    Ok(Command::Prune {
        close_sessions,
        dry_run,
    })
}

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    match parse(args)? {
        Command::Help => {
            println!("{USAGE}");
            Ok(())
        }
        Command::List { json } => {
            super::ensure_core(home)?;
            let tree = fetch_tree(home)?;
            let folders = fetch_project_folders(home)?;
            print_list(&tree, &folders, json)
        }
        Command::Remove {
            path,
            close_sessions,
        } => {
            super::ensure_core(home)?;
            let removed = remove_path(home, &path, close_sessions)?;
            println!("removed {removed}");
            Ok(())
        }
        Command::Prune {
            close_sessions,
            dry_run,
        } => {
            super::ensure_core(home)?;
            prune(home, close_sessions, dry_run)
        }
    }
}

fn fetch_tree(home: &Path) -> Result<Tree, String> {
    match super::call(home, Request::Tree(TreeReq::TreeGet))? {
        Reply::Tree { tree } => Ok(tree),
        _ => Err("unexpected tree reply".into()),
    }
}

fn fetch_sessions(home: &Path) -> Result<Vec<Session>, String> {
    match super::call(home, Request::Session(SessionReq::List))? {
        Reply::Snapshot { sessions, .. } => Ok(sessions),
        _ => Err("unexpected session list reply".into()),
    }
}

fn fetch_project_folders(home: &Path) -> Result<BTreeMap<String, FolderState>, String> {
    match super::call(home, Request::ProjectFolders)? {
        Reply::ProjectFolders { folders, .. } => Ok(folders),
        _ => Err("unexpected project folders reply".into()),
    }
}

/// Lists worktrees without passing `project` to the core so missing project folders
/// are not rejected by `canonicalize` (matching `web/src/tree/Dialogs.tsx`).
fn fetch_worktrees(home: &Path, project: &str) -> Result<Vec<Worktree>, String> {
    match super::call(
        home,
        Request::Worktree {
            operation: "list".into(),
            project: None,
            path: None,
            branch: None,
            base: String::new(),
            label: String::new(),
            from: None,
            confirm: None,
        },
    )? {
        Reply::Worktrees { worktrees, .. } => Ok(worktrees
            .into_iter()
            .filter(|w| w.project.to_string_lossy() == project)
            .collect()),
        _ => Err("unexpected worktree list reply".into()),
    }
}

fn folder_state_for(folders: &BTreeMap<String, FolderState>, project: &str) -> FolderState {
    folders
        .get(project)
        .copied()
        .unwrap_or_else(|| folder_state_within(Path::new(project), FOLDER_CHECK_BOUND))
}

fn folder_state_json(state: FolderState) -> &'static str {
    match state {
        FolderState::Ok => "ok",
        FolderState::Missing => "missing",
        FolderState::Offline => "offline",
        FolderState::NoAccess => "no_access",
    }
}

fn folder_state_label(state: FolderState) -> &'static str {
    match state {
        FolderState::Ok => "ok",
        FolderState::Missing => "missing",
        FolderState::Offline => "offline",
        FolderState::NoAccess => "no access",
    }
}

fn tree_edit(home: &Path, edit: TreeEdit) -> Result<Tree, String> {
    match super::call(home, Request::Tree(TreeReq::TreeEdit { edit }))? {
        Reply::Tree { tree } => Ok(tree),
        _ => Err("unexpected tree edit reply".into()),
    }
}

pub(crate) fn tree_projects(tree: &Tree) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for p in &tree.added {
        set.insert(p.clone());
    }
    for g in &tree.groups {
        for p in &g.projects {
            set.insert(p.clone());
        }
    }
    for p in &tree.pins {
        set.insert(p.clone());
    }
    for p in tree.names.keys() {
        set.insert(p.clone());
    }
    set
}

fn is_account_tab(s: &Session) -> bool {
    s.kind == AgentKind::Shell && s.account_tab
}

fn project_sessions<'a>(
    sessions: &'a [Session],
    project: &str,
) -> (Vec<&'a Session>, Vec<&'a Session>) {
    let mut running = Vec::new();
    let mut non_running = Vec::new();
    for s in sessions {
        if is_account_tab(s) || s.machine.is_some() {
            continue;
        }
        if s.project.to_string_lossy() != project {
            continue;
        }
        if s.state == SessionState::Running {
            running.push(s);
        } else if !(s.side_chat && s.state == SessionState::Closed) {
            non_running.push(s);
        }
    }
    (running, non_running)
}

pub(crate) fn elsewhere_sessions<'a>(
    sessions: &'a [Session],
    project: &str,
    worktrees: &[Worktree],
) -> Vec<&'a Session> {
    let project_path = Path::new(project);
    sessions
        .iter()
        .filter(|s| {
            !is_account_tab(s)
                && s.machine.is_none()
                && s.project.to_string_lossy() == project
                && s.cwd != project_path
                && !worktrees.iter().any(|w| s.cwd.starts_with(&w.path))
        })
        .collect()
}

fn removal_sessions<'a>(
    sessions: &'a [Session],
    project: &str,
    worktrees: &[Worktree],
    close_sessions: bool,
) -> Result<Vec<&'a Session>, String> {
    if !worktrees.is_empty() {
        return Err(format!(
            "project has {} listed worktree(s); remove them first",
            worktrees.len()
        ));
    }
    let elsewhere = elsewhere_sessions(sessions, project, worktrees);
    if !elsewhere.is_empty() {
        return Err(format!(
            "project has {} session(s) in another folder outside its project directory and listed worktrees; close them first",
            elsewhere.len()
        ));
    }
    let (running, non_running) = project_sessions(sessions, project);
    if !running.is_empty() {
        return Err("project has running sessions; stop them first".into());
    }
    if !non_running.is_empty() && !close_sessions {
        return Err(format!(
            "project has {} non-running session(s); pass --close-sessions to close them first",
            non_running.len()
        ));
    }
    Ok(non_running)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub(crate) fn resolve_project_path(raw: &str, known: &BTreeSet<String>) -> Result<String, String> {
    let abs = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        std::path::absolute(raw).map_err(|e| e.to_string())?
    };
    let normalized = normalize_lexical(&abs).to_string_lossy().into_owned();
    if let Ok(canon) = std::fs::canonicalize(raw) {
        let canon_str = canon.to_string_lossy().into_owned();
        if known.contains(&canon_str) {
            return Ok(canon_str);
        }
        if known.contains(raw) {
            return Ok(raw.to_string());
        }
        if known.contains(&normalized) {
            return Ok(normalized);
        }
        return Ok(canon_str);
    }
    if known.contains(raw) {
        return Ok(raw.to_string());
    }
    Ok(normalized)
}

fn print_list(
    tree: &Tree,
    folders: &BTreeMap<String, FolderState>,
    json_out: bool,
) -> Result<(), String> {
    let projects = tree_projects(tree);
    let group_of: BTreeMap<&str, &str> = tree
        .groups
        .iter()
        .flat_map(|g| {
            g.projects
                .iter()
                .map(move |p| (p.as_str(), g.name.as_str()))
        })
        .collect();
    let pinned: BTreeSet<&str> = tree.pins.iter().map(String::as_str).collect();
    let added: BTreeSet<&str> = tree.added.iter().map(String::as_str).collect();
    if json_out {
        let rows: Vec<serde_json::Value> = projects
            .iter()
            .map(|p| {
                let state = folder_state_for(folders, p);
                json!({
                    "path": p,
                    "name": tree.names.get(p),
                    "group": group_of.get(p.as_str()).copied(),
                    "pinned": pinned.contains(p.as_str()),
                    "added": added.contains(p.as_str()),
                    "state": folder_state_json(state),
                })
            })
            .collect();
        let out = json!({
            "projects": rows,
            "groups": tree.groups,
            "pins": tree.pins,
            "added": tree.added,
            "names": tree.names,
        });
        println!(
            "{}",
            serde_json::to_string(&out).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if projects.is_empty() {
        println!("No projects in tree.");
        return Ok(());
    }
    for p in &projects {
        let state = folder_state_label(folder_state_for(folders, p));
        let mut meta = Vec::new();
        if let Some(name) = tree.names.get(p) {
            meta.push(format!("name: {name}"));
        }
        if let Some(group) = group_of.get(p.as_str()) {
            meta.push(format!("group: {group}"));
        }
        if pinned.contains(p.as_str()) {
            meta.push("pinned".into());
        }
        if meta.is_empty() {
            println!("{p}\t[{state}]");
        } else {
            println!("{p}\t[{state}] ({})", meta.join(", "));
        }
    }
    Ok(())
}

fn remove_path(home: &Path, raw: &str, close_sessions: bool) -> Result<String, String> {
    let tree = fetch_tree(home)?;
    let sessions = fetch_sessions(home)?;
    let mut known = tree_projects(&tree);
    for s in &sessions {
        if !is_account_tab(s) && s.machine.is_none() {
            known.insert(s.project.to_string_lossy().into_owned());
        }
    }
    let project = resolve_project_path(raw, &known)?;
    if !known.contains(&project) {
        return Err(format!("project not found in tree: {project}"));
    }
    let worktrees = fetch_worktrees(home, &project)?;
    remove_resolved(home, &project, &sessions, &worktrees, close_sessions)?;
    Ok(project)
}

fn remove_resolved(
    home: &Path,
    project: &str,
    sessions: &[Session],
    worktrees: &[Worktree],
    close_sessions: bool,
) -> Result<(), String> {
    let non_running = removal_sessions(sessions, project, worktrees, close_sessions)?;
    for s in non_running {
        super::call(
            home,
            Request::Session(SessionReq::Close { id: s.id.clone() }),
        )?;
    }
    clear_tree_entry(home, project)
}

fn clear_tree_entry(home: &Path, project: &str) -> Result<(), String> {
    let tree = fetch_tree(home)?;
    if tree.pins.iter().any(|p| p == project) {
        tree_edit(
            home,
            TreeEdit::Pin {
                project: project.to_string(),
                pinned: false,
            },
        )?;
    }
    if tree
        .groups
        .iter()
        .any(|g| g.projects.iter().any(|p| p == project))
    {
        match tree_edit(
            home,
            TreeEdit::ProjectMove {
                project: project.to_string(),
                group: None,
                index: None,
            },
        ) {
            Ok(_) => {}
            Err(e) if e == "unknown project" => {}
            Err(e) => return Err(e),
        }
    }
    tree_edit(
        home,
        TreeEdit::Add {
            project: project.to_string(),
            added: false,
        },
    )?;
    if tree.names.contains_key(project) {
        tree_edit(
            home,
            TreeEdit::ProjectName {
                project: project.to_string(),
                name: String::new(),
            },
        )?;
    }
    Ok(())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PruneCounts {
    pub removed: usize,
    pub skipped: usize,
    pub failed: usize,
}

pub(crate) fn prune_candidates<FS, FW, FR>(
    candidates: &BTreeSet<String>,
    folders: &BTreeMap<String, FolderState>,
    close_sessions: bool,
    dry_run: bool,
    mut read_sessions: FS,
    mut read_worktrees: FW,
    mut remove_one: FR,
) -> Result<PruneCounts, String>
where
    FS: FnMut() -> Result<Vec<Session>, String>,
    FW: FnMut(&str) -> Result<Vec<Worktree>, String>,
    FR: FnMut(&str, &[Session], &[Worktree]) -> Result<(), String>,
{
    let non_ok: Vec<(&String, FolderState)> = candidates
        .iter()
        .filter_map(|p| {
            let st = folder_state_for(folders, p);
            (st != FolderState::Ok).then_some((p, st))
        })
        .collect();
    if non_ok.is_empty() {
        println!("No missing projects to prune.");
        return Ok(PruneCounts::default());
    }
    let mut counts = PruneCounts::default();
    for (project, state) in non_ok {
        match state {
            FolderState::Ok => unreachable!(),
            FolderState::Offline => {
                println!("skipped {project}: folder is offline (volume not mounted)");
                counts.skipped += 1;
                continue;
            }
            FolderState::NoAccess => {
                println!("skipped {project}: no access to folder");
                counts.skipped += 1;
                continue;
            }
            FolderState::Missing => {}
        }
        let sessions = match read_sessions() {
            Ok(s) => s,
            Err(err) => {
                eprintln!("failed {project}: {err}");
                counts.failed += 1;
                continue;
            }
        };
        let worktrees = match read_worktrees(project) {
            Ok(w) => w,
            Err(err) => {
                eprintln!("failed {project}: {err}");
                counts.failed += 1;
                continue;
            }
        };
        let non_running = match removal_sessions(&sessions, project, &worktrees, close_sessions) {
            Ok(list) => list,
            Err(reason) => {
                println!("skipped {project}: {reason}");
                counts.skipped += 1;
                continue;
            }
        };
        if dry_run {
            if non_running.is_empty() {
                println!("would remove {project}");
            } else {
                println!(
                    "would remove {project} (closes {} session(s))",
                    non_running.len()
                );
            }
            counts.removed += 1;
        } else {
            match remove_one(project, &sessions, &worktrees) {
                Ok(()) => {
                    println!("removed {project}");
                    counts.removed += 1;
                }
                Err(err) => {
                    eprintln!("failed {project}: {err}");
                    counts.failed += 1;
                }
            }
        }
    }
    print_prune_summary(dry_run, &counts);
    if counts.failed > 0 {
        Err(format!("failed to prune {} project(s)", counts.failed))
    } else {
        Ok(counts)
    }
}

fn print_prune_summary(dry_run: bool, counts: &PruneCounts) {
    if dry_run {
        if counts.failed == 0 {
            println!(
                "dry-run: {} would be removed, {} skipped",
                counts.removed, counts.skipped
            );
        } else {
            println!(
                "dry-run: {} would be removed, {} skipped, {} failed",
                counts.removed, counts.skipped, counts.failed
            );
        }
    } else if counts.failed == 0 {
        println!(
            "pruned {} project(s), skipped {}",
            counts.removed, counts.skipped
        );
    } else {
        println!(
            "pruned {} project(s), skipped {}, failed {}",
            counts.removed, counts.skipped, counts.failed
        );
    }
}

fn prune(home: &Path, close_sessions: bool, dry_run: bool) -> Result<(), String> {
    let tree = fetch_tree(home)?;
    let initial_sessions = fetch_sessions(home)?;
    let folders = fetch_project_folders(home)?;
    let mut candidates = tree_projects(&tree);
    for s in &initial_sessions {
        if !is_account_tab(s)
            && s.machine.is_none()
            && !(s.side_chat && s.state == SessionState::Closed)
        {
            candidates.insert(s.project.to_string_lossy().into_owned());
        }
    }
    prune_candidates(
        &candidates,
        &folders,
        close_sessions,
        dry_run,
        || fetch_sessions(home),
        |project| fetch_worktrees(home, project),
        |project, sessions, worktrees| {
            remove_resolved(home, project, sessions, worktrees, close_sessions)
        },
    )
    .map(|_| ())
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
