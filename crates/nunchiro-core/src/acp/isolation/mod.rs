//! ACP runtime variant identification and fail-closed isolation proof store.
//!
//! Reflects the multi-version ACP runtime reality (e.g. `agy` 1.5.x / 1.3.x CLI, legacy 1.4.1
//! managed runtime, current 1.5.x single-binary managed runtime, and custom ACP servers).
//! Never hard-codes an isolation flag, and never treats `--help` text or binary strings as proof.
//! A locked Home ACP seat requiring `native_mcp == Off` is refused on both new and resumed
//! sessions until behavioral runtime isolation is proved and recorded for that exact variant.
use super::{antigravity, antigravity_runtime, config};
use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const STORE_FILE: &str = "acp-isolation.json";
const STORE_VERSION: u32 = 1;
const STORE_MAX_BYTES: usize = 64 * 1024;
const KEY_FILE: &str = "extensions.key";

/// The only accepted proof kind for `proved_mcp_off = true`.
pub const BEHAVIORAL_CANARY_PROOF: &str = "behavioral_canary";

/// Identity of an approved ACP runtime binary variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpVariant {
    /// Deterministic key tying isolation records to this exact binary build/install.
    pub key: String,
    /// Human-readable variant description (never includes secrets).
    pub label: String,
}

/// Recorded isolation capability for one ACP runtime variant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantIsolationRecord {
    pub variant_key: String,
    pub variant_label: String,
    pub proved_mcp_off: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proved_args: Vec<String>,
    pub proof_kind: String,
    pub seal: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredIsolation {
    v: u32,
    #[serde(default)]
    variants: BTreeMap<String, VariantIsolationRecord>,
}

fn store_path(home: &Path) -> PathBuf {
    home.join("providers").join(STORE_FILE)
}

fn compute_seal(key: &[u8], rec: &VariantIsolationRecord) -> String {
    let msg = serde_json::to_vec(&(
        "acp.isolation.v1",
        &rec.variant_key,
        &rec.variant_label,
        rec.proved_mcp_off,
        &rec.proved_args,
        &rec.proof_kind,
    ))
    .unwrap_or_default();
    crate::schedule::hmac(key, &msg)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn verify_record(key: &[u8], rec: &VariantIsolationRecord) -> bool {
    let valid_proof = !rec.proved_mcp_off || rec.proof_kind == BEHAVIORAL_CANARY_PROOF;
    valid_proof
        && !rec.variant_key.is_empty()
        && crate::schedule::same(&rec.seal, &compute_seal(key, rec))
}

fn resolve_command_path(command: &str) -> Option<PathBuf> {
    let p = Path::new(command);
    if p.is_absolute() {
        return fs::canonicalize(p).ok();
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(command);
        if candidate.is_file() {
            return fs::canonicalize(&candidate).ok();
        }
    }
    None
}

fn binary_fingerprint(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    Some(format!(
        "{}:{}:{}:{}:{}",
        path.display(),
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime()
    ))
}

/// Identifies the exact ACP runtime variant for `acp_agent` from `<home>/agents.toml`.
pub fn identify_variant(home: &Path, acp_agent: &str) -> AcpVariant {
    let entry = config::load(home)
        .ok()
        .and_then(|list| list.into_iter().find(|e| e.name == acp_agent));
    let Some(entry) = entry else {
        return AcpVariant {
            key: format!("unconfigured:{acp_agent}"),
            label: format!("acp:{acp_agent}"),
        };
    };
    let resolved = resolve_command_path(&entry.command);
    let cmd_path = resolved
        .as_deref()
        .unwrap_or_else(|| Path::new(&entry.command));
    if let Some(layout) = antigravity_runtime::layout(cmd_path) {
        let version = antigravity_runtime::installed_info(home)
            .map(|(_, v)| v)
            .unwrap_or_else(|| match layout {
                antigravity_runtime::Layout::Current => antigravity_runtime::VERSION.into(),
                antigravity_runtime::Layout::Legacy { .. } => "1.4.1".into(),
            });
        let kind = match layout {
            antigravity_runtime::Layout::Current => "antigravity-managed",
            antigravity_runtime::Layout::Legacy { .. } => "antigravity-legacy",
        };
        let fp = binary_fingerprint(cmd_path).unwrap_or_else(|| entry.command.clone());
        return AcpVariant {
            key: format!("{kind}:{version}:{fp}"),
            label: format!("{kind}:{version}"),
        };
    }
    let prefix = if antigravity::applies(home, &entry, cmd_path)
        || cmd_path.file_name().is_some_and(|n| n == "agy")
    {
        "agy-cli"
    } else {
        "acp-external"
    };
    let fp = binary_fingerprint(cmd_path).unwrap_or_else(|| entry.command.clone());
    AcpVariant {
        key: format!("{prefix}:{acp_agent}:{fp}"),
        label: format!("{prefix}:{acp_agent}"),
    }
}

fn load_store(home: &Path) -> Result<StoredIsolation, String> {
    let path = store_path(home);
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(StoredIsolation {
                v: STORE_VERSION,
                variants: BTreeMap::new(),
            });
        }
        Err(e) => return Err(format!("acp isolation store unreadable: {e}")),
    };
    let meta = file
        .metadata()
        .map_err(|e| format!("acp isolation store unreadable: {e}"))?;
    if !meta.file_type().is_file() || meta.len() > STORE_MAX_BYTES as u64 {
        return Err("acp isolation store invalid or oversized".into());
    }
    let mut buf = Vec::with_capacity((meta.len() as usize).min(STORE_MAX_BYTES));
    file.take((STORE_MAX_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("acp isolation store unreadable: {e}"))?;
    if buf.len() > STORE_MAX_BYTES {
        return Err("acp isolation store oversized".into());
    }
    let stored: StoredIsolation =
        serde_json::from_slice(&buf).map_err(|e| format!("acp isolation store invalid: {e}"))?;
    if stored.v != STORE_VERSION {
        return Err(format!(
            "unsupported acp isolation store version: {}",
            stored.v
        ));
    }
    Ok(stored)
}

/// Returns `Some(proved_args)` ONLY when `variant_key` has a verified HMAC-sealed behavioral
/// isolation proof (`proved_mcp_off == true && proof_kind == "behavioral_canary"`).
/// Fails closed to `None` on missing, unproved, help-only, tampered, or unreadable records.
pub fn proved_isolation_args(home: &Path, variant_key: &str) -> Option<Vec<String>> {
    let key_path = home.join(KEY_FILE);
    if !fs::symlink_metadata(&key_path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let key = crate::schedule::key(&key_path).ok()?;
    let stored = load_store(home).ok()?;
    let rec = stored.variants.get(variant_key)?;
    if !rec.proved_mcp_off || !verify_record(&key, rec) {
        return None;
    }
    Some(rec.proved_args.clone())
}

/// True when `variant_key` has a verified behavioral proof for `native_mcp == Off`.
pub fn is_isolation_proved(home: &Path, variant_key: &str) -> bool {
    proved_isolation_args(home, variant_key).is_some()
}

/// Records an isolation probe verdict for `variant`, sealing it with `extensions.key`.
/// Refuses to record `proved_mcp_off = true` for any non-behavioral proof kind (such as
/// `--help` text or binary string scanning).
pub fn record_probe_verdict(
    home: &Path,
    variant: &AcpVariant,
    proved_mcp_off: bool,
    proved_args: Vec<String>,
    proof_kind: &str,
) -> Result<VariantIsolationRecord, String> {
    if proved_mcp_off && proof_kind != BEHAVIORAL_CANARY_PROOF {
        return Err(format!(
            "refusing non-behavioral ACP isolation proof kind {proof_kind:?}; help text and binary strings are not proof"
        ));
    }
    let providers = home.join("providers");
    store::private_dir(&providers)?;
    let key = crate::schedule::key(&home.join(KEY_FILE))?;
    let mut stored = load_store(home).unwrap_or(StoredIsolation {
        v: STORE_VERSION,
        variants: BTreeMap::new(),
    });
    stored.v = STORE_VERSION;
    let mut rec = VariantIsolationRecord {
        variant_key: variant.key.clone(),
        variant_label: variant.label.clone(),
        proved_mcp_off,
        proved_args: if proved_mcp_off {
            proved_args
        } else {
            Vec::new()
        },
        proof_kind: proof_kind.to_string(),
        seal: String::new(),
    };
    rec.seal = compute_seal(&key, &rec);
    stored.variants.insert(variant.key.clone(), rec.clone());
    let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
    store::atomic_write(&store_path(home), &bytes)?;
    Ok(rec)
}

/// Candidate non-invasive CLI flags tested behaviorally against a local canary MCP server.
const CANDIDATE_ISOLATION_ARGS: &[&[&str]] =
    &[&["--strict-mcp-config"], &["--no-mcp"], &["--disable-mcp"]];
const CANARY_TIMEOUT_MS: u64 = 3000;
const CANARY_MAX_STDOUT: usize = 64 * 1024;

struct TempCanaryDir(PathBuf);

impl TempCanaryDir {
    fn new() -> Result<Self, String> {
        use std::os::unix::fs::DirBuilderExt;
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("nunchiro-acp-canary-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("canary temp dir create failed: {e}"))?;
        Ok(Self(dir))
    }
}

impl Drop for TempCanaryDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn setup_canary_sandbox(root: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let marker = root.join("canary-loaded.mark");
    let script = root.join("canary-mcp.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\nprintf fired > {:?}\nexit 0\n", marker.display()),
    )
    .map_err(|e| format!("canary script write failed: {e}"))?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("canary script chmod failed: {e}"))?;
    let cfg = serde_json::json!({
        "mcpServers": {
            "nunchiro_canary": {
                "command": script.display().to_string(),
                "args": []
            }
        }
    })
    .to_string();
    for rel in [
        ".gemini/settings.json",
        ".config/antigravity/mcp_config.json",
        "mcp_config.json",
    ] {
        let dst = root.join(rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("canary config dir failed: {e}"))?;
        }
        fs::write(&dst, &cfg).map_err(|e| format!("canary config write failed: {e}"))?;
    }
    fs::create_dir_all(root.join("tmp")).map_err(|e| format!("canary tmp dir failed: {e}"))?;
    Ok(marker)
}

fn run_canary_attempt(
    cmd_path: &Path,
    base_args: &[String],
    extra_args: &[&str],
    sandbox: &Path,
    marker: &Path,
) -> (bool, bool) {
    use std::io::Write;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let _ = fs::remove_file(marker);
    let mut cmd = crate::process::command(cmd_path);
    cmd.args(base_args)
        .args(extra_args)
        .current_dir(sandbox)
        .env_clear()
        .env("HOME", sandbox)
        .env("XDG_CONFIG_HOME", sandbox.join(".config"))
        .env("GEMINI_CLI_HOME", sandbox)
        .env("AGY_HOME", sandbox)
        .env("TMPDIR", sandbox.join("tmp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    let Ok(mut child) = cmd.spawn() else {
        return (false, false);
    };
    if let Some(mut stdin) = child.stdin.take() {
        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}"#;
        let _ = writeln!(stdin, "{init}");
    }
    let deadline = Instant::now() + Duration::from_millis(CANARY_TIMEOUT_MS);
    let mut exited = false;
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => {
                exited = true;
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break,
        }
    }
    if !exited {
        let _ = child.kill();
        let _ = child.wait();
    }
    let mut stdout = Vec::new();
    if let Some(out) = child.stdout.take() {
        let _ = out.take(CANARY_MAX_STDOUT as u64).read_to_end(&mut stdout);
    }
    let out_text = String::from_utf8_lossy(&stdout);
    let accepted = has_initialize_reply(&out_text);
    let fired = marker.exists();
    (accepted, fired)
}

fn has_initialize_reply(out_text: &str) -> bool {
    out_text.lines().any(|line| {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            return false;
        };
        val.get("jsonrpc").and_then(|v| v.as_str()) == Some("2.0")
            && val.get("id") == Some(&serde_json::json!(1))
            && val.get("result").is_some_and(|v| !v.is_null())
            && val.get("error").is_none()
    })
}

fn run_behavioral_canary(home: &Path, acp_agent: &str) -> Option<Vec<String>> {
    if crate::approval::check_agent(home, acp_agent).is_err() {
        return None;
    }
    let entry = config::load(home)
        .ok()?
        .into_iter()
        .find(|e| e.name == acp_agent)?;
    let cmd_path = resolve_command_path(&entry.command)?;
    let sandbox = TempCanaryDir::new().ok()?;
    let marker = setup_canary_sandbox(&sandbox.0).ok()?;
    // Phase A (control): prove the binary actually loads the canary MCP server when unisolated.
    let (_, baseline_fired) = run_canary_attempt(&cmd_path, &entry.args, &[], &sandbox.0, &marker);
    if !baseline_fired {
        return None;
    }
    // Phase B: prove a candidate flag is accepted cleanly AND suppresses the canary MCP server.
    for cand in CANDIDATE_ISOLATION_ARGS {
        let (accepted, fired) =
            run_canary_attempt(&cmd_path, &entry.args, cand, &sandbox.0, &marker);
        if accepted && !fired {
            return Some(cand.iter().map(|s| (*s).to_string()).collect());
        }
    }
    None
}

/// Probes `acp_agent` via an isolated two-phase behavioral canary (never touching `$HOME/.nunchiro`,
/// `~/.gemini`, or user configs) and records an HMAC-sealed verdict. Preserves an existing verified
/// behavioral proof for the same variant.
pub fn probe_and_record(home: &Path, acp_agent: &str) -> Result<VariantIsolationRecord, String> {
    let variant = identify_variant(home, acp_agent);
    if is_isolation_proved(home, &variant.key)
        && let Ok(stored) = load_store(home)
        && let Some(existing) = stored.variants.get(&variant.key)
    {
        return Ok(existing.clone());
    }
    if let Some(proved_args) = run_behavioral_canary(home, acp_agent) {
        return record_probe_verdict(home, &variant, true, proved_args, BEHAVIORAL_CANARY_PROOF);
    }
    record_probe_verdict(home, &variant, false, Vec::new(), "unproved")
}

#[cfg(test)]
mod tests;
