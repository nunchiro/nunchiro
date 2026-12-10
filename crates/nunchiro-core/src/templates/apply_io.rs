//! Off-lock filesystem and git helpers for template staging and application.
use super::super::{
    Bundle, InstallPart, InstallPartKind, TriggerSourceSpec, TriggerSpec, catalog, import, validate,
};
use crate::api::AgentKind;
use crate::caps::ReachCeiling;
use crate::schedule::{Run, triggers};
use crate::team::Team;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

const OUTSIDE_PROJECT: &str = "template folder must be inside the session project";

pub(super) fn same_place(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| lexical_clean(a));
    let cb = fs::canonicalize(b).unwrap_or_else(|_| lexical_clean(b));
    ca == cb
}

/// Computes the place-level Reach ceiling for `place`: Home allows private and named web; coding projects default closed.
pub fn ceiling_for_place(home: &Path, place: &Path) -> ReachCeiling {
    let team_home = Team::open(home).home();
    if same_place(place, &team_home) {
        ReachCeiling::home()
    } else {
        ReachCeiling::default()
    }
}

pub(super) fn resolve_place(
    home: &Path,
    requested: Option<PathBuf>,
    caller_project: Option<&Path>,
) -> Result<PathBuf, String> {
    let team_home = Team::open(home).home();
    if let Some(project) = caller_project {
        if same_place(project, &team_home) {
            return Ok(team_home);
        }
        return Ok(fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf()));
    }
    let Some(place) = requested else {
        return Ok(team_home);
    };
    if same_place(&place, &team_home) {
        return Ok(team_home);
    }
    let meta = fs::symlink_metadata(&place)
        .map_err(|_| "template target place does not exist".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("template target place must be a real folder".into());
    }
    fs::canonicalize(&place).map_err(|_| "template target place does not exist".to_string())
}

pub(super) fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn resolve_local_dir(
    home: &Path,
    target: &str,
    caller_project: Option<&Path>,
    symlink_err: &str,
) -> Result<PathBuf, String> {
    let raw_path = Path::new(target);
    if let Some(project) = caller_project {
        let canon_project = fs::canonicalize(project).map_err(|_| OUTSIDE_PROJECT.to_string())?;
        let proj_clean = lexical_clean(project);
        let canon_home = fs::canonicalize(home).unwrap_or_else(|_| lexical_clean(home));
        let home_clean = lexical_clean(home);
        let candidate = if raw_path.is_relative() {
            let cleaned = lexical_clean(&canon_project.join(raw_path));
            if !cleaned.starts_with(&canon_project) || cleaned.starts_with(&canon_home) {
                return Err(OUTSIDE_PROJECT.into());
            }
            cleaned
        } else {
            let cleaned = lexical_clean(raw_path);
            let in_proj = cleaned.starts_with(&proj_clean) || cleaned.starts_with(&canon_project);
            let in_home = cleaned.starts_with(&home_clean) || cleaned.starts_with(&canon_home);
            if !in_proj || in_home {
                return Err(OUTSIDE_PROJECT.into());
            }
            raw_path.to_path_buf()
        };
        let meta = fs::symlink_metadata(&candidate).map_err(|_| OUTSIDE_PROJECT.to_string())?;
        if !meta.file_type().is_dir() {
            return Err(OUTSIDE_PROJECT.into());
        }
        let canonical = fs::canonicalize(&candidate).map_err(|_| OUTSIDE_PROJECT.to_string())?;
        if !canonical.starts_with(&canon_project) || canonical.starts_with(&canon_home) {
            return Err(OUTSIDE_PROJECT.into());
        }
        return Ok(canonical);
    }
    let meta = fs::symlink_metadata(raw_path)
        .map_err(|e| format!("template directory unreadable: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err(symlink_err.into());
    }
    fs::canonicalize(raw_path).map_err(|e| format!("template directory unreadable: {e}"))
}

/// Loads either a shipped catalog template or a local template folder off the registry lock.
/// For session callers, confines the target lexically BEFORE touching filesystem metadata and
/// returns a uniform error on missing/symlink/outside paths so no existence oracle is exposed.
pub(super) fn load_target(
    home: &Path,
    target: &str,
    caller_project: Option<&Path>,
) -> Result<(Bundle, Option<PathBuf>, bool), String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("template key or folder is required".into());
    }
    if let Some(bundle) = catalog::get(target) {
        return Ok((bundle, None, true));
    }
    let canonical = resolve_local_dir(
        home,
        target,
        caller_project,
        "template contains a symlink; only plain data files are allowed",
    )?;
    let bundle = Bundle::from_dir(&canonical)?;
    Ok((bundle, Some(canonical), false))
}

/// Loads an inert `SOUL.md`-only import directory off the registry lock.
pub(super) fn load_import_target(
    home: &Path,
    target: &str,
    caller_project: Option<&Path>,
) -> Result<(Bundle, PathBuf, Vec<String>), String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("import folder is required".into());
    }
    let canonical = resolve_local_dir(
        home,
        target,
        caller_project,
        "import folder cannot be a symlink",
    )?;
    let loaded = import::load_dir(&canonical)?;
    Ok((loaded.bundle, canonical, loaded.dropped))
}

pub(super) fn apply_selection(
    parts: &mut [InstallPart],
    selected: Option<&[String]>,
    allow_override: bool,
) -> Result<(), String> {
    if !allow_override {
        return Ok(());
    }
    let Some(ids) = selected else {
        return Ok(());
    };
    let valid: BTreeSet<&str> = parts.iter().map(|p| p.id.as_str()).collect();
    for id in ids {
        if !valid.contains(id.as_str()) {
            return Err(format!("unknown template install part: {id}"));
        }
    }
    let chosen: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    for part in parts.iter_mut() {
        part.checked = chosen.contains(part.id.as_str());
    }
    Ok(())
}

pub(super) fn resolve_chosen(
    parts: &[InstallPart],
    selected: Option<&[String]>,
) -> Result<BTreeSet<String>, String> {
    let valid: BTreeSet<&str> = parts.iter().map(|p| p.id.as_str()).collect();
    let chosen: BTreeSet<String> = match selected {
        Some(ids) => {
            for id in ids {
                if !valid.contains(id.as_str()) {
                    return Err(format!("unknown template install part: {id}"));
                }
            }
            ids.iter().cloned().collect()
        }
        None => parts
            .iter()
            .filter(|p| p.checked)
            .map(|p| p.id.clone())
            .collect(),
    };
    let actionable = parts
        .iter()
        .any(|p| p.kind != InstallPartKind::Need && chosen.contains(&p.id));
    if !actionable {
        return Err("select at least one part to install".into());
    }
    Ok(chosen)
}

pub(super) fn build_trigger_new(
    place: &Path,
    trig: &TriggerSpec,
    detected_repo: Option<&str>,
) -> Result<triggers::New, String> {
    let (on, github) = match trig.on {
        TriggerSourceSpec::Cli => (triggers::Source::Cli, None),
        TriggerSourceSpec::Github => {
            let repo = match trig.repo.as_deref() {
                Some(r) => r.to_string(),
                None => match detected_repo {
                    Some(r) => r.to_string(),
                    None => detect_github_repo(place)?,
                },
            };
            let event = trig
                .event
                .ok_or_else(|| "github trigger requires an event".to_string())?;
            (
                triggers::Source::Github,
                Some(triggers::Github {
                    repo,
                    event,
                    label: trig.label.clone(),
                    any_author: false,
                }),
            )
        }
    };
    Ok(triggers::New {
        name: trig.name.clone(),
        on,
        run: Run {
            kind: AgentKind::Claude,
            project: place.to_path_buf(),
            label: trig.name.clone(),
            model: None,
            effort: None,
            task: Some(trig.task.clone()),
            teammate: None,
            level: None,
        },
        mode: triggers::Mode::Ask,
        secret: None,
        github,
        provider: None,
    })
}

pub(super) fn detect_github_repo(place: &Path) -> Result<String, String> {
    let out = crate::process::git_read(
        place,
        &["remote", "get-url", "origin"],
        std::time::Duration::from_secs(5),
    )
    .map_err(|_| "connect a GitHub origin remote before installing a GitHub trigger".to_string())?;
    let url = String::from_utf8_lossy(&out).trim().to_string();
    parse_github_slug(&url).ok_or_else(|| {
        "connect a GitHub origin remote before installing a GitHub trigger".to_string()
    })
}

pub(crate) fn parse_github_slug(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))?;
    let trimmed = rest.trim_end_matches(".git").trim_matches('/');
    if !validate::valid_github_repo(trimmed) {
        return None;
    }
    Some(trimmed.to_string())
}
