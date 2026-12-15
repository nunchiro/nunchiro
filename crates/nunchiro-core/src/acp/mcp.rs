//! ACP v1 stdio `mcpServers` payload construction and strict validation for `session/new` and `session/load`.
//!
//! Default-deny: only MCP servers explicitly granted in a launch's resolved `EffectiveGrants` and
//! verified against the HMAC-sealed store (`extensions/mcp.json`) are passed, always as stdio
//! entries with empty `env` and an absolute executable path. Never invokes a shell or subprocess
//! directly, and never silently drops servers without logging and reporting what was actually sent.
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path};

pub const MAX_ACP_MCP_SERVERS: usize = 32;
pub const MAX_ACP_MCP_NAME_BYTES: usize = 64;
pub const MAX_ACP_MCP_COMMAND_BYTES: usize = 4096;
pub const MAX_ACP_MCP_ARGS: usize = 64;
pub const MAX_ACP_MCP_ARG_BYTES: usize = 4096;
pub const MAX_ACP_MCP_PAYLOAD_BYTES: usize = 64 * 1024;

/// Validated ACP v1 stdio `McpServer` entry (`env` is always empty on the wire).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpMcpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

/// Outcome of resolving and bounding ACP stdio `mcpServers` for a launch.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedAcpMcp {
    pub(crate) wire: Vec<Value>,
    pub(crate) sent_names: Vec<String>,
    pub(crate) dropped: Vec<(String, String)>,
}

fn valid_server_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ACP_MCP_NAME_BYTES
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn no_control_chars(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

fn is_executable_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn has_parent_dir(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::ParentDir))
}

/// Resolves a stdio MCP server command to an absolute path to an existing executable file.
///
/// Bare command names (such as `npx` or `node`) are searched on `path_env` (only absolute `PATH`
/// entries are searched). Relative paths containing `/` and non-executable or missing files are
/// refused (`None`). Never spawns a subprocess.
pub(crate) fn resolve_executable_in(command: &str, path_env: Option<&OsStr>) -> Option<String> {
    if command.is_empty() || command.len() > MAX_ACP_MCP_COMMAND_BYTES || !no_control_chars(command)
    {
        return None;
    }
    let resolved = if command.contains('/') {
        let p = Path::new(command);
        if !p.is_absolute() || has_parent_dir(p) || !is_executable_file(p) {
            return None;
        }
        p.to_path_buf()
    } else {
        if command == "." || command == ".." {
            return None;
        }
        crate::firstrun::in_paths(path_env?, command)?
    };
    if !resolved.is_absolute() || has_parent_dir(&resolved) {
        return None;
    }
    resolved.to_str().map(str::to_string)
}

fn resolve_executable(command: &str) -> Option<String> {
    let path_env = std::env::var_os("PATH");
    resolve_executable_in(command, path_env.as_deref())
}

fn log_drop(name: &str, reason: &str) {
    eprintln!("acp mcp warning: server={name:?} action=dropped reason={reason}");
}

impl AcpMcpServer {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_server_name(&self.name) {
            return Err(format!("invalid ACP MCP server name {:?}", self.name));
        }
        let cmd_path = Path::new(&self.command);
        if self.command.is_empty()
            || self.command.len() > MAX_ACP_MCP_COMMAND_BYTES
            || !no_control_chars(&self.command)
            || !cmd_path.is_absolute()
            || has_parent_dir(cmd_path)
        {
            return Err("invalid ACP MCP stdio command".into());
        }
        if self.args.len() > MAX_ACP_MCP_ARGS
            || self
                .args
                .iter()
                .any(|a| a.len() > MAX_ACP_MCP_ARG_BYTES || !no_control_chars(a))
        {
            return Err("invalid ACP MCP stdio args".into());
        }
        Ok(())
    }

    pub fn to_wire_value(&self) -> Result<Value, String> {
        self.validate()?;
        Ok(json!({
            "name": self.name,
            "command": self.command,
            "args": self.args,
            "env": [],
        }))
    }
}

/// Validates and serializes ACP stdio MCP servers up to the server-count and 64 KiB payload caps.
///
/// Invalid, duplicate, over-limit (>32), or over-budget (>64 KiB) entries are logged and dropped
/// individually without dropping earlier valid servers (retaining the largest valid prefix that
/// fits within 64 KiB).
pub(crate) fn encode_bounded(servers: &[AcpMcpServer]) -> ResolvedAcpMcp {
    let mut seen = BTreeSet::new();
    let mut out = ResolvedAcpMcp::default();
    let mut bytes = 2usize; // "[]"
    let mut budget_exceeded = false;

    for server in servers {
        if out.wire.len() >= MAX_ACP_MCP_SERVERS {
            let reason = format!("exceeds max ACP MCP server limit ({MAX_ACP_MCP_SERVERS})");
            log_drop(&server.name, &reason);
            out.dropped.push((server.name.clone(), reason));
            continue;
        }
        if budget_exceeded {
            let reason = format!(
                "omitted after ACP MCP wire payload reached {MAX_ACP_MCP_PAYLOAD_BYTES} byte limit"
            );
            log_drop(&server.name, &reason);
            out.dropped.push((server.name.clone(), reason));
            continue;
        }
        if !seen.insert(server.name.clone()) {
            let reason = "duplicate ACP MCP server name".to_string();
            log_drop(&server.name, &reason);
            out.dropped.push((server.name.clone(), reason));
            continue;
        }
        let val = match server.to_wire_value() {
            Ok(v) => v,
            Err(reason) => {
                log_drop(&server.name, &reason);
                out.dropped.push((server.name.clone(), reason));
                continue;
            }
        };
        let entry_bytes = val.to_string().len() + usize::from(!out.wire.is_empty());
        if bytes.saturating_add(entry_bytes) > MAX_ACP_MCP_PAYLOAD_BYTES {
            let reason = format!("wire payload exceeds {MAX_ACP_MCP_PAYLOAD_BYTES} byte limit");
            log_drop(&server.name, &reason);
            out.dropped.push((server.name.clone(), reason));
            budget_exceeded = true;
            continue;
        }
        bytes = bytes.saturating_add(entry_bytes);
        out.wire.push(val);
        out.sent_names.push(server.name.clone());
    }
    out
}

/// Resolves the ACP `mcpServers` wire array for a session launch from its resolved `EffectiveGrants`.
///
/// Default-deny: returns empty when `effective_grants` is `None` or grants no MCP servers. Only
/// verified HMAC-sealed own servers explicitly listed in `effective_grants.mcp_servers` whose
/// command resolves to an existing absolute executable are encoded, always with empty `env`.
/// Any dropped server is logged and omitted from `sent_names` so `effective_grants` matches what
/// was actually sent to ACP.
pub(crate) fn resolve_for_launch(
    home: &Path,
    effective_grants: Option<&crate::api::EffectiveGrants>,
) -> ResolvedAcpMcp {
    let Some(grants) = effective_grants else {
        return ResolvedAcpMcp::default();
    };
    if grants.mcp_servers.is_empty() {
        return ResolvedAcpMcp::default();
    }
    let specs = crate::extensions::sealed_specs_by_names(home, &grants.mcp_servers);
    let sealed_names: BTreeSet<&str> = specs.iter().map(|(n, _, _)| n.as_str()).collect();
    let mut pre_dropped = Vec::new();
    for granted in &grants.mcp_servers {
        if !sealed_names.contains(granted.as_str()) {
            let reason = "missing or failed HMAC seal in extensions/mcp.json".to_string();
            log_drop(granted, &reason);
            pre_dropped.push((granted.clone(), reason));
        }
    }

    let mut candidates = Vec::with_capacity(specs.len());
    for (name, command, args) in specs {
        let Some(abs_cmd) = resolve_executable(&command) else {
            let reason = format!(
                "command {command:?} could not be resolved to an existing absolute executable"
            );
            log_drop(&name, &reason);
            pre_dropped.push((name, reason));
            continue;
        };
        candidates.push(AcpMcpServer {
            name,
            command: abs_cmd,
            args,
        });
    }

    let mut resolved = encode_bounded(&candidates);
    if !pre_dropped.is_empty() {
        pre_dropped.append(&mut resolved.dropped);
        resolved.dropped = pre_dropped;
    }
    resolved
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
