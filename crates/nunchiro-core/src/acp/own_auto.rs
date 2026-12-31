//! Per-project setting allowing a marked fresh local Antigravity worker to continue in
//! Antigravity's own Auto with explicit sandbox, policy rules and scripted-push blocking.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) const FEATURE_KEY: &str = "acp.own_auto";
#[allow(dead_code)]
pub(crate) const SWITCH_NOTE: &str =
    "A command outside the sandbox may read, write or send without asking.";
const FEATURE_ENTRIES_MAX: usize = 64;

/// Validates `features["acp.own_auto"]`: `null` or `{ "<abs-path>": bool }`.
pub(crate) fn check_feature(value: &Value) -> Result<(), String> {
    if value.is_null() {
        return Ok(());
    }
    let map = value
        .as_object()
        .ok_or_else(|| format!("{FEATURE_KEY} must map project paths to booleans"))?;
    if map.len() > FEATURE_ENTRIES_MAX {
        return Err(format!(
            "{FEATURE_KEY} holds at most {FEATURE_ENTRIES_MAX} projects"
        ));
    }
    let bad = |k: &String, v: &Value| {
        k.is_empty()
            || !Path::new(k).is_absolute()
            || k.chars().any(char::is_control)
            || !v.is_boolean()
    };
    if map.iter().any(|(k, v)| bad(k, v)) {
        return Err(format!(
            "{FEATURE_KEY} entries must map absolute paths to booleans"
        ));
    }
    Ok(())
}

/// True when the project's repository key (`linked` for a verified linked worktree, else `project`)
/// is explicitly `true` in `features["acp.own_auto"]` by exact string match.
pub(crate) fn project_enabled(
    feature: Option<&Value>,
    project: &Path,
    linked: Option<&Path>,
) -> bool {
    let key = linked.unwrap_or(project).to_str();
    let map = feature.and_then(Value::as_object);
    key.zip(map)
        .and_then(|(k, m)| m.get(k))
        .and_then(Value::as_bool)
        == Some(true)
}

const REMOTE_CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Environment variables that make scripted external `git push` fail without breaking `git fetch`/`git pull`
/// or pushes to local folders on this Mac.
pub(crate) fn push_block_env() -> Vec<(String, String)> {
    const SCHEMES: &[&str] = &["https://", "http://", "ssh://", "git@", "git://"];
    let mut env = vec![("GIT_CONFIG_COUNT".into(), SCHEMES.len().to_string())];
    for (i, scheme) in SCHEMES.iter().enumerate() {
        env.push((
            format!("GIT_CONFIG_KEY_{i}"),
            "url.disabled-push://.pushInsteadOf".into(),
        ));
        env.push((format!("GIT_CONFIG_VALUE_{i}"), (*scheme).into()));
    }
    env.push(("GIT_TERMINAL_PROMPT".into(), "0".into()));
    env
}

fn is_local_push_target(url: &str) -> bool {
    if url.is_empty() || url.chars().any(char::is_control) {
        return false;
    }
    if let Some(rest) = url.strip_prefix("file://") {
        return rest.starts_with('/');
    }
    if url.contains("://") || url.contains("::") {
        return false;
    }
    // Git treats `:` before the first `/` as SCP-style SSH (`host:path`, `user@host:path`).
    !url.split('/').next().unwrap_or(url).contains(':')
}

/// Asks `git remote -v` in `dir` with the exact cleared `worker_env` (including `push_block_env()`):
/// every `(push)` remote must start with `disabled-push://` or be a local path on this Mac.
/// Any other line or error fails closed.
pub(crate) fn push_remotes_blocked(dir: &Path, worker_env: &[(String, String)]) -> bool {
    let mut cmd = std::process::Command::new("git");
    cmd.env_clear()
        .envs(worker_env.iter().map(|(k, v)| (k, v)))
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotepath=false",
            "-c",
            "protocol.ext.allow=never",
            "remote",
            "-v",
        ]);
    let Ok(out) = crate::process::output(cmd, REMOTE_CHECK_TIMEOUT) else {
        return false;
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return out.status.code() == Some(128)
            && err.contains("not a git repository")
            && dir.join(".git").symlink_metadata().is_err();
    }
    if out.stdout.len() >= crate::process::OUTPUT_CAP {
        return false;
    }
    let Ok(text) = std::str::from_utf8(&out.stdout) else {
        return false;
    };
    for line in text.lines().filter(|l| !l.is_empty()) {
        let Some((_, rest)) = line.split_once('\t') else {
            return false;
        };
        let Some(url) = rest.strip_suffix(" (push)") else {
            if rest.ends_with(" (fetch)") {
                continue;
            }
            return false;
        };
        if !(url.starts_with("disabled-push://") || is_local_push_target(url)) {
            return false;
        }
    }
    true
}

/// Tested Antigravity 1.6.7 `settings.json` rules for the worker's own `--gemini-dir`:
/// `allow` empty, `ask` for `git push` forms, `deny` `read_file`/`write_file` on denied paths and root `.env*` files.
/// Preserves non-`permissions` keys from an existing managed profile `settings.json` (e.g. `auth`).
pub(crate) fn rules_json(
    home: &Path,
    root: &Path,
    user: Option<&Path>,
    existing_settings: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut paths: Vec<PathBuf> = vec![canon_root.join(".env")];
    if root != canon_root {
        paths.push(root.join(".env"));
    }
    if let Ok(entries) = fs::read_dir(&canon_root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_str().is_some_and(|n| n.starts_with(".env.")) {
                paths.push(canon_root.join(&name));
                if root != canon_root {
                    paths.push(root.join(&name));
                }
            }
        }
    }
    let extras = [
        ".gemini",
        ".ssh",
        ".aws",
        ".gnupg",
        ".config/gh",
        ".netrc",
        ".kube",
        ".docker",
        "Library",
        "Desktop",
        "Documents",
        "Downloads",
    ];
    for p in super::outside::denied_paths(home, user)
        .into_iter()
        .chain(
            user.into_iter()
                .flat_map(|u| extras.iter().map(move |r| u.join(r))),
        )
        .chain(["/etc", "/private/etc"].map(PathBuf::from))
    {
        let real = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if !canon_root.starts_with(&real)
            && !canon_root.starts_with(&p)
            && !root.starts_with(&real)
            && !root.starts_with(&p)
        {
            paths.extend([real, p]);
        }
    }
    paths.sort();
    paths.dedup();
    let mut deny = Vec::with_capacity(paths.len() * 2);
    for p in &paths {
        let s = p.display();
        deny.push(format!("read_file({s})"));
        deny.push(format!("write_file({s})"));
    }
    let mut obj = existing_settings
        .and_then(|b| serde_json::from_slice::<Value>(b).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default();
    obj.insert(
        "permissions".into(),
        json!({
            "allow": [],
            "ask": ["command(git push)", "command(regex:git .* push)"],
            "deny": deny,
        }),
    );
    serde_json::to_vec_pretty(&Value::Object(obj)).map_err(|e| format!("own-auto rules json: {e}"))
}

#[cfg(test)]
#[path = "own_auto_tests.rs"]
mod tests;
