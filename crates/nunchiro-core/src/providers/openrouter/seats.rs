//! Isolated harness seat config builders for OpenRouter:
//!
//! - Claude Code ("Anthropic skin"): credentialless config dir, `--settings` with `ANTHROPIC_BASE_URL`, `apiKeyHelper`, and a named small/fast OpenRouter slug, with inherited `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`, and `CLAUDE_SECURESTORAGE_CONFIG_DIR` stripped.
//! - Codex (`model_providers.openrouter`): dedicated source dir with `wire_api = "responses"`, safe `shell_environment_policy` excluding the key var, and zero `auth.json`.
//! - Hermes: isolated profile directory and binary check with clean unavailability refusal.
use super::is_valid_model_slug;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

pub const ANTHROPIC_SKIN_BASE_URL: &str = "https://openrouter.ai/api";
pub const DEFAULT_SMALL_FAST_MODEL: &str = "anthropic/claude-haiku-4.5";
pub const CODEX_OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
pub const CODEX_OPENROUTER_ENV_KEY: &str = "OPENROUTER_API_KEY";
pub const CODEX_OPENROUTER_WIRE_API: &str = "responses";

const STRIPPED_ANTHROPIC_VARS: [&str; 7] = [
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "ANTHROPIC_CUSTOM_HEADERS",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
];

/// Prepared isolated Claude Code ("Anthropic skin") seat targeting OpenRouter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeSkinSeat {
    pub config_dir: PathBuf,
    pub settings: Value,
    pub env: BTreeMap<String, String>,
    pub strip_env: Vec<String>,
}

/// Prepared isolated Codex seat directory targeting OpenRouter (`model_providers.openrouter`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodexOpenrouterSeat {
    pub codex_home: PathBuf,
    pub config_toml_path: PathBuf,
    pub config_toml: String,
    pub env_key: String,
    pub wire_api: String,
}

/// Prepared isolated Hermes ACP seat targeting OpenRouter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HermesOpenrouterSeat {
    pub binary: PathBuf,
    pub profile_dir: PathBuf,
    pub args: Vec<String>,
    pub provider: String,
    pub model: Option<String>,
}

/// Ensures every directory component from `home` down to `rel` is a real directory (never a symlink) with mode `0700`.
pub(super) fn ensure_private_subdir(home: &Path, parts: &[&str]) -> Result<PathBuf, String> {
    let mut cur = home.to_path_buf();
    for part in parts {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err("OpenRouter provider folder must not be a symlink".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&cur).map_err(|_| "could not create OpenRouter provider folder")?;
                let _ = fs::set_permissions(&cur, fs::Permissions::from_mode(0o700));
            }
            Err(_) => return Err("could not inspect OpenRouter provider folder".into()),
        }
    }
    Ok(cur)
}

fn shell_single_quote(path: &str) -> String {
    let escaped = path.replace('\'', "'\\''");
    format!("'{escaped}'")
}

/// Prepares an isolated Claude Code ("Anthropic skin") seat targeting OpenRouter.
///
/// Enforces both credential isolation conditions:
/// 1. `ANTHROPIC_BASE_URL` is always paired with `apiKeyHelper` (`<nunchiro> provider key openrouter`).
/// 2. Inherited `ANTHROPIC_AUTH_TOKEN` and `ANTHROPIC_API_KEY` are explicitly stripped from the seat env.
pub fn prepare_claude_skin_seat(
    home: &Path,
    nunchiro_exe: &Path,
    inherited_env: &BTreeMap<String, String>,
    small_fast_model: Option<&str>,
) -> Result<ClaudeSkinSeat, String> {
    let exe_str = nunchiro_exe
        .to_str()
        .filter(|s| !s.is_empty() && nunchiro_exe.is_absolute() && !s.chars().any(char::is_control))
        .ok_or_else(|| "invalid Nunchiro executable path for OpenRouter key helper".to_string())?;
    let fast_model = small_fast_model.unwrap_or(DEFAULT_SMALL_FAST_MODEL);
    if !is_valid_model_slug(fast_model) || !fast_model.contains('/') {
        return Err("invalid OpenRouter model slug".into());
    }
    let config_dir = ensure_private_subdir(home, &["providers", "openrouter", "claude"])?;
    let helper_cmd = format!("{} provider key openrouter", shell_single_quote(exe_str));
    let settings = json!({
        "apiKeyHelper": helper_cmd,
        "env": {
            "ANTHROPIC_BASE_URL": ANTHROPIC_SKIN_BASE_URL,
            "ANTHROPIC_SMALL_FAST_MODEL": fast_model,
            "ANTHROPIC_DEFAULT_HAIKU_MODEL": fast_model,
        }
    });
    let mut env = inherited_env.clone();
    for key in STRIPPED_ANTHROPIC_VARS {
        env.remove(key);
    }
    env.insert(
        "CLAUDE_CONFIG_DIR".into(),
        config_dir.to_string_lossy().into_owned(),
    );
    Ok(ClaudeSkinSeat {
        config_dir,
        settings,
        env,
        strip_env: STRIPPED_ANTHROPIC_VARS
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
    })
}

/// Renders the hook-safe Codex `config.toml` for OpenRouter (`wire_api = "responses"` and
/// allowlisted `shell_environment_policy`).
pub fn render_codex_openrouter_config() -> String {
    format!(
        "model_provider = \"openrouter\"\n\n\
[model_providers.openrouter]\n\
name = \"OpenRouter\"\n\
base_url = \"{CODEX_OPENROUTER_BASE_URL}\"\n\
env_key = \"{CODEX_OPENROUTER_ENV_KEY}\"\n\
wire_api = \"{CODEX_OPENROUTER_WIRE_API}\"\n\n\
[shell_environment_policy]\n\
inherit = \"core\"\n\
exclude = [\"{CODEX_OPENROUTER_ENV_KEY}\", \"OPENROUTER_*\"]\n"
    )
}

/// Prepares the isolated Codex source dir `<home>/providers/openrouter/codex` with `config.toml`
/// and guarantees zero `auth.json` (never copies ChatGPT sign-in tokens).
pub fn prepare_codex_openrouter_seat(home: &Path) -> Result<CodexOpenrouterSeat, String> {
    let codex_home = ensure_private_subdir(home, &["providers", "openrouter", "codex"])?;
    let auth_path = codex_home.join("auth.json");
    if let Ok(meta) = fs::symlink_metadata(&auth_path)
        && (meta.is_file() || meta.file_type().is_symlink())
    {
        fs::remove_file(&auth_path)
            .map_err(|_| "could not remove stray auth.json from OpenRouter Codex folder")?;
    }
    let config_toml = render_codex_openrouter_config();
    let config_toml_path = codex_home.join("config.toml");
    crate::store::atomic_write(&config_toml_path, config_toml.as_bytes())?;
    let _ = fs::set_permissions(&config_toml_path, fs::Permissions::from_mode(0o600));
    Ok(CodexOpenrouterSeat {
        codex_home,
        config_toml_path,
        config_toml,
        env_key: CODEX_OPENROUTER_ENV_KEY.into(),
        wire_api: CODEX_OPENROUTER_WIRE_API.into(),
    })
}

/// Resolves the installed Hermes ACP binary (user `agents.toml` override or `PATH`).
pub fn resolve_hermes_binary(home: &Path) -> Option<PathBuf> {
    if let Ok(entry) = crate::acp::config::find(home, "hermes")
        && let Some(path) = crate::acp::found(&entry.command)
    {
        return Some(path);
    }
    crate::acp::found("hermes")
}

/// Prepares an isolated Hermes ACP profile for OpenRouter, refusing cleanly if Hermes is not installed.
pub fn prepare_hermes_openrouter_seat(
    home: &Path,
    model: Option<&str>,
) -> Result<HermesOpenrouterSeat, String> {
    if let Some(m) = model
        && !is_valid_model_slug(m)
    {
        return Err("invalid OpenRouter model slug".into());
    }
    let Some(binary) = resolve_hermes_binary(home) else {
        return Err(
            "Hermes is not installed; install Hermes or pick Claude Code or Codex for OpenRouter"
                .into(),
        );
    };
    let profile_dir = ensure_private_subdir(home, &["providers", "openrouter", "hermes"])?;
    Ok(HermesOpenrouterSeat {
        binary,
        profile_dir,
        args: vec!["acp".into()],
        provider: "openrouter".into(),
        model: model.map(str::to_string),
    })
}
