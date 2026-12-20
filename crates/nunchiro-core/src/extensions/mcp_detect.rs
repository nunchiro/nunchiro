//! Fail-closed detection of private connectors and servers across agent config sources.
//!
//! A connector or server name is private when it reads like the owner's mail, calendars, files, notes or messages
//! (`PRIVATE_WORDS`); ordinary when it is one of a few known developer tools (`ORDINARY`); and private otherwise.
//! Any unreadable, linked, oversized (>2 MiB) or malformed config file counts as private too, so seat reach
//! derivation never fails open. Each check returns the first private source it found, for the refusal text.
use std::path::{Path, PathBuf};

const MAX_MCP_DETECT_FILE: u64 = 2 << 20;

/// Words that mark a connector or server as reading the owner's private data (case-insensitive substrings).
const PRIVATE_WORDS: &[&str] = &[
    "mail",
    "calendar",
    "calend",
    "gcal",
    "outlook",
    "microsoft 365",
    "m365",
    "office",
    "exchange",
    "workspace",
    "inbox",
    "imap",
    "smtp",
    "icloud",
    "proton",
    "contacts",
    "drive",
    "docs",
    "notes",
    "slack",
    "teams",
    "whatsapp",
    "telegram",
    "messages",
];

/// Known developer tools that hold no private data, matched as the whole name or its prefix before a separator.
/// Deliberately small: a name that is neither here nor in `PRIVATE_WORDS` is private, so a tool missing from this list
/// only costs a seat its open web, never leaks the owner's data.
const ORDINARY: &[&str] = &[
    "playwright",
    "context7",
    "github",
    "linear",
    "sentry",
    "filesystem",
    "git",
    "fetch",
    "puppeteer",
    "chrome-devtools",
];

/// The first private source found: a connector or server name with the file it is in, or a file that cannot be read.
pub(crate) type Private = Option<String>;

/// Whether a connector, server or plugin name counts as private. Cloud connector names lose their `claude.ai ` prefix.
pub(crate) fn name_is_private(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let name = lower.strip_prefix("claude.ai ").unwrap_or(&lower).trim();
    if has_private_word(name) {
        return true;
    }
    !ORDINARY.iter().any(|tool| {
        name == *tool
            || name
                .strip_prefix(tool)
                .is_some_and(|rest| rest.starts_with(['-', '_', ' ', '.', '@', '/', ':']))
    })
}

fn has_private_word(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    PRIVATE_WORDS.iter().any(|word| name.contains(word))
}

fn unreadable(path: &Path) -> String {
    format!("{} (cannot be read)", path.display())
}

const MAX_PRIVATE_NAME_CHARS: usize = 64;

fn cap_name(name: &str) -> std::borrow::Cow<'_, str> {
    if name.chars().nth(MAX_PRIVATE_NAME_CHARS).is_none() {
        return std::borrow::Cow::Borrowed(name);
    }
    let prefix: String = name.chars().take(MAX_PRIVATE_NAME_CHARS - 1).collect();
    std::borrow::Cow::Owned(format!("{prefix}…"))
}

fn named(name: &str, path: &Path) -> String {
    format!("\"{}\" in {}", cap_name(name), path.display())
}

fn read_json(path: &Path) -> Result<Option<serde_json::Value>, String> {
    match super::read_capped(path, MAX_MCP_DETECT_FILE, false) {
        super::Text::Absent => Ok(None),
        super::Text::Read(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|_| unreadable(path)),
        super::Text::Link | super::Text::Unread | super::Text::TooLarge(_) => Err(unreadable(path)),
    }
}

fn read_toml(path: &Path) -> Result<Option<toml::Value>, String> {
    match super::read_capped(path, MAX_MCP_DETECT_FILE, false) {
        super::Text::Absent => Ok(None),
        super::Text::Read(text) => toml::from_str(&text)
            .map(Some)
            .map_err(|_| unreadable(path)),
        super::Text::Link | super::Text::Unread | super::Text::TooLarge(_) => Err(unreadable(path)),
    }
}

/// The names in a server map (`{"name": {..}}`) or a list of names; absent or null is none. Anything else fails closed.
fn names(val: Option<&serde_json::Value>) -> Result<Vec<String>, ()> {
    use serde_json::Value;
    match val {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(map)) => Ok(map.keys().cloned().collect()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| v.as_str().map(str::to_string).ok_or(()))
            .collect(),
        Some(_) => Err(()),
    }
}

/// The plugins an `enabledPlugins` value turns on: map keys whose value is not `false` or null, or a list of names.
fn enabled_names(val: Option<&serde_json::Value>) -> Result<Vec<String>, ()> {
    use serde_json::Value;
    match val {
        Some(Value::Object(map)) => Ok(map
            .iter()
            .filter(|(_, on)| !matches!(on, Value::Bool(false) | Value::Null))
            .map(|(id, _)| id.clone())
            .collect()),
        other => names(other),
    }
}

fn format_private_names(list: &[String], location: &str) -> Private {
    const MAX_SHOWN: usize = 4;
    let mut seen = std::collections::HashSet::new();
    let mut shown: Vec<&str> = Vec::with_capacity(MAX_SHOWN);
    for name in list {
        let s = name.as_str();
        if name_is_private(s) && seen.insert(s) && shown.len() < MAX_SHOWN {
            shown.push(s);
        }
    }
    if seen.is_empty() {
        return None;
    }
    let extra = seen.len().saturating_sub(MAX_SHOWN);
    let joined = shown
        .iter()
        .map(|n| format!("\"{}\"", cap_name(n)))
        .collect::<Vec<_>>()
        .join(", ");
    if extra > 0 {
        Some(format!("{joined} (+{extra} more) in {location}"))
    } else {
        Some(format!("{joined} in {location}"))
    }
}

fn first_private(list: Result<Vec<String>, ()>, path: &Path) -> Private {
    match list {
        Err(()) => Some(unreadable(path)),
        Ok(list) => format_private_names(&list, &path.display().to_string()),
    }
}

/// Server names in an `.mcp.json`-shaped document: its `mcpServers`, else every top-level key but `$schema`.
fn doc_server_names(doc: &serde_json::Value) -> Result<Vec<String>, ()> {
    let obj = doc.as_object().ok_or(())?;
    if obj.contains_key("mcpServers") {
        names(obj.get("mcpServers"))
    } else {
        Ok(obj.keys().filter(|k| *k != "$schema").cloned().collect())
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
    let mut add = |s: String| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    for dir in dirs {
        let s = dir.to_string_lossy().into_owned();
        add(s.clone());
        let trimmed = s.trim_end_matches('/');
        if s.len() > 1 && !trimmed.is_empty() {
            add(trimmed.to_string());
            add(format!("{trimmed}/"));
        }
    }
    out
}

/// `<dir>/.claude.json`: user and local-scope servers and the cloud connectors that have connected.
fn claude_json_private(dir: &Path, dirs: &[PathBuf]) -> Private {
    let path = dir.join(".claude.json");
    let doc = match read_json(&path) {
        Err(e) => return Some(e),
        Ok(None) => return None,
        Ok(Some(doc)) => doc,
    };
    let Some(obj) = doc.as_object() else {
        return Some(unreadable(&path));
    };
    if let Some(found) = first_private(names(obj.get("mcpServers")), &path)
        .or_else(|| first_private(names(obj.get("claudeAiMcpEverConnected")), &path))
    {
        return Some(found);
    }
    let projects = match obj.get("projects") {
        None | Some(serde_json::Value::Null) => return None,
        Some(serde_json::Value::Object(projects)) => projects,
        Some(_) => return Some(unreadable(&path)),
    };
    path_spellings(dirs)
        .iter()
        .find_map(|key| match projects.get(key) {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Object(entry)) => {
                first_private(names(entry.get("mcpServers")), &path)
            }
            Some(_) => Some(unreadable(&path)),
        })
}

/// A Claude `settings.json` or `settings.local.json`: its servers by name and the plugins it enables
/// (`enabled_plugins_private`, with Claude's config folder `plugins`).
fn claude_settings_private(path: &Path, plugins: Option<&Path>) -> Private {
    let doc = match read_json(path) {
        Err(e) => return Some(e),
        Ok(None) => return None,
        Ok(Some(doc)) => doc,
    };
    let Some(obj) = doc.as_object() else {
        return Some(unreadable(path));
    };
    first_private(names(obj.get("mcpServers")), path)
        .or_else(|| enabled_plugins_private(obj.get("enabledPlugins"), path, plugins))
}

/// The plugins an `enabledPlugins` value in `path` turns on. A plugin's id is only a label: it counts as ordinary only
/// when Claude's installed-plugins record in the config folder `plugins` names its folder and that folder's servers
/// are readable and ordinary. No folder to read (`plugins` is `None`), a missing or unreadable record, a missing or
/// linked folder, or an id with a private word counts as private.
fn enabled_plugins_private(
    val: Option<&serde_json::Value>,
    path: &Path,
    plugins: Option<&Path>,
) -> Private {
    use serde_json::Value;
    let ids = match enabled_names(val) {
        Err(()) => return Some(unreadable(path)),
        Ok(ids) => ids,
    };
    if let Some(id) = ids.iter().find(|id| has_private_word(id)) {
        return Some(named(id, path));
    }
    let first = ids.first()?;
    let Some(cfg) = plugins else {
        return Some(format!(
            "the plugin \"{first}\" in {} (its servers are not read)",
            path.display()
        ));
    };
    let record = cfg.join("plugins/installed_plugins.json");
    let doc = match read_json(&record) {
        Err(e) => return Some(e),
        Ok(None) => return Some(format!("{} (missing)", record.display())),
        Ok(Some(doc)) => doc,
    };
    let installed = doc.get("plugins").and_then(Value::as_object);
    ids.iter().find_map(|id| {
        let not_listed = || Some(format!("the plugin \"{id}\" (not in {})", record.display()));
        let entries: Vec<&Value> = match installed.and_then(|p| p.get(id)) {
            Some(Value::Array(list)) if !list.is_empty() => list.iter().collect(),
            Some(entry @ Value::Object(_)) => vec![entry],
            _ => return not_listed(),
        };
        entries.into_iter().find_map(|entry| {
            match entry.get("installPath").and_then(Value::as_str) {
                Some(dir) if Path::new(dir).is_absolute() => {
                    plugin_folder_private(Path::new(dir), true)
                }
                _ => not_listed(),
            }
        })
    })
}

fn dot_mcp_private(path: &Path) -> Private {
    match read_json(path) {
        Err(e) => Some(e),
        Ok(None) => None,
        Ok(Some(doc)) => first_private(doc_server_names(&doc), path),
    }
}

/// A plugin manifest's servers: a map or list counts by name; a file reference is not read, so it counts as private.
fn plugin_manifest_private(path: &Path) -> Private {
    let doc = match read_json(path) {
        Err(e) => return Some(e),
        Ok(None) => return None,
        Ok(Some(doc)) => doc,
    };
    let Some(obj) = doc.as_object() else {
        return Some(unreadable(path));
    };
    match obj.get("mcpServers") {
        Some(serde_json::Value::String(s)) if s.trim().is_empty() => None,
        Some(serde_json::Value::String(_)) => Some(unreadable(path)),
        // Claude reads a list here as config file paths, which this check does not read.
        Some(serde_json::Value::Array(list)) if !list.is_empty() => Some(unreadable(path)),
        other => first_private(names(other), path),
    }
}

/// A plugin folder's servers (`.mcp.json`, `plugin.json`, `.claude-plugin/plugin.json`). A linked folder counts as
/// private; a missing one or a file in its place counts as private only when `must_exist`.
fn plugin_folder_private(folder: &Path, must_exist: bool) -> Private {
    match std::fs::symlink_metadata(folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !must_exist => return None,
        Err(_) => return Some(unreadable(folder)),
        Ok(meta) if meta.file_type().is_symlink() => return Some(unreadable(folder)),
        Ok(meta) if !meta.is_dir() => return must_exist.then(|| unreadable(folder)),
        Ok(_) => {}
    }
    dot_mcp_private(&folder.join(".mcp.json")).or_else(|| {
        ["plugin.json", ".claude-plugin/plugin.json"]
            .iter()
            .find_map(|rel| plugin_manifest_private(&folder.join(rel)))
    })
}

fn enabled_custom_plugins_private(home: &Path, enabled: &[String]) -> Private {
    let custom: Vec<&str> = enabled
        .iter()
        .filter_map(|id| id.strip_prefix(super::CUSTOM))
        .collect();
    if custom.is_empty() {
        return None;
    }
    if super::real_dir(home, false).is_err() {
        return Some(unreadable(&super::dir(home)));
    }
    for name in custom {
        if !super::valid_name(name) {
            continue;
        }
        let found = plugin_folder_private(&super::dir(home).join(name), false);
        if found.is_some() {
            return found;
        }
    }
    None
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

fn managed_mcp_private() -> Private {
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
    path.and_then(|p| dot_mcp_private(&p))
}

/// One `--mcp-config` value (inline JSON or an absolute file): its first private server, or the value itself when it
/// cannot be read or is a relative file name.
pub(crate) fn mcp_config_value_private(value: &str) -> Private {
    let value = value.trim();
    if value.starts_with('{') {
        let doc = serde_json::from_str(value).map_err(|_| ());
        match doc.and_then(|doc| doc_server_names(&doc)) {
            Err(()) => Some("an --mcp-config value (cannot be read)".to_string()),
            Ok(list) => format_private_names(&list, "an --mcp-config value"),
        }
    } else if Path::new(value).is_relative() {
        Some(format!(
            "--mcp-config {value} (a relative file name cannot be checked)"
        ))
    } else if std::fs::symlink_metadata(value).is_err() {
        Some(unreadable(Path::new(value)))
    } else {
        dot_mcp_private(Path::new(value))
    }
}

/// One `--settings` value (inline JSON or an absolute file): its first private server or enabled plugin, or the value
/// itself when it cannot be read or is a relative file name.
pub(crate) fn settings_value_private(value: &str) -> Private {
    let value = value.trim();
    if !value.starts_with('{') {
        return if Path::new(value).is_relative() {
            Some(format!(
                "--settings {value} (a relative file name cannot be checked)"
            ))
        } else if std::fs::symlink_metadata(value).is_err() {
            Some(unreadable(Path::new(value)))
        } else {
            claude_settings_private(Path::new(value), None)
        };
    }
    let unreadable = || Some("a --settings value (cannot be read)".to_string());
    let Ok(serde_json::Value::Object(obj)) = serde_json::from_str(value) else {
        return unreadable();
    };
    let found = |list: Result<Vec<String>, ()>| match list {
        Err(()) => unreadable(),
        Ok(list) => format_private_names(&list, "a --settings value"),
    };
    // No config folder is known here, so any plugin it turns on counts as private (`enabled_plugins_private`).
    let place = Path::new("a --settings value");
    found(names(obj.get("mcpServers")))
        .or_else(|| enabled_plugins_private(obj.get("enabledPlugins"), place, None))
}

/// The `--mcp-config` values in `args` (each inline JSON or a file) and whether `--strict-mcp-config` is among them.
/// A value that cannot be read, or a relative file name, counts as private.
pub(crate) fn claude_flags_private<'a>(
    args: impl IntoIterator<Item = &'a String>,
) -> (bool, Private) {
    let args: Vec<&String> = args.into_iter().collect();
    let strict = args.iter().any(|a| *a == "--strict-mcp-config");
    let mut values = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if let Some(v) = args[i].strip_prefix("--mcp-config=") {
            values.push(v);
        } else if args[i] == "--mcp-config" {
            while let Some(v) = args.get(i + 1).filter(|v| !v.starts_with("--")) {
                values.push(v.as_str());
                i += 1;
            }
        }
        i += 1;
    }
    (
        strict,
        values.into_iter().find_map(mcp_config_value_private),
    )
}

/// Every Claude source but the flags: user and account `.claude.json` and settings, the project's `.mcp.json` and
/// settings, managed servers, and (when `enabled` is given) the owner's enabled custom plugins.
pub(crate) fn claude_private(
    home: &Path,
    user_home: &Path,
    config_dir: Option<&Path>,
    cwd: &Path,
    project: &Path,
    enabled: Option<&[String]>,
) -> Private {
    let dirs = candidate_dirs(cwd, project);
    // Claude keeps its installed-plugins record in its config folder.
    let default_cfg = user_home.join(".claude");
    let plugins = Some(config_dir.unwrap_or(&default_cfg));
    let settings = |path: &Path| claude_settings_private(path, plugins);
    claude_json_private(user_home, &dirs)
        .or_else(|| settings(&user_home.join(".claude/settings.json")))
        .or_else(|| settings(&user_home.join(".claude/settings.local.json")))
        .or_else(|| {
            config_dir.and_then(|cfg| {
                claude_json_private(cfg, &dirs)
                    .or_else(|| settings(&cfg.join("settings.json")))
                    .or_else(|| settings(&cfg.join("settings.local.json")))
            })
        })
        .or_else(|| {
            dirs.iter().find_map(|d| {
                dot_mcp_private(&d.join(".mcp.json"))
                    .or_else(|| settings(&d.join(".claude/settings.json")))
                    .or_else(|| settings(&d.join(".claude/settings.local.json")))
            })
        })
        .or_else(managed_mcp_private)
        .or_else(|| enabled.and_then(|enabled| enabled_custom_plugins_private(home, enabled)))
}

fn codex_config_private(path: &Path) -> Private {
    let val = match read_toml(path) {
        Err(e) => return Some(e),
        Ok(None) => return None,
        Ok(Some(val)) => val,
    };
    let Some(table) = val.as_table() else {
        return Some(unreadable(path));
    };
    match table.get("mcp_servers") {
        None => None,
        Some(toml::Value::Table(servers)) => {
            let list: Vec<String> = servers.keys().cloned().collect();
            format_private_names(&list, &path.display().to_string())
        }
        Some(_) => Some(unreadable(path)),
    }
}

/// Codex's servers (`[mcp_servers.*]`) in the user's, the config folder's and the project's `config.toml`.
pub(crate) fn codex_private(
    user_home: &Path,
    config_dir: Option<&Path>,
    cwd: &Path,
    project: &Path,
) -> Private {
    codex_config_private(&user_home.join(".codex/config.toml"))
        .or_else(|| config_dir.and_then(|cfg| codex_config_private(&cfg.join("config.toml"))))
        .or_else(|| codex_project_private(cwd, project))
}

/// Codex's servers in the project's `.codex/config.toml`, which a no-MCP Codex start still loads.
pub(crate) fn codex_project_private(cwd: &Path, project: &Path) -> Private {
    candidate_dirs(cwd, project)
        .iter()
        .find_map(|d| codex_config_private(&d.join(".codex/config.toml")))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_private_words_are_private() {
        for name in [
            "claude.ai Gmail",
            "claude.ai Google Calendar",
            "claude.ai Microsoft 365",
            "M365 reader",
            "imap-bridge",
            "Apple Notes",
            "slack",
            "claude.ai Google Drive",
            "proton-bridge",
        ] {
            assert!(name_is_private(name), "{name}");
        }
    }

    #[test]
    fn known_developer_tools_are_ordinary() {
        for name in [
            "playwright",
            "claude.ai Linear",
            "claude.ai GitHub",
            "context7",
            "chrome-devtools",
            "playwright@claude-plugins",
            "git",
            "sentry_io",
        ] {
            assert!(!name_is_private(name), "{name}");
        }
    }

    #[test]
    fn unknown_names_are_private() {
        for name in [
            "crm",
            "claude.ai Acme",
            "plug",
            "gitlabby",
            "githubmail",
            "",
        ] {
            assert!(name_is_private(name), "{name}");
        }
    }

    #[test]
    fn strict_flag_exempts_only_ordinary_payloads() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let strict = args(&[
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
        ]);
        assert_eq!(claude_flags_private(&strict), (true, None));
        let ordinary = args(&[
            "--strict-mcp-config",
            r#"--mcp-config={"mcpServers":{"playwright":{}}}"#,
        ]);
        assert_eq!(claude_flags_private(&ordinary), (true, None));
        let private = args(&[
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{"gmail":{}}}"#,
        ]);
        assert!(claude_flags_private(&private).1.unwrap().contains("gmail"));
        let relative = args(&["--mcp-config", "servers.json"]);
        assert!(claude_flags_private(&relative).1.is_some());
        let broken = args(&["--mcp-config", "{not json"]);
        assert!(claude_flags_private(&broken).1.is_some());
    }

    #[test]
    fn settings_value_is_private_only_for_private_or_unreadable_content() {
        assert_eq!(settings_value_private("{}"), None);
        assert_eq!(
            settings_value_private(r#"{"mcpServers":{"playwright":{}}}"#),
            None
        );
        assert!(settings_value_private(r#"{"mcpServers":{"gmail":{}}}"#).is_some());
        assert!(settings_value_private(r#"{"enabledPlugins":{"mail-helper@m":true}}"#).is_some());
        assert!(settings_value_private("{broken").is_some());
        assert!(settings_value_private("relative.json").is_some());
    }

    #[test]
    fn plugin_manifest_server_list_counts_as_unread() {
        let dir = std::env::temp_dir().join(format!("nunchiro-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("plugin.json");
        // Claude reads a list here as config file paths, which this check does not read.
        std::fs::write(&manifest, r#"{"mcpServers":["github/mcp.json"]}"#).unwrap();
        assert!(plugin_manifest_private(&manifest).is_some());
        std::fs::write(&manifest, r#"{"mcpServers":{"playwright":{}}}"#).unwrap();
        assert_eq!(plugin_manifest_private(&manifest), None);
    }

    #[test]
    fn mcp_config_file_that_is_a_link_is_private() {
        let dir = std::env::temp_dir().join(format!("nunchiro-mcp-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let real = dir.join("real.json");
        std::fs::write(&real, r#"{"mcpServers":{"playwright":{}}}"#).unwrap();
        assert_eq!(mcp_config_value_private(real.to_str().unwrap()), None);
        let link = dir.join("link.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(mcp_config_value_private(link.to_str().unwrap()).is_some());
    }
}
