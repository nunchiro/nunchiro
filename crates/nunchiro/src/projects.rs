//! `nunchiro projects folders [<project>] [--find] [--json]`: read-only project folder registry
//! and confirm-first remote discovery (`Request::FolderProbe`). Never auto-maps without confirmation.
use nunchiro_core::{api::*, machines::folder_probe};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub const USAGE: &str = "nunchiro projects folders [<project>] [--find] [--json]";

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["--help"] | [] => {
            println!("{USAGE}");
            Ok(())
        }
        ["folders", rest @ ..] => folders(home, rest),
        _ => Err(format!("usage: {USAGE}")),
    }
}

fn folders(home: &Path, args: &[&str]) -> Result<(), String> {
    let (mut project, mut find, mut json_out) = (None::<PathBuf>, false, false);
    for &arg in args {
        match arg {
            "--find" => find = true,
            "--json" => json_out = true,
            "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown projects folders option {other}\n{USAGE}"));
            }
            path => {
                if project.is_some() {
                    return Err(format!("usage: {USAGE}"));
                }
                project = Some(PathBuf::from(path));
            }
        }
    }
    super::ensure_core(home)?;
    let Reply::Machines { machines, .. } = super::call_local(home, Request::MachineList)? else {
        return Err("unexpected machine list reply".into());
    };
    let projects = collect_projects(home, project, &machines)?;
    let repos_by_project: BTreeMap<PathBuf, Option<String>> = projects
        .iter()
        .map(|p| (p.clone(), folder_probe::read_git_origin(p)))
        .collect();
    let probe_results = if find {
        probe_all_machines(home, &machines, &repos_by_project)
    } else {
        BTreeMap::new()
    };
    render(
        &projects,
        &machines,
        &repos_by_project,
        &probe_results,
        find,
        json_out,
    )
}

fn collect_projects(
    home: &Path,
    explicit: Option<PathBuf>,
    machines: &[nunchiro_core::machines::Status],
) -> Result<Vec<PathBuf>, String> {
    if let Some(p) = explicit {
        let abs = std::fs::canonicalize(&p).unwrap_or(p);
        return Ok(vec![abs]);
    }
    let mut set = BTreeSet::new();
    for m in machines {
        for local_dir in m.projects.keys() {
            set.insert(local_dir.clone());
        }
    }
    if let Ok(Reply::Snapshot { sessions, .. }) = super::call_local(home, Request::Snapshot) {
        for s in sessions {
            if s.machine.is_none() {
                set.insert(s.project);
            }
        }
    }
    if set.is_empty()
        && let Ok(cwd) = std::env::current_dir()
    {
        set.insert(std::fs::canonicalize(&cwd).unwrap_or(cwd));
    }
    Ok(set.into_iter().collect())
}

fn relative_hint(project: &Path) -> Option<String> {
    let user_home = std::env::var_os("HOME").map(PathBuf::from)?;
    let canon_home = std::fs::canonicalize(&user_home).unwrap_or(user_home);
    let canon_proj = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    let rel = canon_proj.strip_prefix(&canon_home).ok()?;
    let s = rel.to_str()?;
    (!s.is_empty()).then(|| s.to_string())
}

fn probe_all_machines(
    home: &Path,
    machines: &[nunchiro_core::machines::Status],
    repos_by_project: &BTreeMap<PathBuf, Option<String>>,
) -> BTreeMap<String, Result<folder_probe::ProbeResult, String>> {
    let repos: Vec<String> = repos_by_project
        .values()
        .filter_map(|r| r.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let hints: Vec<String> = repos_by_project
        .keys()
        .filter_map(|p| relative_hint(p))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut out = BTreeMap::new();
    if repos.is_empty() {
        return out;
    }
    for m in machines {
        let reply = super::call_local(
            home,
            Request::Remote {
                machine: m.machine.clone(),
                request: Box::new(Request::FolderProbe {
                    repos: repos.clone(),
                    hints: hints.clone(),
                }),
            },
        );
        let parsed = match reply {
            Ok(Reply::FolderProbe { probe }) => Ok(probe),
            Ok(_) => Err("unexpected folder probe reply".into()),
            Err(e) => Err(e),
        };
        out.insert(m.machine.clone(), parsed);
    }
    out
}

fn render(
    projects: &[PathBuf],
    machines: &[nunchiro_core::machines::Status],
    repos: &BTreeMap<PathBuf, Option<String>>,
    probes: &BTreeMap<String, Result<folder_probe::ProbeResult, String>>,
    find: bool,
    json_out: bool,
) -> Result<(), String> {
    let mut json_rows = Vec::new();
    for project in projects {
        let repo = repos.get(project).and_then(|r| r.clone());
        let mut by_machine = serde_json::Map::new();
        if !json_out {
            println!("{}", project.display());
        }
        for m in machines {
            let mapped = m.projects.get(project).cloned();
            let (state, path, candidates, truncated, note) =
                classify(mapped, repo.as_deref(), probes.get(&m.machine), find);
            if !json_out {
                let detail = path
                    .as_ref()
                    .map(|p| format!(" ({})", p.display()))
                    .unwrap_or_default();
                let suffix = note.as_deref().map_or(String::new(), |n| format!(" - {n}"));
                println!("  {}\t{state}{detail}{suffix}", m.machine);
            }
            by_machine.insert(
                m.machine.clone(),
                json!({
                    "state": state,
                    "path": path,
                    "candidates": candidates,
                    "mapped": state == "ready",
                    "truncated": truncated,
                }),
            );
        }
        json_rows.push(json!({
            "project": project,
            "repo": repo,
            "machines": by_machine,
        }));
    }
    if json_out {
        println!("{}", json!({ "projects": json_rows }));
    }
    Ok(())
}

fn classify(
    mapped: Option<PathBuf>,
    repo: Option<&str>,
    probe: Option<&Result<folder_probe::ProbeResult, String>>,
    find: bool,
) -> (
    &'static str,
    Option<PathBuf>,
    Vec<PathBuf>,
    bool,
    Option<String>,
) {
    if let Some(path) = mapped {
        return ("ready", Some(path), vec![], false, None);
    }
    if !find {
        return ("unchecked", None, vec![], false, None);
    }
    let Some(repo) = repo else {
        return (
            "not_found",
            None,
            vec![],
            false,
            Some("no git origin".into()),
        );
    };
    match probe {
        Some(Ok(res)) => {
            let hits = res.matches.get(repo).cloned().unwrap_or_default();
            match hits.len() {
                0 if res.truncated => (
                    "truncated",
                    None,
                    vec![],
                    true,
                    Some("search stopped at limit before finding a match".into()),
                ),
                0 => ("not_found", None, vec![], false, None),
                1 => (
                    "found",
                    Some(hits[0].clone()),
                    hits,
                    res.truncated,
                    Some("Found (not mapped; confirm with Use this folder)".into()),
                ),
                _ => (
                    "several",
                    None,
                    hits,
                    res.truncated,
                    Some("Several found; choose one".into()),
                ),
            }
        }
        Some(Err(e)) => ("unchecked", None, vec![], false, Some(e.clone())),
        None => ("unchecked", None, vec![], false, None),
    }
}

#[cfg(test)]
#[path = "projects_tests.rs"]
mod tests;
