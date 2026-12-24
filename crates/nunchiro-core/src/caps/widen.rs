//! K3 step 5 for a caller's arguments, by agent and by the permission the start resolved to: besides a bypass
//! (`names_bypass`, any agent), the flags that widen the permission some other way. Mirrors the capped-machine check
//! (`agent_permission::capped_args`): a settings file or an allow list can set Claude's mode, a profile or a config
//! override can set Codex's, and a mode flag above the resolved permission would start the agent above it.
use super::bypass::{unquote, value};
use super::{Reach, rank};
use crate::agent_permission::{
    CODEX_BYPASS, CODEX_PERMISSION_KEYS, START_IN_SKIP, names_codex_key,
};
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

/// Claude flags that load external MCP servers, plugins, agents, browser integrations, or settings capable of widening Reach.
const CLAUDE_REACH_WIDENING: [&str; 8] = [
    "--mcp-config",
    "--settings",
    "--setting-sources",
    "--plugin-dir",
    "--plugin-url",
    "--chrome",
    "--agents",
    "--agent",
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

/// Checks caller arguments that could widen a seat's Reach (for example loading external MCP servers, plugins,
/// agents, browser integrations, or config overrides), regardless of permission level or `reach.private`.
pub fn names_reach_widening(kind: AgentKind, _reach: Reach, args: &[String]) -> Option<String> {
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
        AgentKind::Claude => {
            if !CLAUDE_REACH_WIDENING.contains(&flag) {
                return None;
            }
            // A server list or settings whose servers and plugins are all ordinary developer tools adds no private
            // reach; a private name, or a value that cannot be read, stays a widening.
            let ordinary = |v: &str| match flag {
                "--mcp-config" => {
                    crate::extensions::mcp_detect::mcp_config_value_private(v).is_none()
                }
                "--settings" => crate::extensions::mcp_detect::settings_value_private(v).is_none(),
                _ => false,
            };
            let values: Vec<&str> = match t.split_once('=') {
                Some((_, v)) => vec![v],
                None if flag == "--mcp-config" => args[i + 1..]
                    .iter()
                    .map(|a| unquote(a))
                    .take_while(|a| !a.starts_with("--"))
                    .collect(),
                None => next.into_iter().collect(),
            };
            let all_ordinary = !values.is_empty() && values.iter().all(|v| ordinary(v));
            (!all_ordinary).then_some(false)
        }
        AgentKind::Codex => {
            if flag == "--profile" || (!low.starts_with("--") && low.starts_with("-p")) {
                return Some(false);
            }
            if t.starts_with("-C") {
                return None;
            }
            value(t, next, "--config", Some("-c")).and_then(|(v, took_next)| {
                names_codex_key(unquote(v), &["mcp_servers", "profile"]).then_some(took_next)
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
        AgentKind::Acp => valued("--mode", None, &|mode| {
            let choice = super::canonical::from_native(AgentKind::Acp, mode)
                .map_or(PermissionChoice::FullAccess, super::canonical::to_choice);
            above(choice)
        }),
        AgentKind::Shell => None,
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

/// The mode the words an agent starts with put it in. Words that contradict each other count as Ask, so that a session
/// never counts as higher than it runs. None when they name no mode, and its own configuration decides.
pub(crate) fn stated_mode(kind: AgentKind, parts: &[&[String]]) -> Option<PermissionChoice> {
    use AgentKind::{Claude, Codex};
    use PermissionChoice::*;
    let mut args = parts.concat();
    // After `--` comes a prompt, which states nothing.
    args.truncate(args.iter().position(|a| a == "--").unwrap_or(args.len()));
    let at = |i: usize| (unquote(&args[i]), args.get(i + 1).map(|n| unquote(n)));
    let only = |long, short, want: &str| {
        let all = (0..args.len()).filter_map(|i| value(at(i).0, at(i).1, long, Some(short)));
        all.map(|(v, _)| v).eq([want])
    };
    let key = |a: &String| CODEX_PERMISSION_KEYS.iter().any(|key| a.contains(key));
    // Codex's bypass in its two long halves, as a person may type it: only when nothing else sets either of them.
    let full = only("--ask-for-approval", "-a", "never")
        && only("--sandbox", "-s", "danger-full-access")
        && !args.iter().any(key);
    let stated = |i: usize| {
        let (t, next) = at(i);
        match (kind, t) {
            (Claude, START_IN_SKIP) | (Codex, CODEX_BYPASS | "--yolo") => Some(FullAccess),
            (Codex, "--approve-for-me") => Some(Auto),
            (Codex, _) => value(t, next, "--ask-for-approval", Some("-a"))
                .or_else(|| value(t, next, "--sandbox", Some("-s")))
                .map(|_| if full { FullAccess } else { Ask }),
            // `claude_mode` reads an unknown mode as Full access: the safe side for a limit, not for this.
            (Claude, _) => match value(t, next, "--permission-mode", None)?.0 {
                m if m.eq_ignore_ascii_case("bypassPermissions") => Some(FullAccess),
                m => Some(claude_mode(m)).map(|p| if p == FullAccess { Ask } else { p }),
            },
            _ => None,
        }
    };
    let same = |a, b| if a == b { a } else { Ask };
    (0..args.len()).filter_map(stated).reduce(same)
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
