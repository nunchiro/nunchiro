//! `nunchiro tree list|remove|prune`: inspect and clean up projects in the sidebar tree
//! exclusively through the running core RPC (never mutating `tree.toml` directly on disk).
use nunchiro_core::{
    api::*,
    tree::{Tree, TreeEdit},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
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
            print_list(&tree, json)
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
    match super::call(home, Request::TreeGet)? {
        Reply::Tree { tree } => Ok(tree),
        _ => Err("unexpected tree reply".into()),
    }
}

fn fetch_sessions(home: &Path) -> Result<Vec<Session>, String> {
    match super::call(home, Request::List)? {
        Reply::Snapshot { sessions, .. } => Ok(sessions),
        _ => Err("unexpected session list reply".into()),
    }
}

fn tree_edit(home: &Path, edit: TreeEdit) -> Result<Tree, String> {
    match super::call(home, Request::TreeEdit { edit })? {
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

pub(crate) fn resolve_project_path(raw: &str, known: &BTreeSet<String>) -> Result<String, String> {
    let trimmed = if raw.len() > 1 {
        raw.trim_end_matches('/')
    } else {
        raw
    };
    if let Ok(canon) = std::fs::canonicalize(raw) {
        let canon_str = canon.to_string_lossy().into_owned();
        if known.contains(&canon_str) {
            return Ok(canon_str);
        }
        if known.contains(raw) {
            return Ok(raw.to_string());
        }
        if known.contains(trimmed) {
            return Ok(trimmed.to_string());
        }
        return Ok(canon_str);
    }
    if known.contains(raw) {
        return Ok(raw.to_string());
    }
    if known.contains(trimmed) {
        return Ok(trimmed.to_string());
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        Ok(trimmed.to_string())
    } else {
        let abs = std::path::absolute(path).map_err(|e| e.to_string())?;
        Ok(abs.to_string_lossy().into_owned())
    }
}

fn print_list(tree: &Tree, json_out: bool) -> Result<(), String> {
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
                json!({
                    "path": p,
                    "name": tree.names.get(p),
                    "group": group_of.get(p.as_str()).copied(),
                    "pinned": pinned.contains(p.as_str()),
                    "added": added.contains(p.as_str()),
                    "exists": Path::new(p).exists(),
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
        let state = if Path::new(p).exists() {
            "ok"
        } else {
            "missing"
        };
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
    remove_resolved(home, &project, &sessions, close_sessions)?;
    Ok(project)
}

fn remove_resolved(
    home: &Path,
    project: &str,
    sessions: &[Session],
    close_sessions: bool,
) -> Result<(), String> {
    let (running, non_running) = project_sessions(sessions, project);
    if !running.is_empty() {
        return Err("project has running sessions; stop them first".into());
    }
    if !non_running.is_empty() {
        if !close_sessions {
            return Err(format!(
                "project has {} non-running session(s); pass --close-sessions to close them first",
                non_running.len()
            ));
        }
        for s in non_running {
            super::call(home, Request::Close { id: s.id.clone() })?;
        }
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

fn prune(home: &Path, close_sessions: bool, dry_run: bool) -> Result<(), String> {
    let tree = fetch_tree(home)?;
    let sessions = fetch_sessions(home)?;
    let mut candidates = tree_projects(&tree);
    for s in &sessions {
        if !is_account_tab(s)
            && s.machine.is_none()
            && !(s.side_chat && s.state == SessionState::Closed)
        {
            candidates.insert(s.project.to_string_lossy().into_owned());
        }
    }
    let missing: Vec<String> = candidates
        .into_iter()
        .filter(|p| !Path::new(p).exists())
        .collect();
    if missing.is_empty() {
        println!("No missing projects to prune.");
        return Ok(());
    }
    let (mut removed, mut skipped) = (0usize, 0usize);
    for project in &missing {
        let (running, non_running) = project_sessions(&sessions, project);
        if !running.is_empty() {
            println!("skipped {project}: project has running sessions; stop them first");
            skipped += 1;
            continue;
        }
        if !non_running.is_empty() && !close_sessions {
            println!(
                "skipped {project}: {} non-running session(s) (pass --close-sessions)",
                non_running.len()
            );
            skipped += 1;
            continue;
        }
        if dry_run {
            if non_running.is_empty() {
                println!("would remove {project}");
            } else {
                println!(
                    "would remove {project} (closes {} session(s))",
                    non_running.len()
                );
            }
            removed += 1;
        } else {
            remove_resolved(home, project, &sessions, close_sessions)?;
            println!("removed {project}");
            removed += 1;
        }
    }
    if dry_run {
        println!("dry-run: {removed} would be removed, {skipped} skipped");
    } else {
        println!("pruned {removed} project(s), skipped {skipped}");
    }
    Ok(())
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
