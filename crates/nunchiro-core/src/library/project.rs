//! Per-seat non-destructive symlink and config projection builder.

use crate::library::scan::{SKILL_MD_NAME, SkillEntry, is_valid_skill_name};
use crate::library::select::{SelectionBudget, SkillSelection, render_generic_acp_catalog};
use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

pub const SEAT_SKILLS_DIR: &str = "seat-skills";
const SEAT_PLUGIN_NAME: &str = "nunchiro-seat";
const SEAT_PLUGIN_VERSION: &str = "1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatRuntime {
    Claude,
    Codex,
    Antigravity,
    GenericAcp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectionOptions {
    /// Global `~/.agents/skills`-style directories whose unselected entries should be denied in
    /// Codex's generated `config.toml` `[[skills.config]]` table.
    pub agents_skills_roots: Vec<PathBuf>,
    /// Optional path to an existing Codex `auth.json` to symlink into `<seat>/codex/auth.json`.
    pub codex_auth_source: Option<PathBuf>,
    /// Token/byte budget applied when building the compact prompt catalog snippet.
    pub budget: SelectionBudget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatProjection {
    pub runtime: SeatRuntime,
    pub seat_dir: PathBuf,
    pub launch_args: Vec<String>,
    pub env_overrides: BTreeMap<String, String>,
    pub projected_skills: Vec<String>,
    pub denied_global_skills: Vec<PathBuf>,
    pub prompt_catalog: String,
    pub config_path: Option<PathBuf>,
}

pub fn is_valid_seat_id(seat_id: &str) -> bool {
    if seat_id.is_empty() || seat_id.len() > 128 {
        return false;
    }
    if seat_id.starts_with('.') || seat_id.starts_with('-') || seat_id.contains("..") {
        return false;
    }
    seat_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Builds a clean per-seat read-through skill projection under `<nunchiro_home>/seat-skills/<seat_id>/`.
pub fn project_seat_skills(
    nunchiro_home: &Path,
    seat_id: &str,
    runtime: SeatRuntime,
    selection: &SkillSelection,
    options: &ProjectionOptions,
) -> Result<SeatProjection, String> {
    let seat_dir = reset_seat_dir(nunchiro_home, seat_id)?;
    match runtime {
        SeatRuntime::Claude => project_claude(&seat_dir, selection),
        SeatRuntime::Codex => project_codex(&seat_dir, selection, options),
        SeatRuntime::Antigravity => project_antigravity(&seat_dir, selection),
        SeatRuntime::GenericAcp => Ok(project_generic_acp(&seat_dir, selection, options.budget)),
    }
}

/// Removes `<nunchiro_home>/seat-skills/<seat_id>/` without following symlinks or mutating
/// original source skill directories.
pub fn cleanup_seat_skills(nunchiro_home: &Path, seat_id: &str) -> Result<(), String> {
    if !is_valid_seat_id(seat_id) {
        return Err(format!("invalid seat id: {seat_id:?}"));
    }
    let root = nunchiro_home.join(SEAT_SKILLS_DIR);
    if root
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err("seat-skills root must not be a symlink".into());
    }
    let seat_dir = root.join(seat_id);
    match fs::symlink_metadata(&seat_dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::remove_file(&seat_dir).map_err(|e| e.to_string())
        }
        Ok(meta) if meta.file_type().is_dir() => {
            fs::remove_dir_all(&seat_dir).map_err(|e| e.to_string())
        }
        Ok(_) => fs::remove_file(&seat_dir).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn reset_seat_dir(nunchiro_home: &Path, seat_id: &str) -> Result<PathBuf, String> {
    cleanup_seat_skills(nunchiro_home, seat_id)?;
    let root = nunchiro_home.join(SEAT_SKILLS_DIR);
    store::private_dir(&root)?;
    let seat_dir = root.join(seat_id);
    store::private_dir(&seat_dir)?;
    Ok(seat_dir)
}

fn link_selected_skills(skills_dir: &Path, entries: &[SkillEntry]) -> Result<Vec<String>, String> {
    store::private_dir(skills_dir)?;
    let mut linked = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in entries {
        if !is_valid_skill_name(&entry.name) || !seen.insert(entry.name.clone()) {
            continue;
        }
        let target = fs::canonicalize(&entry.root_dir)
            .map_err(|e| format!("skill {}: unreadable root_dir: {e}", entry.name))?;
        let dst = skills_dir.join(&entry.name);
        symlink(&target, &dst).map_err(|e| {
            format!(
                "skill {}: symlink failed at {}: {e}",
                entry.name,
                dst.display()
            )
        })?;
        linked.push(entry.name.clone());
    }
    Ok(linked)
}

fn project_claude(seat_dir: &Path, selection: &SkillSelection) -> Result<SeatProjection, String> {
    let plugin_dir = seat_dir.join("plugin");
    let manifest_dir = plugin_dir.join(".claude-plugin");
    store::private_dir(&plugin_dir)?;
    store::private_dir(&manifest_dir)?;

    let manifest = serde_json::json!({
        "name": SEAT_PLUGIN_NAME,
        "version": SEAT_PLUGIN_VERSION,
        "description": "Per-seat projected skills",
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    store::atomic_write(&manifest_dir.join("plugin.json"), &manifest_bytes)?;

    let projected_skills = link_selected_skills(&plugin_dir.join("skills"), &selection.pinned)?;
    let launch_args = vec![
        "--setting-sources".into(),
        "project,local".into(),
        "--plugin-dir".into(),
        plugin_dir.to_string_lossy().into_owned(),
    ];
    Ok(SeatProjection {
        runtime: SeatRuntime::Claude,
        seat_dir: seat_dir.to_path_buf(),
        launch_args,
        env_overrides: BTreeMap::new(),
        projected_skills,
        denied_global_skills: Vec::new(),
        prompt_catalog: selection.rendered_catalog.clone(),
        config_path: Some(manifest_dir.join("plugin.json")),
    })
}

fn project_codex(
    seat_dir: &Path,
    selection: &SkillSelection,
    options: &ProjectionOptions,
) -> Result<SeatProjection, String> {
    let codex_dir = seat_dir.join("codex");
    store::private_dir(&codex_dir)?;
    let projected_skills = link_selected_skills(&codex_dir.join("skills"), &selection.pinned)?;

    if let Some(auth_src) = &options.codex_auth_source
        && fs::metadata(auth_src).is_ok_and(|m| m.is_file())
    {
        let canon_auth = fs::canonicalize(auth_src).map_err(|e| e.to_string())?;
        symlink(&canon_auth, codex_dir.join("auth.json"))
            .map_err(|e| format!("codex auth.json symlink failed: {e}"))?;
    }

    let denied_global_skills =
        collect_codex_denylist(&options.agents_skills_roots, &selection.pinned);
    let config_path = codex_dir.join("config.toml");
    let config_toml = render_codex_config(&denied_global_skills)?;
    store::atomic_write(&config_path, config_toml.as_bytes())?;

    let mut env_overrides = BTreeMap::new();
    env_overrides.insert(
        "CODEX_HOME".into(),
        codex_dir.to_string_lossy().into_owned(),
    );

    Ok(SeatProjection {
        runtime: SeatRuntime::Codex,
        seat_dir: seat_dir.to_path_buf(),
        launch_args: Vec::new(),
        env_overrides,
        projected_skills,
        denied_global_skills,
        prompt_catalog: selection.rendered_catalog.clone(),
        config_path: Some(config_path),
    })
}

fn project_antigravity(
    seat_dir: &Path,
    selection: &SkillSelection,
) -> Result<SeatProjection, String> {
    let gemini_dir = seat_dir.join("gemini");
    let config_dir = gemini_dir.join("config");
    store::private_dir(&gemini_dir)?;
    store::private_dir(&config_dir)?;
    let projected_skills = link_selected_skills(&config_dir.join("skills"), &selection.pinned)?;
    let launch_args = vec![
        "--gemini-dir".into(),
        gemini_dir.to_string_lossy().into_owned(),
    ];
    Ok(SeatProjection {
        runtime: SeatRuntime::Antigravity,
        seat_dir: seat_dir.to_path_buf(),
        launch_args,
        env_overrides: BTreeMap::new(),
        projected_skills,
        denied_global_skills: Vec::new(),
        prompt_catalog: selection.rendered_catalog.clone(),
        config_path: None,
    })
}

fn project_generic_acp(
    seat_dir: &Path,
    selection: &SkillSelection,
    budget: SelectionBudget,
) -> SeatProjection {
    let prompt_catalog = render_generic_acp_catalog(selection, budget);
    let projected_skills = selection.pinned.iter().map(|s| s.name.clone()).collect();
    SeatProjection {
        runtime: SeatRuntime::GenericAcp,
        seat_dir: seat_dir.to_path_buf(),
        launch_args: Vec::new(),
        env_overrides: BTreeMap::new(),
        projected_skills,
        denied_global_skills: Vec::new(),
        prompt_catalog,
        config_path: None,
    }
}

fn collect_codex_denylist(agents_roots: &[PathBuf], selected: &[SkillEntry]) -> Vec<PathBuf> {
    let selected_md_paths: BTreeSet<PathBuf> = selected
        .iter()
        .filter_map(|s| fs::canonicalize(&s.skill_md_path).ok())
        .collect();
    let mut denied = BTreeSet::new();
    for root in agents_roots {
        let Ok(canon_root) = fs::canonicalize(root) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(&canon_root) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let md = entry.path().join(SKILL_MD_NAME);
            if let Ok(canon_md) = fs::canonicalize(&md)
                && fs::metadata(&canon_md).is_ok_and(|m| m.is_file())
                && !selected_md_paths.contains(&canon_md)
            {
                denied.insert(canon_md);
            }
        }
    }
    denied.into_iter().collect()
}

#[derive(Serialize)]
struct CodexConfigFile {
    skills: CodexSkillsTable,
}

#[derive(Serialize)]
struct CodexSkillsTable {
    config: Vec<CodexSkillRule>,
}

#[derive(Serialize)]
struct CodexSkillRule {
    path: String,
    enabled: bool,
}

fn render_codex_config(denied: &[PathBuf]) -> Result<String, String> {
    if denied.is_empty() {
        return Ok(String::new());
    }
    let cfg = CodexConfigFile {
        skills: CodexSkillsTable {
            config: denied
                .iter()
                .map(|p| CodexSkillRule {
                    path: p.to_string_lossy().into_owned(),
                    enabled: false,
                })
                .collect(),
        },
    };
    toml::to_string_pretty(&cfg).map_err(|e| e.to_string())
}
