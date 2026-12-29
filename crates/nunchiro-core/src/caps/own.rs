//! K3 step 1: what `Own` means for one agent, read from its own configuration. Every doubt reads as `Ask` (fail closed):
//! a layer that is there but cannot be read (a dangling link, a folder, a FIFO, over 1 MiB, not UTF-8, malformed), a
//! value this build does not know, and a Codex profile, which may carry its own policy. The files are fixed names
//! under the folders given; nothing in a file names another file to read. A Codex project layer is read only in a
//! folder the user's `config.toml` trusts, as Codex reads it.
use crate::agent_permission::ClaudeLimits;
use crate::api::{AgentKind, PermissionChoice};
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const SETTINGS_MAX: u64 = 1 << 20;
const CLAUDE_MANAGED: [&str; 2] = [
    "/Library/Application Support/ClaudeCode/managed-settings.json",
    "/etc/claude-code/managed-settings.json",
];

/// `Own` for `kind` started in `cwd` on the account folder `config_dir` (none: the agent's own default folder). ACP
/// agents and shells keep no permission the core can read: `Ask`.
pub fn resolve_own(
    kind: AgentKind,
    config_dir: Option<&Path>,
    cwd: Option<&Path>,
) -> PermissionChoice {
    let config = crate::accounts::config_home(kind, config_dir);
    let managed = CLAUDE_MANAGED.map(PathBuf::from);
    own_from(kind, &managed, config.as_deref(), cwd)
}

/// `resolve_own` with the managed Claude layers given, so a test never reads the machine's own.
pub(super) fn own_from(
    kind: AgentKind,
    managed: &[PathBuf],
    config: Option<&Path>,
    cwd: Option<&Path>,
) -> PermissionChoice {
    match kind {
        AgentKind::Claude => claude(&claude_files(managed, config, cwd)),
        AgentKind::Codex => codex_files(config, cwd)
            .map_or(PermissionChoice::Ask, |(f, trusted)| codex(&f, trusted)),
        AgentKind::Acp | AgentKind::Shell => PermissionChoice::Ask,
    }
}

/// Claude's order, highest first: managed, its cached remote copy, the folder's local file, the folder's, the user's (or
/// the account's).
fn claude_files(managed: &[PathBuf], config: Option<&Path>, cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut files = managed.to_vec();
    files.extend(config.map(|c| c.join("remote-settings.json")));
    files.extend(cwd.map(|c| c.join(".claude/settings.local.json")));
    files.extend(cwd.map(|c| c.join(".claude/settings.json")));
    files.extend(config.map(|c| c.join("settings.json")));
    files
}

/// `plan` or `dontAsk`, when Claude's own configuration names it: `resolve_own` reads both as `Ask`. None in any doubt.
pub(crate) fn below_ask(config_dir: Option<&Path>, cwd: &Path) -> Option<&'static str> {
    let config = crate::accounts::config_home(AgentKind::Claude, config_dir);
    let managed = CLAUDE_MANAGED.map(PathBuf::from);
    for file in claude_files(&managed, config.as_deref(), Some(cwd)) {
        let text = layer(&file).ok()?.unwrap_or_else(|| b"{}".to_vec());
        let settings: Value = serde_json::from_slice(&text).ok()?;
        let permissions = &settings["permissions"];
        let mode = &permissions["defaultMode"];
        // `permissions` that is no table names no mode, but it is a doubt.
        if !mode.is_null() || !(permissions.is_null() || permissions.is_object()) {
            return ["plan", "dontAsk"].into_iter().find(|own| mode == own);
        }
    }
    None
}

/// One layer: `Ok(None)` when nothing is at `file`; `Err` when something is there that cannot be read, since that
/// layer may be the one that decides. A link is followed, as the agent follows it (a dotfiles folder).
fn layer(file: &Path) -> Result<Option<Vec<u8>>, ()> {
    match fs::symlink_metadata(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
        Ok(_) => {}
    }
    let meta = fs::metadata(file).map_err(drop)?;
    if !meta.is_file() || meta.len() > SETTINGS_MAX {
        return Err(());
    }
    let handle = crate::store::open_regular_following(file).map_err(drop)?;
    crate::store::read_capped(handle, SETTINGS_MAX)
        .map(Some)
        .map_err(drop)
}

/// The highest layer that sets `permissions.defaultMode` decides, unless any layer turns that mode off
/// (`disableBypassPermissionsMode`, `disableAutoMode`, as `agent_permission::claude_limits` reads them): then Claude
/// does not start in it, and `Ask` is the safe reading.
fn claude(files: &[PathBuf]) -> PermissionChoice {
    use PermissionChoice::*;
    let says = |v: Option<&Value>| v.and_then(Value::as_str) == Some("disable");
    let (mut mode, mut limits) = (None, ClaudeLimits::default());
    for file in files {
        let Ok(found) = layer(file) else {
            return Ask;
        };
        let Some(bytes) = found else {
            continue;
        };
        let Ok(settings) = serde_json::from_slice::<Value>(&bytes) else {
            return Ask;
        };
        let permissions = match settings.get("permissions") {
            None | Some(Value::Null) => None,
            Some(Value::Object(p)) => Some(p),
            Some(_) => return Ask,
        };
        limits.bypass_disabled |=
            says(permissions.and_then(|p| p.get("disableBypassPermissionsMode")));
        limits.auto_disabled |= says(settings.get("disableAutoMode"))
            || says(permissions.and_then(|p| p.get("disableAutoMode")));
        if mode.is_none() {
            mode = match permissions.and_then(|p| p.get("defaultMode")) {
                None | Some(Value::Null) => None,
                Some(m) => Some(match m.as_str() {
                    Some("acceptEdits") => AcceptEdits,
                    Some("auto") => Auto,
                    Some("bypassPermissions") => FullAccess,
                    // "default", "manual", "plan", "dontAsk" and any value this build does not know.
                    _ => Ask,
                }),
            };
        }
    }
    match mode {
        Some(FullAccess) if limits.bypass_disabled => Ask,
        Some(Auto) if limits.auto_disabled => Ask,
        mode => mode.unwrap_or(Ask),
    }
}

/// Codex's layers, nearest first: the project's `.codex/config.toml` in `cwd` and each folder up to its git root, then
/// the user's `config.toml`. As Codex (and `codex_sandbox::from_config`), the project layers count only in a folder
/// that `config.toml` trusts; an untrusted repository's own file never decides. None on any doubt: `config.toml` there
/// but unreadable or malformed, a trust level this build does not know, a folder there that does not resolve.
fn codex_files(config: Option<&Path>, cwd: Option<&Path>) -> Option<(Vec<PathBuf>, bool)> {
    let top = config.map(|c| c.join("config.toml"));
    let mut files = vec![];
    let mut folder_trusted = false;
    if let (Some(top), Some(cwd)) = (&top, cwd) {
        let table: toml::Table = match layer(top).ok()? {
            None => toml::Table::new(),
            Some(bytes) => String::from_utf8(bytes).ok()?.parse().ok()?,
        };
        // A folder that is not there holds no project layer; one that does not resolve otherwise is a doubt.
        let cwd = match fs::canonicalize(cwd) {
            Ok(cwd) => cwd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Some((vec![top.clone()], false));
            }
            Err(_) => return None,
        };
        let (root, main) = crate::codex_sandbox::git_roots(&cwd);
        let trust =
            crate::codex_sandbox::trust(&table, &cwd, root.as_deref(), main.as_deref()).ok()?;
        if trust == Some(true) {
            folder_trusted = true;
            let stop = root.as_deref().unwrap_or(&cwd);
            for dir in cwd.ancestors() {
                files.push(dir.join(".codex/config.toml"));
                if dir == stop {
                    break;
                }
            }
        }
    }
    files.extend(top);
    Some((files, folder_trusted))
}

/// Codex's approvals, sandbox and reviewer, each from the first layer that sets it.
fn codex(files: &[PathBuf], folder_trusted: bool) -> PermissionChoice {
    let mut keys: [Option<String>; 3] = Default::default();
    for file in files {
        let Ok(found) = layer(file) else {
            return PermissionChoice::Ask;
        };
        let Some(bytes) = found else {
            continue;
        };
        let Some(table) = String::from_utf8(bytes)
            .ok()
            .and_then(|text| text.parse::<toml::Table>().ok())
        else {
            return PermissionChoice::Ask;
        };
        // A profile, or a permission set by name, may redirect the keys read here.
        if ["profile", "default_permissions", "permissions"]
            .iter()
            .any(|k| table.contains_key(*k))
        {
            return PermissionChoice::Ask;
        }
        for (slot, key) in
            keys.iter_mut()
                .zip(["approval_policy", "sandbox_mode", "approvals_reviewer"])
        {
            match table.get(key) {
                None => {}
                Some(toml::Value::String(v)) => {
                    slot.get_or_insert_with(|| v.clone());
                }
                Some(_) => return PermissionChoice::Ask,
            }
        }
    }
    let [approval, sandbox, reviewer] = keys.each_ref().map(Option::as_deref);
    // An unlisted/untrusted folder defaults to a read-only sandbox (codex_sandbox.rs:131-141); only an explicitly
    // writable sandbox or a trusted folder's default sandbox lets an automatic reviewer act as `Auto`.
    let writable_sandbox = match sandbox {
        Some("workspace-write" | "danger-full-access") => true,
        Some(_) => false,
        None => folder_trusted,
    };
    match (approval, sandbox, reviewer) {
        (Some("never"), Some("danger-full-access"), _) => PermissionChoice::FullAccess,
        (Some("never"), Some("workspace-write"), _) => PermissionChoice::Auto,
        // Codex's automatic reviewer approves for the seat, but a read-only sandbox still holds every write.
        (_, _, Some("agent" | "auto_review" | "guardian_subagent")) if writable_sandbox => {
            PermissionChoice::Auto
        }
        _ => PermissionChoice::Ask,
    }
}
