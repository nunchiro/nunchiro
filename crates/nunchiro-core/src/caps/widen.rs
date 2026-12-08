//! K3 step 5 for a caller's arguments, by agent and by the permission the start resolved to: besides a bypass
//! (`names_bypass`, any agent), the flags that widen the permission some other way. Mirrors the capped-machine check
//! (`agent_permission::capped_args`): a settings file or an allow list can set Claude's mode, a profile or a config
//! override can set Codex's, and a mode flag above the resolved permission would start the agent above it.
use super::bypass::{unquote, value};
use super::{Reach, WebReach, rank};
use crate::agent_permission::{CODEX_PERMISSION_KEYS, names_codex_key};
use crate::api::{AgentKind, PermissionChoice};

/// Claude flags that set its mode, load external agents/plugins/MCP servers, or pre-approve tools some other way.
/// Mirrors `agent_permission::capped_args`.
const CLAUDE_WIDENING: [&str; 13] = [
    "--settings",
    "--setting-sources",
    "--allowedtools",
    "--allowed-tools",
    "--permission-prompt-tool",
    "--bare",
    "--agents",
    "--agent",
    "--plugin-dir",
    "--plugin-url",
    "--mcp-config",
    "--inherit-permission-mode",
    "--permission-prompts",
];

/// Claude flags that load external MCP servers, plugins, or settings capable of introducing private connectors.
const CLAUDE_REACH_WIDENING: [&str; 5] = [
    "--mcp-config",
    "--settings",
    "--setting-sources",
    "--plugin-dir",
    "--plugin-url",
];

/// Codex long flags that pick a profile, override approvals/sandbox (dropping the core's ceiling args), or alter
/// trust/rules/config below full access.
const CODEX_WIDENING: [&str; 7] = [
    "--profile",
    "--ask-for-approval",
    "--sandbox",
    "--trust",
    "--ignore-rules",
    "--ignore-user-config",
    "--dangerously-bypass-hook-trust",
];

/// The first caller argument that would run `kind` above `permission`, as spelled (with its value when it takes the
/// next word). Nothing at full access. A bypass is `names_bypass`'s to name.
pub fn names_widening(
    kind: AgentKind,
    permission: PermissionChoice,
    args: &[String],
) -> Option<String> {
    if permission == PermissionChoice::FullAccess {
        return None;
    }
    (0..args.len()).find_map(|i| {
        let took_next = widens_at(kind, permission, args, i)?;
        Some(match args.get(i + 1) {
            Some(next) if took_next => format!("{} {next}", args[i]),
            _ => args[i].clone(),
        })
    })
}

/// Checks caller arguments that could widen a seat's Reach (for example loading MCP servers or external settings into
/// a non-private or sealed-web seat), regardless of permission level.
pub fn names_reach_widening(kind: AgentKind, reach: Reach, args: &[String]) -> Option<String> {
    if reach.private && reach.web != WebReach::Sealed {
        return None;
    }
    (0..args.len()).find_map(|i| {
        let took_next = reach_widens_at(kind, args, i)?;
        Some(match args.get(i + 1) {
            Some(next) if took_next => format!("{} {next}", args[i]),
            _ => args[i].clone(),
        })
    })
}

fn reach_widens_at(kind: AgentKind, args: &[String], i: usize) -> Option<bool> {
    let t = unquote(&args[i]);
    let next = args.get(i + 1).map(|n| unquote(n));
    let low = t.to_ascii_lowercase();
    let flag = low.split('=').next().unwrap_or(&low);
    match kind {
        AgentKind::Claude => CLAUDE_REACH_WIDENING.contains(&flag).then_some(false),
        AgentKind::Codex => {
            if flag == "--profile" || (!low.starts_with("--") && low.starts_with("-p")) {
                return Some(false);
            }
            if t.starts_with("-C") {
                return None;
            }
            value(t, next, "--config", Some("-c")).and_then(|(v, took_next)| {
                let key = unquote(v)
                    .split_once('=')
                    .map(|(k, _)| k.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
                    .unwrap_or_default();
                (key.starts_with("mcp_servers") || key == "profile").then_some(took_next)
            })
        }
        AgentKind::Acp | AgentKind::Shell => None,
    }
}

/// Whether the argument at `i` widens, and whether it took the next word as its value.
fn widens_at(
    kind: AgentKind,
    permission: PermissionChoice,
    args: &[String],
    i: usize,
) -> Option<bool> {
    let t = unquote(&args[i]);
    let next = args.get(i + 1).map(|n| unquote(n));
    let low = t.to_ascii_lowercase();
    let flag = low.split('=').next().unwrap_or(&low);
    let above = |p: PermissionChoice| rank(p) > rank(permission);
    let valued = |long, short, widens: &dyn Fn(&str) -> bool| {
        value(t, next, long, short)
            .and_then(|(v, took_next)| widens(unquote(v)).then_some(took_next))
    };
    match kind {
        AgentKind::Claude => {
            if CLAUDE_WIDENING.contains(&flag) {
                // Each but `--bare` takes a value; naming the flag alone is enough.
                return Some(false);
            }
            valued("--permission-mode", None, &|mode| above(claude_mode(mode)))
        }
        AgentKind::Codex => {
            // `-p` (profile), `-a` (approvals), `-s` (sandbox) and their long forms can carry or override Codex's
            // policy (Claude's `-p` is its prompt, never checked here).
            if (!low.starts_with("--")
                && (low.starts_with("-p") || low.starts_with("-a") || low.starts_with("-s")))
                || CODEX_WIDENING.contains(&flag)
            {
                return Some(false);
            }
            if flag == "--approve-for-me" && above(PermissionChoice::Auto) {
                return Some(false);
            }
            // Codex's `-C` is its folder, not `-c`.
            if t.starts_with("-C") {
                return None;
            }
            valued("--config", Some("-c"), &|kv| {
                codex_override_widens(kv, permission)
            })
        }
        AgentKind::Acp | AgentKind::Shell => None,
    }
}

/// The choice a `--permission-mode` value runs Claude in. A value this build does not know counts as full access.
fn claude_mode(mode: &str) -> PermissionChoice {
    match mode.to_ascii_lowercase().as_str() {
        "default" | "manual" | "plan" => PermissionChoice::Ask,
        "acceptedits" | "accept-edits" => PermissionChoice::AcceptEdits,
        "auto" => PermissionChoice::Auto,
        _ => PermissionChoice::FullAccess,
    }
}

/// A Codex `-c` override below full access: any permission key but the reviewer is refused, whatever its value (as on
/// a capped machine, `on-request` is no safer to let through than `never`); the reviewer below auto, where `agent`
/// would approve for the seat. An override that does not read as `key=value` fails closed (`names_codex_key`).
fn codex_override_widens(kv: &str, permission: PermissionChoice) -> bool {
    let others: Vec<&str> = CODEX_PERMISSION_KEYS
        .into_iter()
        .filter(|k| *k != "approvals_reviewer")
        .collect();
    names_codex_key(kv, &others)
        || (rank(permission) < rank(PermissionChoice::Auto)
            && names_codex_key(kv, &["approvals_reviewer"]))
}
