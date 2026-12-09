//! Fail-closed detection of owner MCP servers and connectors across agent config sources.
//!
//! Any unreadable, symlinked, oversized (>2 MiB), or malformed config file returns `true`
//! so seat reach derivation never fails open when an owner MCP source might be mounted.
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

fn json_map_non_empty(val: Option<&serde_json::Value>) -> bool {
    match val {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Object(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

fn json_list_or_map_non_empty(val: Option<&serde_json::Value>) -> bool {
    match val {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Array(arr)) => !arr.is_empty(),
        Some(serde_json::Value::Object(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

fn mcp_json_doc_has_servers(doc: &serde_json::Value) -> bool {
    let Some(obj) = doc.as_object() else {
        return true;
    };
    if obj.contains_key("mcpServers") {
        json_map_non_empty(obj.get("mcpServers"))
    } else {
        obj.keys().any(|k| k != "$schema")
    }
}

fn plugin_manifest_has_mcp(doc: &serde_json::Value) -> bool {
    let Some(obj) = doc.as_object() else {
        return true;
    };
    match obj.get("mcpServers") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Object(map)) => !map.is_empty(),
        Some(serde_json::Value::Array(arr)) => !arr.is_empty(),
        Some(serde_json::Value::String(s)) => !s.trim().is_empty(),
        Some(_) => true,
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

fn path_spellings(dirs: &[PathBuf]) -> Vec<String> {
    let mut out = Vec::new();
    for dir in dirs {
        let s = dir.to_string_lossy().into_owned();
        if !out.contains(&s) {
            out.push(s.clone());
        }
        if s.len() > 1 {
            let trimmed = s.trim_end_matches('/').to_string();
            if !trimmed.is_empty() {
                if !out.contains(&trimmed) {
                    out.push(trimmed.clone());
                }
                let with_slash = format!("{trimmed}/");
                if !out.contains(&with_slash) {
                    out.push(with_slash);
                }
            }
        }
    }
    out
}

fn claude_json_has_mcp(dir: &Path, dirs: &[PathBuf]) -> bool {
    let Ok(opt) = read_json_strict(&dir.join(".claude.json")) else {
        return true;
    };
    let Some(doc) = opt else {
        return false;
    };
    let Some(obj) = doc.as_object() else {
        return true;
    };
    if json_map_non_empty(obj.get("mcpServers"))
        || json_list_or_map_non_empty(obj.get("claudeAiMcpEverConnected"))
    {
        return true;
    }
    if let Some(projects_val) = obj.get("projects")
        && !projects_val.is_null()
    {
        let Some(projects) = projects_val.as_object() else {
            return true;
        };
        for key in path_spellings(dirs) {
            if let Some(entry) = projects.get(&key)
                && !entry.is_null()
            {
                let Some(entry_obj) = entry.as_object() else {
                    return true;
                };
                if json_map_non_empty(entry_obj.get("mcpServers")) {
                    return true;
                }
            }
        }
    }
    false
}

fn claude_settings_has_mcp(path: &Path) -> bool {
    let Ok(opt) = read_json_strict(path) else {
        return true;
    };
    let Some(doc) = opt else {
        return false;
    };
    let Some(obj) = doc.as_object() else {
        return true;
    };
    json_map_non_empty(obj.get("mcpServers"))
        || json_list_or_map_non_empty(obj.get("enabledPlugins"))
}

fn claude_config_dir_has_mcp(config_dir: &Path, dirs: &[PathBuf]) -> bool {
    claude_json_has_mcp(config_dir, dirs)
        || claude_settings_has_mcp(&config_dir.join("settings.json"))
        || claude_settings_has_mcp(&config_dir.join("settings.local.json"))
}

fn dot_mcp_has_servers(path: &Path) -> bool {
    let Ok(opt) = read_json_strict(path) else {
        return true;
    };
    opt.is_some_and(|doc| mcp_json_doc_has_servers(&doc))
}

fn enabled_custom_plugins_have_mcp(home: &Path, enabled: &[String]) -> bool {
    let custom: Vec<&str> = enabled
        .iter()
        .filter_map(|id| id.strip_prefix(super::CUSTOM))
        .collect();
    if custom.is_empty() {
        return false;
    }
    if super::real_dir(home, false).is_err() {
        return true;
    }
    for name in custom {
        if !super::valid_name(name) {
            continue;
        }
        let folder = super::dir(home).join(name);
        match std::fs::symlink_metadata(&folder) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return true,
            Ok(meta) if meta.file_type().is_symlink() => return true,
            Ok(meta) if !meta.is_dir() => continue,
            Ok(_) => {}
        }
        if dot_mcp_has_servers(&folder.join(".mcp.json")) {
            return true;
        }
        for rel in ["plugin.json", ".claude-plugin/plugin.json"] {
            let Ok(opt) = read_json_strict(&folder.join(rel)) else {
                return true;
            };
            if opt.is_some_and(|doc| plugin_manifest_has_mcp(&doc)) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
static TEST_MANAGED_MCP_LOCK: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(test)]
thread_local! {
    static HOLDS_MANAGED_MCP_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn with_test_managed_mcp<T>(path: Option<&Path>, f: impl FnOnce() -> T) -> T {
    let _write = TEST_MANAGED_MCP_LOCK
        .write()
        .unwrap_or_else(|e| e.into_inner());
    struct Guard(Option<std::ffi::OsString>);
    impl Drop for Guard {
        fn drop(&mut self) {
            match self.0.take() {
                // SAFETY: guarded by `TEST_MANAGED_MCP_LOCK` write lock across all test readers.
                Some(prev) => unsafe { std::env::set_var("NUNCHIRO_TEST_MANAGED_MCP", prev) },
                None => unsafe { std::env::remove_var("NUNCHIRO_TEST_MANAGED_MCP") },
            }
            HOLDS_MANAGED_MCP_WRITE.with(|cell| cell.set(false));
        }
    }
    let prev = std::env::var_os("NUNCHIRO_TEST_MANAGED_MCP");
    HOLDS_MANAGED_MCP_WRITE.with(|cell| cell.set(true));
    let _guard = Guard(prev);
    match path {
        // SAFETY: guarded by `TEST_MANAGED_MCP_LOCK` write lock across all test readers.
        Some(p) => unsafe { std::env::set_var("NUNCHIRO_TEST_MANAGED_MCP", p) },
        None => unsafe { std::env::remove_var("NUNCHIRO_TEST_MANAGED_MCP") },
    }
    f()
}

fn default_managed_mcp_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Some(PathBuf::from(
            "/Library/Application Support/ClaudeCode/managed-mcp.json",
        ))
    }
    #[cfg(target_os = "linux")]
    {
        Some(PathBuf::from("/etc/claude-code/managed-mcp.json"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

fn managed_mcp_has_servers() -> bool {
    #[cfg(test)]
    let _read = (!HOLDS_MANAGED_MCP_WRITE.with(|c| c.get())).then(|| {
        TEST_MANAGED_MCP_LOCK
            .read()
            .unwrap_or_else(|e| e.into_inner())
    });
    let path = {
        #[cfg(test)]
        {
            match std::env::var_os("NUNCHIRO_TEST_MANAGED_MCP") {
                Some(v) if v.is_empty() => None,
                Some(v) => Some(PathBuf::from(v)),
                None => default_managed_mcp_path(),
            }
        }
        #[cfg(not(test))]
        {
            default_managed_mcp_path()
        }
    };
    path.is_some_and(|p| dot_mcp_has_servers(&p))
}

/// Fail-closed check for Claude MCP sources on a locked Home seat (no custom plugin folders).
pub(crate) fn claude_locked_has_mcp(
    user_home: &Path,
    config_dir: Option<&Path>,
    cwd: &Path,
    project: &Path,
) -> bool {
    let dirs = candidate_dirs(cwd, project);
    claude_json_has_mcp(user_home, &dirs)
        || claude_settings_has_mcp(&user_home.join(".claude/settings.json"))
        || claude_settings_has_mcp(&user_home.join(".claude/settings.local.json"))
        || config_dir.is_some_and(|cfg| claude_config_dir_has_mcp(cfg, &dirs))
        || dirs.iter().any(|d| {
            dot_mcp_has_servers(&d.join(".mcp.json"))
                || claude_settings_has_mcp(&d.join(".claude/settings.json"))
                || claude_settings_has_mcp(&d.join(".claude/settings.local.json"))
        })
        || managed_mcp_has_servers()
}

/// Fail-closed check across all Claude MCP sources (user, account config, local-scope, project
/// `.mcp.json`, user/account/project settings + enabled plugins, enabled custom plugin folders,
/// and managed MCP).
pub(crate) fn claude_has_mcp(
    home: &Path,
    user_home: &Path,
    config_dir: Option<&Path>,
    cwd: &Path,
    project: &Path,
    enabled: &[String],
) -> bool {
    claude_locked_has_mcp(user_home, config_dir, cwd, project)
        || enabled_custom_plugins_have_mcp(home, enabled)
}

fn codex_config_has_mcp(path: &Path) -> bool {
    let Ok(opt) = read_toml_strict(path) else {
        return true;
    };
    let Some(val) = opt else {
        return false;
    };
    let Some(table) = val.as_table() else {
        return true;
    };
    match table.get("mcp_servers") {
        None => false,
        Some(toml::Value::Table(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

/// Fail-closed check across Codex user, account config, and project/cwd `.codex/config.toml` MCP tables.
pub(crate) fn codex_has_mcp(
    user_home: &Path,
    config_dir: Option<&Path>,
    cwd: &Path,
    project: &Path,
) -> bool {
    let dirs = candidate_dirs(cwd, project);
    codex_config_has_mcp(&user_home.join(".codex/config.toml"))
        || config_dir.is_some_and(|cfg| codex_config_has_mcp(&cfg.join("config.toml")))
        || dirs
            .iter()
            .any(|d| codex_config_has_mcp(&d.join(".codex/config.toml")))
}
