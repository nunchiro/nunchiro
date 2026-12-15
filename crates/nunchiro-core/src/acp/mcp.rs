//! ACP v1 `mcpServers` payload construction and strict validation for `session/new` and `session/load`.
//!
//! Default-deny: only MCP servers explicitly granted in a launch's resolved `EffectiveGrants` and
//! verified against the HMAC-sealed store (`extensions/mcp.json`) are passed. Never invokes a shell
//! or subprocess directly, and never serializes ambient environment secrets.
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

pub const MAX_ACP_MCP_SERVERS: usize = 32;
pub const MAX_ACP_MCP_NAME_BYTES: usize = 64;
pub const MAX_ACP_MCP_COMMAND_BYTES: usize = 4096;
pub const MAX_ACP_MCP_ARGS: usize = 64;
pub const MAX_ACP_MCP_ARG_BYTES: usize = 4096;
pub const MAX_ACP_MCP_ENV_VARS: usize = 32;
pub const MAX_ACP_MCP_HEADERS: usize = 16;
pub const MAX_ACP_MCP_URL_BYTES: usize = 2048;
pub const MAX_ACP_MCP_PAYLOAD_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpMcpEnvVar {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpMcpHeader {
    pub name: String,
    pub value: String,
}

/// Validated ACP v1 `McpServer` entry (stdio or HTTP transport).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpMcpServer {
    Stdio {
        name: String,
        command: String,
        args: Vec<String>,
        env: Vec<AcpMcpEnvVar>,
    },
    Http {
        name: String,
        url: String,
        headers: Vec<AcpMcpHeader>,
    },
}

fn valid_server_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ACP_MCP_NAME_BYTES
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    name.len() <= 128
        && (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn no_control_chars(s: &str) -> bool {
    !s.chars().any(char::is_control)
}

fn valid_http_url(url: &str) -> bool {
    if url.is_empty()
        || url.len() > MAX_ACP_MCP_URL_BYTES
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let (rest, is_https) = if let Some(r) = url.strip_prefix("https://") {
        (r, true)
    } else if let Some(r) = url.strip_prefix("http://") {
        (r, false)
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if is_https {
        return true;
    }
    let host = if let Some(after) = authority.strip_prefix('[') {
        after.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

impl AcpMcpServer {
    pub fn name(&self) -> &str {
        match self {
            Self::Stdio { name, .. } | Self::Http { name, .. } => name,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !valid_server_name(self.name()) {
            return Err(format!("invalid ACP MCP server name {:?}", self.name()));
        }
        match self {
            Self::Stdio {
                command, args, env, ..
            } => {
                if command.is_empty()
                    || command.len() > MAX_ACP_MCP_COMMAND_BYTES
                    || !no_control_chars(command)
                {
                    return Err("invalid ACP MCP stdio command".into());
                }
                if args.len() > MAX_ACP_MCP_ARGS
                    || args
                        .iter()
                        .any(|a| a.len() > MAX_ACP_MCP_ARG_BYTES || !no_control_chars(a))
                {
                    return Err("invalid ACP MCP stdio args".into());
                }
                if env.len() > MAX_ACP_MCP_ENV_VARS
                    || env.iter().any(|e| {
                        !valid_env_name(&e.name)
                            || e.value.len() > MAX_ACP_MCP_ARG_BYTES
                            || !no_control_chars(&e.value)
                    })
                {
                    return Err("invalid ACP MCP stdio env".into());
                }
                Ok(())
            }
            Self::Http { url, headers, .. } => {
                if !valid_http_url(url) {
                    return Err("invalid ACP MCP http url".into());
                }
                if headers.len() > MAX_ACP_MCP_HEADERS
                    || headers.iter().any(|h| {
                        !valid_header_name(&h.name)
                            || h.value.len() > MAX_ACP_MCP_ARG_BYTES
                            || !no_control_chars(&h.value)
                    })
                {
                    return Err("invalid ACP MCP http headers".into());
                }
                Ok(())
            }
        }
    }

    pub fn to_wire_value(&self) -> Result<Value, String> {
        self.validate()?;
        Ok(match self {
            Self::Stdio {
                name,
                command,
                args,
                env,
            } => json!({
                "name": name,
                "command": command,
                "args": args,
                "env": env.iter().map(|e| json!({"name": e.name, "value": e.value})).collect::<Vec<_>>(),
            }),
            Self::Http { name, url, headers } => json!({
                "type": "http",
                "name": name,
                "url": url,
                "headers": headers.iter().map(|h| json!({"name": h.name, "value": h.value})).collect::<Vec<_>>(),
            }),
        })
    }
}

/// Validates and serializes a bounded list of ACP MCP server entries, enforcing unique names and
/// total wire payload cap.
pub fn encode_servers(servers: &[AcpMcpServer]) -> Result<Vec<Value>, String> {
    if servers.len() > MAX_ACP_MCP_SERVERS {
        return Err(format!(
            "too many ACP MCP servers ({} > {MAX_ACP_MCP_SERVERS})",
            servers.len()
        ));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(servers.len());
    let mut bytes = 2usize; // "[]"
    for server in servers {
        if !seen.insert(server.name()) {
            return Err(format!("duplicate ACP MCP server {:?}", server.name()));
        }
        let val = server.to_wire_value()?;
        bytes = bytes.saturating_add(val.to_string().len() + 1);
        if bytes > MAX_ACP_MCP_PAYLOAD_BYTES {
            return Err("ACP MCP servers payload exceeds size limit".into());
        }
        out.push(val);
    }
    Ok(out)
}

/// Resolves the ACP `mcpServers` wire array for a session launch from its resolved `EffectiveGrants`.
///
/// Default-deny: returns empty when `effective_grants` is `None` or grants no MCP servers. Only
/// verified HMAC-sealed own servers explicitly listed in `effective_grants.mcp_servers` are encoded,
/// always with empty `env` so no ambient secrets are forwarded.
pub(crate) fn resolve_for_launch(
    home: &Path,
    effective_grants: Option<&crate::api::EffectiveGrants>,
) -> Vec<Value> {
    let Some(grants) = effective_grants else {
        return Vec::new();
    };
    if grants.mcp_servers.is_empty() {
        return Vec::new();
    }
    let specs = crate::extensions::sealed_specs_by_names(home, &grants.mcp_servers);
    let mut servers = Vec::new();
    for (name, command, args) in specs.into_iter().take(MAX_ACP_MCP_SERVERS) {
        let candidate = AcpMcpServer::Stdio {
            name,
            command,
            args,
            env: Vec::new(),
        };
        if candidate.validate().is_ok() {
            servers.push(candidate);
        }
    }
    encode_servers(&servers).unwrap_or_default()
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
