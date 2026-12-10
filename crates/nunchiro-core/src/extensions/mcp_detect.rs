//! Fail-closed detection of private connectors (mail and calendar) across agent config sources.
//!
//! Any unreadable, symlinked, oversized (>2 MiB), or malformed config file returns `true`
//! so seat reach derivation never fails open when a private connector might be mounted.
use std::path::{Path, PathBuf};

const MAX_MCP_DETECT_FILE: u64 = 2 << 20;

fn read_json_strict(path: &Path) -> Result<Option<serde_json::Value>, ()> {
    match super::read_capped(path, MAX_MCP_DETECT_FILE, false) {
        super::Text::Absent => Ok(None),
        super::Text::Read(text) => serde_json::from_str(&text).map(Some).map_err(|_| ()),
        super::Text::Link | super::Text::Unread | super::Text::TooLarge(_) => Err(()),
    }
}

fn read_toml_strict(path: &Path) -> Result<Option<toml::Value>, ()> {
    match super::read_capped(path, MAX_MCP_DETECT_FILE, false) {
        super::Text::Absent => Ok(None),
        super::Text::Read(text) => toml::from_str(&text).map(Some).map_err(|_| ()),
        super::Text::Link | super::Text::Unread | super::Text::TooLarge(_) => Err(()),
    }
}

fn candidate_dirs(cwd: &Path, project: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in [cwd, project] {
        if path.as_os_str().is_empty() {
            continue;
        }
        let raw = path.to_path_buf();
        if !out.contains(&raw) {
            out.push(raw);
        }
        if let Ok(canon) = std::fs::canonicalize(path)
            && !out.contains(&canon)
        {
            out.push(canon);
        }
    }
    out
}

/// Whether a cloud connector's name says it reads the owner's mail or calendars (Gmail, Google Calendar, Outlook and
/// the like). Other connectors are ordinary.
fn private_connector_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["mail", "calendar", "outlook"]
        .iter()
        .any(|word| name.contains(word))
}

/// `<dir>/.claude.json` lists a mail or calendar connector. Fails closed: a file that cannot be read, or a connector
/// list that is not a list of names, counts.
fn claude_json_has_private(dir: &Path) -> bool {
    let Ok(opt) = read_json_strict(&dir.join(".claude.json")) else {
        return true;
    };
    let Some(doc) = opt else {
        return false;
    };
    let Some(obj) = doc.as_object() else {
        return true;
    };
    match obj.get("claudeAiMcpEverConnected") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Array(list)) => list
            .iter()
            .any(|v| v.as_str().is_none_or(private_connector_name)),
        Some(_) => true,
    }
}

/// Whether a Claude seat may mount a private connector, from the user's `.claude.json` and the seat's config folder.
pub(crate) fn claude_has_private_connector(user_home: &Path, config_dir: Option<&Path>) -> bool {
    claude_json_has_private(user_home) || config_dir.is_some_and(claude_json_has_private)
}

/// Whether any Codex config file the seat may read cannot be read or parsed. Codex has no private connector class, so
/// only this fail-closed case makes a Codex seat private.
pub(crate) fn codex_config_unreadable(
    user_home: &Path,
    config_dir: Option<&Path>,
    cwd: &Path,
    project: &Path,
) -> bool {
    let bad = |path: &Path| {
        !matches!(
            read_toml_strict(path),
            Ok(None | Some(toml::Value::Table(_)))
        )
    };
    bad(&user_home.join(".codex/config.toml"))
        || config_dir.is_some_and(|cfg| bad(&cfg.join("config.toml")))
        || candidate_dirs(cwd, project)
            .iter()
            .any(|d| bad(&d.join(".codex/config.toml")))
}
