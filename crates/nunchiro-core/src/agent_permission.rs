//! Ticket 362 (owner 11-09, following T3 Code and Orca): the permission a session the owner starts runs with, per agent.
//! Stored in `features` under `FEATURE_KEY`; absent means full access for Claude and Codex and `own` for an ACP agent, a
//! value that cannot be read means `own` (no flag). Each argument below was checked against the real CLI.
//! A Claude settings file that cannot be read counts as not disabled: Claude itself enforces the setting, so a wrong
//! read here costs the row its reason, not the guard.
use crate::api::{AgentKind, PermissionChoice};
use crate::machines::MachineAccess;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) const FEATURE_KEY: &str = "agents.permission";
pub(crate) const ALLOW_SKIP: &str = "--allow-dangerously-skip-permissions";
pub(crate) const START_IN_SKIP: &str = "--dangerously-skip-permissions";
pub(crate) const CODEX_BYPASS: &str = "--dangerously-bypass-approvals-and-sandbox";
const SETTINGS_MAX: u64 = 1 << 20;

#[cfg(test)]
thread_local! {
    /// The Codex config folder `no_mcp_args` reads in a test, so a test never reads the owner's `~/.codex`.
    pub(crate) static CODEX_HOME_IN_TEST: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Legacy/fallback arguments for starting an internal launch with no MCP server of the owner's.
/// Claude uses `--strict-mcp-config`. For Codex, `Launch::prepare` and restarts now enforce
/// `native_mcp == Off` (and all locked Home Codex seats) by stripping `[mcp_servers]` and
/// `profiles.*.mcp_servers` inside a per-seat `CODEX_HOME` (`sandbox::daily::prepare_seat_codex_home_with_mcp`),
/// never mutating `~/.codex/config.toml`. This helper remains as defense-in-depth for callers that
/// do not allocate a per-seat `CODEX_HOME`, disabling servers read from `config_dir` by name.
pub(crate) fn no_mcp_args(kind: AgentKind, config_dir: Option<&Path>) -> Vec<String> {
    match kind {
        AgentKind::Claude => vec!["--strict-mcp-config".into()],
        AgentKind::Codex => codex_user_mcp_names(config_dir)
            .into_iter()
            .flat_map(|name| ["-c".into(), format!("mcp_servers.{name}.enabled=false")])
            .collect(),
        AgentKind::Shell | AgentKind::Acp => vec![],
    }
}

/// Returns MCP server names declared in the Codex `config.toml` that this seat reads
/// (`config_dir` if set, else `$CODEX_HOME` or `~/.codex`).
pub(crate) fn codex_user_mcp_names(config_dir: Option<&Path>) -> Vec<String> {
    #[cfg(test)]
    let test_home = CODEX_HOME_IN_TEST.with_borrow(Clone::clone);
    #[cfg(not(test))]
    let test_home: Option<PathBuf> = None;
    let home = config_dir
        .map(Path::to_path_buf)
        .or(test_home)
        .or_else(|| crate::accounts::config_home(AgentKind::Codex, None));
    codex_servers(home.as_deref())
}

/// An internal Codex start that states no permission (a seat the core staffs) asks as Claude's manual does: the Ask
/// choice's `-a on-request -s workspace-write`, so Codex's own config never decides. Empty when `stated` names one.
pub(crate) fn internal_codex_mode(stated: &[String]) -> Vec<String> {
    codex_args(PermissionChoice::Ask, stated)
}

/// The MCP server names in `<home>/config.toml` that a `-c` key can spell. A file that cannot be read or parsed has
/// none: Codex refuses an invalid config at start itself.
fn codex_servers(home: Option<&Path>) -> Vec<String> {
    let Some(file) = home.map(|home| home.join("config.toml")) else {
        return vec![];
    };
    // The opened file itself is checked (`open_checked`): a seat may swap a FIFO in at any time. A seat's own Codex home
    // is the seat's to write, so a link there is never followed; the owner's config may be one.
    let open = match crate::sandbox::daily::is_seat_codex_home(&file) {
        true => crate::store::open_regular,
        false => crate::store::open_regular_following,
    };
    let text = open(&file)
        .ok()
        .and_then(|f| crate::store::read_capped(f, SETTINGS_MAX).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let Some(config) = text.and_then(|t| toml::from_str::<toml::Value>(&t).ok()) else {
        return vec![];
    };
    let spelled = |name: &str| {
        let ok = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !ok {
            eprintln!("codex: MCP server {name:?} cannot be turned off by name; it stays on");
        }
        ok
    };
    config
        .get("mcp_servers")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .map(|(name, _)| name.clone())
        .filter(|name| spelled(name))
        .collect()
}

/// The name of `kind` in the stored map for command approval (Claude and Codex only).
pub(crate) fn agent_key(kind: AgentKind) -> Option<&'static str> {
    match kind {
        AgentKind::Claude => Some("claude"),
        AgentKind::Codex => Some("codex"),
        AgentKind::Shell | AgentKind::Acp => None,
    }
}

fn valid_acp_name(name: &str) -> bool {
    crate::approval::valid_name(name) && !matches!(name, "claude" | "codex" | "shell" | "acp")
}

/// Resolves the `agents.permission` map key for Claude, Codex, generic ACP (`"acp"`),
/// or a named ACP agent (`"acp:<name>"`).
pub(crate) fn permission_key(kind: AgentKind, acp_agent: Option<&str>) -> Result<String, String> {
    match kind {
        AgentKind::Claude | AgentKind::Codex => {
            if acp_agent.is_some() {
                return Err("acp_agent is only valid for ACP agents".into());
            }
            Ok(agent_key(kind).unwrap().into())
        }
        AgentKind::Acp => match acp_agent.map(str::trim) {
            None | Some("") => Ok("acp".into()),
            Some(name) if valid_acp_name(name) => Ok(format!("acp:{name}")),
            Some(name) => Err(format!("invalid ACP agent name {name:?}")),
        },
        AgentKind::Shell => {
            Err("only Claude, Codex, and ACP agents have a permission setting".into())
        }
    }
}

pub(crate) fn stored_choice(stored: Option<&Value>, agent: &str) -> PermissionChoice {
    let default = if agent == "acp" || agent.starts_with("acp:") {
        PermissionChoice::Own
    } else {
        PermissionChoice::FullAccess
    };
    match stored {
        None => default,
        Some(Value::Object(map)) => map
            .get(agent)
            .map_or(default, PermissionChoice::deserialize_or_own),
        Some(_) => PermissionChoice::Own,
    }
}

/// Whether `agents.permission` has an explicit entry stored for `agent` (distinguishing explicit
/// `"full-access"` from the absent default when `Allow Full access` is turned off).
pub(crate) fn has_stored_choice(stored: Option<&Value>, agent: &str) -> bool {
    matches!(stored, Some(Value::Object(map)) if map.contains_key(agent))
}

/// What the user chose for an ACP agent: `acp:<name>`, then generic `acp`. None: the user never chose.
pub(crate) fn chosen_acp(stored: Option<&Value>, acp_agent: &str) -> Option<PermissionChoice> {
    let map = stored?.as_object()?;
    map.get(&format!("acp:{acp_agent}"))
        .or_else(|| map.get("acp"))
        .map(PermissionChoice::deserialize_or_own)
}

/// `chosen_acp`, with `Own` for no choice: as a limit, a default does not count.
pub(crate) fn stored_acp_choice(stored: Option<&Value>, acp_agent: &str) -> PermissionChoice {
    chosen_acp(stored, acp_agent).unwrap_or(PermissionChoice::Own)
}

/// The mode of an ACP agent for which the user chose none: Auto for Gemini, whose modes are known, else the agent's own.
/// Only by the name of the entry: the modes of another agent are not known before it has started.
pub(crate) fn default_acp(acp_agent: &str) -> PermissionChoice {
    match acp_agent {
        "antigravity" => PermissionChoice::Auto,
        _ => PermissionChoice::Own,
    }
}

/// What a new session of an ACP agent starts with, before the limits of the start.
pub(crate) fn starting_acp_choice(stored: Option<&Value>, acp_agent: &str) -> PermissionChoice {
    chosen_acp(stored, acp_agent).unwrap_or_else(|| default_acp(acp_agent))
}

/// Extracts per-ACP-agent permission choices stored under `acp:<name>` keys.
pub(crate) fn stored_acp_agents(
    stored: Option<&Value>,
) -> std::collections::BTreeMap<String, PermissionChoice> {
    let Some(Value::Object(map)) = stored else {
        return Default::default();
    };
    map.iter()
        .filter_map(|(k, v)| {
            let name = k.strip_prefix("acp:")?;
            Some((name.to_string(), PermissionChoice::deserialize_or_own(v)))
        })
        .collect()
}

/// Startup CLI arguments an ACP agent receives for its stored permission choice.
/// Leaves existing explicit `--mode` / `--dangerously-skip-permissions` flags untouched;
/// never injects `--mode accept-edits` (which `acp` subcommands reject); only emits
/// `--dangerously-skip-permissions` when `supports_skip` is true (Antigravity 1.5+).
pub(crate) fn acp_launch_args(
    choice: PermissionChoice,
    existing: &[String],
    supports_skip: bool,
) -> Vec<String> {
    if has_explicit_acp_mode(existing) {
        return vec![];
    }
    match choice {
        PermissionChoice::FullAccess if supports_skip => vec![START_IN_SKIP.into()],
        _ => vec![],
    }
}

/// Canonical `ran_mode` string recorded for an ACP startup permission choice.
pub(crate) fn acp_mode_name(choice: PermissionChoice) -> Option<&'static str> {
    crate::caps::canonical::from_choice(choice).map(crate::api::CanonicalMode::as_str)
}

/// True when `args` already specifies an explicit ACP `--mode` or bypass/skip permission flag.
pub(crate) fn has_explicit_acp_mode(args: &[String]) -> bool {
    let explicit_mode = args.iter().any(|arg| {
        let bare = arg.trim().trim_matches(['"', '\'']).trim();
        bare.eq_ignore_ascii_case("--mode")
            || bare
                .get(..7)
                .is_some_and(|head| head.eq_ignore_ascii_case("--mode="))
            || bare.eq_ignore_ascii_case(START_IN_SKIP)
    });
    explicit_mode || crate::caps::names_bypass(args).is_some()
}

/// Strips any `--mode <v>` / `--mode=<v>` argument whose canonical choice exceeds `ceiling`
/// (failing closed on unknown mode values).
fn strip_acp_mode_above(args: &mut Vec<String>, ceiling: PermissionChoice) {
    let ceiling_rank = crate::caps::rank(ceiling);
    let mut kept = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let bare = args[i].trim().trim_matches(['"', '\'']);
        if bare.eq_ignore_ascii_case("--mode") {
            let val = args.get(i + 1).map(|v| v.trim().trim_matches(['"', '\'']));
            let resolved = val
                .and_then(|v| crate::caps::canonical::from_native(AgentKind::Acp, v))
                .map_or(
                    PermissionChoice::FullAccess,
                    crate::caps::canonical::to_choice,
                );
            if crate::caps::rank(resolved) > ceiling_rank {
                i += if val.is_some() { 2 } else { 1 };
                continue;
            }
        } else if let Some(val) = bare
            .get(..7)
            .filter(|head| head.eq_ignore_ascii_case("--mode="))
            .map(|_| bare[7..].trim().trim_matches(['"', '\'']))
        {
            let resolved = crate::caps::canonical::from_native(AgentKind::Acp, val).map_or(
                PermissionChoice::FullAccess,
                crate::caps::canonical::to_choice,
            );
            if crate::caps::rank(resolved) > ceiling_rank {
                i += 1;
                continue;
            }
        }
        kept.push(args[i].clone());
        i += 1;
    }
    *args = kept;
}

/// Derives the effective `ran_mode` string from the final spawned ACP argv when explicit mode/skip
/// flags are present in the entry's args, falling back to the stored `fallback` choice.
pub(crate) fn acp_effective_ran_mode(args: &[String], fallback: Option<&str>) -> Option<String> {
    if names(args, START_IN_SKIP) {
        return Some("full-access".into());
    }
    let mut i = 0;
    while i < args.len() {
        let bare = args[i].trim().trim_matches(['"', '\'']);
        let val = if bare.eq_ignore_ascii_case("--mode") {
            args.get(i + 1).map(|v| v.trim().trim_matches(['"', '\'']))
        } else if bare
            .get(..7)
            .is_some_and(|head| head.eq_ignore_ascii_case("--mode="))
        {
            Some(bare[7..].trim().trim_matches(['"', '\'']))
        } else {
            None
        };
        if let Some(v) = val {
            return crate::caps::canonical::from_native(AgentKind::Acp, v)
                .and_then(|c| crate::caps::canonical::to_native(AgentKind::Acp, c))
                .map(String::from);
        }
        i += 1;
    }
    fallback.map(String::from)
}

/// The `ran_mode` an ACP seat records: its stored (capped) choice, which an explicit `--mode` / skip flag in the
/// spawned argv may lower but never raise, so entry arguments cannot turn on `by_mode` auto-answers above it. None
/// (`Own`, or a start that is not the owner's) stays None.
pub(crate) fn acp_capped_ran_mode(args: &[String], stored: Option<&str>) -> Option<String> {
    let rank = |m: &str| {
        crate::caps::canonical::from_native(AgentKind::Acp, m)
            .and_then(|c| crate::caps::rank(crate::caps::canonical::to_choice(c)))
    };
    let stored = stored?;
    match acp_effective_ran_mode(args, None) {
        Some(a) if rank(&a).zip(rank(stored)).is_some_and(|(a, s)| a <= s) => Some(a),
        _ => Some(stored.into()),
    }
}

/// The highest mode an ACP agent may start in: a read-only seat, the Home lock and the start's own limit `cap`.
pub(crate) fn acp_seat_cap(read_only: bool, home: bool, cap: PermissionChoice) -> PermissionChoice {
    match (read_only, home) {
        (true, _) => PermissionChoice::Ask,
        (_, true) => crate::caps::meet(PermissionChoice::AcceptEdits, cap),
        _ => cap,
    }
}

/// Applies ACP startup permission flags to `args` while enforcing `Allow Full access`,
/// and `cap` (`acp_seat_cap`), failing closed on unknown `--mode`.
pub(crate) fn apply_acp_spawn_args(
    home: &Path,
    args: &mut Vec<String>,
    extra: &[String],
    cap: PermissionChoice,
) -> Result<(), String> {
    let allow_full = crate::machines::policy::allow_full_access_unlocked(home);
    if !allow_full
        && (crate::caps::names_bypass(args).is_some()
            || crate::caps::names_widening(AgentKind::Acp, PermissionChoice::Auto, args).is_some())
    {
        return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
    }
    if !extra.is_empty() && !names(args, "--mode") && !names(args, START_IN_SKIP) {
        args.extend(extra.iter().cloned());
    }
    let cap = match allow_full {
        true => cap,
        false => crate::caps::meet(PermissionChoice::Auto, cap),
    };
    if cap != PermissionChoice::FullAccess {
        crate::caps::strip_bypass(args, cap);
        strip_acp_mode_above(args, cap);
    }
    Ok(())
}

/// Validates direct `features["agents.permission"]` writes through `QuitSettings`.
pub(crate) fn check_feature_value(value: &Value, allow_full_access: bool) -> Result<(), String> {
    if value.is_null() {
        return Ok(());
    }
    let Value::Object(map) = value else {
        return Err(format!("{FEATURE_KEY}: expected a JSON object"));
    };
    for (k, v) in map {
        let valid_key = matches!(k.as_str(), "claude" | "codex" | "acp")
            || k.strip_prefix("acp:").is_some_and(valid_acp_name);
        if !valid_key {
            return Err(format!("{FEATURE_KEY}: invalid agent key {k:?}"));
        }
        let choice: PermissionChoice = serde_json::from_value(v.clone())
            .map_err(|_| format!("{FEATURE_KEY}.{k}: invalid permission choice"))?;
        if choice == PermissionChoice::FullAccess && !allow_full_access {
            return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
        }
    }
    Ok(())
}

/// What Claude's own settings turn off (pure value defined in `nunchiro-safety::caps`).
pub(crate) use nunchiro_safety::caps::ClaudeLimits;

/// Any layer that says `disable` counts: managed, cached remote, the user's (or the account's) and the folder's. `config`
/// is the account folder; none means Claude's own default, as for the process itself. A file that cannot be read says
/// nothing, and a non-file (a FIFO in a project) is never opened.
pub(crate) fn claude_limits(config: Option<&Path>, cwd: &Path) -> ClaudeLimits {
    let config = claude_config(config);
    let mut files = vec![
        PathBuf::from("/Library/Application Support/ClaudeCode/managed-settings.json"),
        PathBuf::from("/etc/claude-code/managed-settings.json"),
        cwd.join(".claude/settings.json"),
        cwd.join(".claude/settings.local.json"),
    ];
    if let Some(config) = config {
        files.push(config.join("settings.json"));
        files.push(config.join("remote-settings.json"));
    }
    let mut limits = ClaudeLimits::default();
    for file in files {
        let Some(settings) = read_settings(&file) else {
            continue;
        };
        let says = |v: Option<&Value>| v.and_then(Value::as_str) == Some("disable");
        let permissions = settings.get("permissions");
        limits.bypass_disabled |=
            says(permissions.and_then(|p| p.get("disableBypassPermissionsMode")));
        limits.auto_disabled |= says(settings.get("disableAutoMode"))
            || says(permissions.and_then(|p| p.get("disableAutoMode")));
    }
    limits
}

/// The account folder, or Claude's own default one, as for the process itself.
fn claude_config(config: Option<&Path>) -> Option<PathBuf> {
    config.map(Path::to_path_buf).or_else(|| {
        std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")))
    })
}

/// Ticket 1018: Ultracode as Claude's own settings start a session (2.1.329: "New sessions start in ultracode because
/// ultracode is on in your settings"): the highest layer that sets the `ultracode` key, else off. Claude's order, highest
/// first: managed (and its cached remote copy), the folder's local file, the folder's, the user's (or the account's).
/// `None` when a layer that is there cannot be read: then it is not known.
pub(crate) fn claude_ultracode(config: Option<&Path>, cwd: &Path) -> Option<bool> {
    let config = claude_config(config);
    let mut files = vec![
        PathBuf::from("/Library/Application Support/ClaudeCode/managed-settings.json"),
        PathBuf::from("/etc/claude-code/managed-settings.json"),
    ];
    files.extend(config.as_ref().map(|c| c.join("remote-settings.json")));
    files.extend([
        cwd.join(".claude/settings.local.json"),
        cwd.join(".claude/settings.json"),
    ]);
    files.extend(config.map(|c| c.join("settings.json")));
    for file in files {
        if !fs::metadata(&file).is_ok_and(|m| m.is_file()) {
            continue;
        }
        if let Some(on) = read_settings(&file)?
            .get("ultracode")
            .and_then(Value::as_bool)
        {
            return Some(on);
        }
    }
    Some(false)
}

fn read_settings(file: &Path) -> Option<Value> {
    let meta = fs::metadata(file).ok()?;
    if !meta.is_file() || meta.len() > SETTINGS_MAX {
        return None;
    }
    // Followed: Claude's settings files are often links (a dotfiles folder); a disable in one must still count.
    let file = crate::store::open_regular_following(file).ok()?;
    serde_json::from_slice(&crate::store::read_capped(file, SETTINGS_MAX).ok()?).ok()
}

/// The arguments the owner's stored `choice` adds. Arguments the owner typed that already state a permission win: the
/// stored choice adds nothing to them, except the flag that keeps Bypass permissions in Claude's list.
pub(crate) fn launch_args(
    kind: AgentKind,
    choice: PermissionChoice,
    user: &[String],
    side_chat: bool,
    limits: ClaudeLimits,
) -> Vec<String> {
    match kind {
        _ if side_chat => vec![],
        AgentKind::Claude => claude_args(choice, user, limits),
        AgentKind::Codex => codex_args(choice, user),
        AgentKind::Shell | AgentKind::Acp => vec![],
    }
}

pub(crate) fn names(user: &[String], flag: &str) -> bool {
    user.iter()
        .any(|a| a == flag || a.strip_prefix(flag).is_some_and(|r| r.starts_with('=')))
}

fn claude_args(choice: PermissionChoice, user: &[String], limits: ClaudeLimits) -> Vec<String> {
    // Ask leaves the flag out: on the real CLI any session with it gets a weaker plan mode. Own adds no flag at all
    // (Q9 ja-J22-1: a damaged value reads as Own and must not widen the cycle).
    let allow =
        !limits.bypass_disabled && !matches!(choice, PermissionChoice::Ask | PermissionChoice::Own);
    let mode = |name: &str| {
        let mut args = vec!["--permission-mode".to_string(), name.to_string()];
        if allow {
            args.push(ALLOW_SKIP.into());
        }
        args
    };
    let auto = || {
        mode(if limits.auto_disabled {
            "manual"
        } else {
            "auto"
        })
    };
    if names(user, ALLOW_SKIP) || names(user, START_IN_SKIP) {
        return vec![];
    }
    if names(user, "--permission-mode") {
        return if allow {
            vec![ALLOW_SKIP.into()]
        } else {
            vec![]
        };
    }
    match choice {
        PermissionChoice::Own => vec![],
        PermissionChoice::Ask => mode("manual"),
        PermissionChoice::AcceptEdits => mode("acceptEdits"),
        PermissionChoice::Auto => auto(),
        PermissionChoice::FullAccess if limits.bypass_disabled => auto(),
        PermissionChoice::FullAccess => vec![START_IN_SKIP.into()],
    }
}

/// Look 11-17 N2: a resumed Claude starts in the mode its footer last showed (`ran`, the footer's words), not the stored
/// choice for new sessions; `None` when the user's arguments name a mode or when the mode is not one this build knows.
/// Skip permissions comes back only where Claude's settings still allow it.
pub(crate) fn claude_resume_args(
    ran: &str,
    choice: PermissionChoice,
    user: &[String],
    limits: ClaudeLimits,
) -> Option<Vec<String>> {
    if [ALLOW_SKIP, START_IN_SKIP, "--permission-mode"]
        .iter()
        .any(|flag| names(user, flag))
    {
        return None;
    }
    let mode = match ran {
        "bypass permissions" if !limits.bypass_disabled => return Some(vec![START_IN_SKIP.into()]),
        "manual" => "manual",
        "accept edits" => "acceptEdits",
        "plan" => "plan",
        "auto" if !limits.auto_disabled => "auto",
        _ => return None,
    };
    let mut args = vec!["--permission-mode".to_string(), mode.to_string()];
    // As `claude_args`: the cycle keeps Skip permissions unless the choice is Ask or Claude's settings turn it off.
    if !limits.bypass_disabled && !matches!(choice, PermissionChoice::Ask | PermissionChoice::Own) {
        args.push(ALLOW_SKIP.into());
    }
    Some(args)
}

/// The owner's own arguments already state Codex's permission (including attached short forms `-a...`, `-s...`).
fn codex_stated(user: &[String]) -> bool {
    let attached = |a: &str, short: &str| a.len() > 2 && a.starts_with(short);
    [
        "-a",
        "--ask-for-approval",
        "-s",
        "--sandbox",
        "--approve-for-me",
        CODEX_BYPASS,
    ]
    .iter()
    .any(|flag| names(user, flag))
        || user.iter().any(|a| attached(a, "-a") || attached(a, "-s"))
}

/// Look 1117 v9 N-S3-3: the footer name of the mode Claude's start arguments put it in (`claude_args`,
/// `claude_resume_args`), so the chip and the row's mark name it before Claude first draws its footer. None when they
/// name no mode (the agent's own setting, or the owner's own flags).
pub(crate) fn claude_start_mode(args: &[String]) -> Option<&'static str> {
    match args {
        [flag, ..] if flag == START_IN_SKIP => Some("bypass permissions"),
        [flag, mode, ..] if flag == "--permission-mode" => match mode.as_str() {
            "manual" => Some("manual"),
            "acceptEdits" => Some("accept edits"),
            "plan" => Some("plan"),
            "auto" => Some("auto"),
            _ => None,
        },
        _ => None,
    }
}

/// Ticket 991 (B6 chip): the mode `codex_args` starts a Codex session in, by the stored name Settings > Providers lists
/// (a stored accept-edits is Codex's ask). None when the owner's arguments state the permission: the core chose nothing.
pub(crate) fn codex_mode(choice: PermissionChoice, user: &[String]) -> Option<&'static str> {
    (!codex_stated(user)).then_some(match choice {
        PermissionChoice::Own => "own",
        PermissionChoice::Ask | PermissionChoice::AcceptEdits => "ask",
        PermissionChoice::Auto => "auto",
        PermissionChoice::FullAccess => "full-access",
    })
}

/// The choice a capped machine runs (`MachineAccess` below Full access): the stricter of its cap and that Mac's stored
/// choice. A stored `Own` or `FullAccess` is uncapped there, so the machine's cap applies.
pub(crate) fn capped_choice(access: MachineAccess, stored: PermissionChoice) -> PermissionChoice {
    use PermissionChoice::*;
    let cap = match access {
        MachineAccess::ApprovalRequired => Ask,
        MachineAccess::AutoAcceptEdits => AcceptEdits,
        MachineAccess::Auto | MachineAccess::FullAccess => Auto,
    };
    let rank = |c: PermissionChoice| match c {
        Ask => 0,
        AcceptEdits => 1,
        Auto => 2,
        Own | FullAccess => 3,
    };
    if rank(stored) < rank(cap) {
        stored
    } else {
        cap
    }
}

/// A capped machine's Codex start: besides `codex_stated`, any flag that sets the approvals or the sandbox some other
/// way. Attached short forms (`-anever`, `-sdanger-full-access`), a profile (it may carry its own policy) and a config
/// override that names a permission key at all, whatever its value: past the cap, `on-request` is no safer a value to
/// let through than `never`.
pub(crate) fn codex_capped_stated(user: &[String]) -> bool {
    let attached = |a: &str, short: &str| a.len() > 2 && a.starts_with(short);
    codex_stated(user)
        || [
            "--yolo",
            "--full-auto",
            "--profile",
            "-p",
            "--dangerously-bypass-hook-trust",
        ]
        .iter()
        .any(|flag| names(user, flag))
        || user.iter().enumerate().any(|(i, a)| match a.as_str() {
            "-c" | "--config" => user.get(i + 1).is_some_and(|kv| names_permission_key(kv)),
            a => {
                attached(a, "-a")
                    || attached(a, "-s")
                    || attached(a, "-p")
                    || a.strip_prefix("--config=")
                        .or_else(|| {
                            a.strip_prefix("-c")
                                .map(|v| v.strip_prefix('=').unwrap_or(v))
                        })
                        .is_some_and(names_permission_key)
            }
        })
}
/// A Home Codex seat's permission, whoever starts it: Codex's ask (`codex_args` for Ask and Accept edits). The reviewer
/// is set by a quoted value, so a copied `config.toml` that picks an automatic reviewer never decides.
pub(crate) fn home_codex_args() -> Vec<String> {
    [
        "-a",
        "on-request",
        "-s",
        "workspace-write",
        "-c",
        r#"approvals_reviewer="user""#,
    ]
    .map(String::from)
    .to_vec()
}
/// Takes out every argument `codex_capped_stated` reads as stating a permission, with the value of a flag that takes
/// one, so a Home Codex seat's own permission (`home_codex_args`) is the only one. A `-c` override is read as Codex
/// reads it (`names_codex_key`: dotted, quoted or escaped keys, inline tables), failing closed.
pub(crate) fn strip_codex_stated(args: &mut Vec<String>) {
    let with_value = [
        "-a",
        "--ask-for-approval",
        "-s",
        "--sandbox",
        "-p",
        "--profile",
    ];
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1);
        let skip = if matches!(a, "-c" | "--config") {
            match next {
                Some(kv) if names_permission_key(kv) => 2,
                Some(kv) => {
                    out.extend([args[i].clone(), kv.clone()]);
                    i += 2;
                    continue;
                }
                None => 1,
            }
        } else if with_value.contains(&a) {
            2
        } else if codex_capped_stated(std::slice::from_ref(&args[i])) {
            1
        } else {
            0
        };
        if skip == 0 {
            out.push(args[i].clone());
            i += 1;
        } else {
            i += skip;
        }
    }
    *args = out;
}
/// Config keys that set approvals, the sandbox or its reach, or pick a profile that may set them.
pub(crate) const CODEX_PERMISSION_KEYS: [&str; 8] = [
    "approval_policy",
    "sandbox_mode",
    "approvals_reviewer",
    "profile",
    "sandbox_workspace_write",
    "sandbox_permissions",
    "permissions",
    "default_permissions",
];
/// One `-c key=value` override names a Codex permission key (`names_codex_key`).
fn names_permission_key(kv: &str) -> bool {
    names_codex_key(kv, &CODEX_PERMISSION_KEYS)
}
/// One `-c key=value` override names one of `keys`, read as Codex reads it (as `bypass_override` in
/// sessions/launch.rs): the key alone as TOML (dotted, quoted or escaped), and the whole override as TOML (inline tables
/// and arrays of them). Fails closed: an override with no `=`, or a key that is no TOML key, may name anything.
pub(crate) fn names_codex_key(kv: &str, keys: &[&str]) -> bool {
    fn in_value(value: &toml::Value, keys: &[&str]) -> bool {
        match value {
            toml::Value::Table(t) => in_table(t, keys),
            toml::Value::Array(a) => a.iter().any(|v| in_value(v, keys)),
            _ => false,
        }
    }
    fn in_table(table: &toml::Table, keys: &[&str]) -> bool {
        table
            .iter()
            .any(|(k, v)| keys.contains(&k.as_str()) || in_value(v, keys))
    }
    let Some((key, _)) = kv.split_once('=') else {
        return true;
    };
    let Ok(named) = format!("{key} = true").parse::<toml::Table>() else {
        return true;
    };
    in_table(&named, keys) || kv.parse::<toml::Table>().is_ok_and(|t| in_table(&t, keys))
}

/// A start on a machine capped below Full access: the capped choice's arguments with Skip permissions out of Claude's
/// mode cycle, and never a skip or bypass flag. Start or approved arguments (`user`) that state a permission are
/// refused: they would decide past the cap. Shell and ACP get nothing, as their own settings decide.
pub(crate) fn capped_args(
    kind: AgentKind,
    access: MachineAccess,
    stored: PermissionChoice,
    user: &[String],
    limits: ClaudeLimits,
) -> Result<Vec<String>, String> {
    let stated = match kind {
        // `--settings` and `--setting-sources` can set `permissions.defaultMode`; an allow list pre-approves tools.
        AgentKind::Claude => [
            START_IN_SKIP,
            ALLOW_SKIP,
            "--permission-mode",
            "--permission-prompt-tool",
            "--settings",
            "--setting-sources",
            "--allowedTools",
            "--allowed-tools",
            // As claude_modes.rs's permission flags and home_lock.rs's widening flags: each can change what runs
            // without asking (a mode, prompts, agents or plugins with their own rules, MCP servers, no hooks).
            "--inherit-permission-mode",
            "--permission-prompts",
            "--agents",
            "--agent",
            "--bare",
            "--plugin-dir",
            "--plugin-url",
            "--mcp-config",
        ]
        .iter()
        .any(|flag| names(user, flag)),
        AgentKind::Codex => codex_capped_stated(user),
        AgentKind::Shell | AgentKind::Acp => return Ok(vec![]),
    };
    if stated {
        return Err(
            "this machine is capped below Full access; its start arguments set their own permission"
                .into(),
        );
    }
    let mut args = launch_args(kind, capped_choice(access, stored), user, false, limits);
    args.retain(|a| a != ALLOW_SKIP);
    Ok(args)
}

fn codex_args(choice: PermissionChoice, user: &[String]) -> Vec<String> {
    if codex_stated(user) {
        return vec![];
    }
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect();
    match choice {
        PermissionChoice::Own => vec![],
        // Codex has no accept-edits mode: the nearest lower one.
        PermissionChoice::Ask | PermissionChoice::AcceptEdits => words(&[
            "-a",
            "on-request",
            "-s",
            "workspace-write",
            "-c",
            "approvals_reviewer=user",
        ]),
        PermissionChoice::Auto => words(&["--approve-for-me"]),
        PermissionChoice::FullAccess => words(&[CODEX_BYPASS]),
    }
}

/// Codex CLI permission flags for a typed `CanonicalMode` (`StartSession.permission_mode`).
/// Keeps `start.args` empty so Nunchiro's Codex hooks and `ran_mode` stay intact.
pub(crate) fn codex_canonical_args(
    mode: crate::api::CanonicalMode,
    user: &[String],
) -> Vec<String> {
    if codex_stated(user) {
        return vec![];
    }
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect();
    match mode {
        crate::api::CanonicalMode::Plan => words(&[
            "--sandbox",
            "read-only",
            "-a",
            "on-request",
            "-c",
            "approvals_reviewer=user",
        ]),
        crate::api::CanonicalMode::Manual | crate::api::CanonicalMode::AcceptEdits => {
            codex_args(PermissionChoice::Ask, user)
        }
        crate::api::CanonicalMode::Auto => codex_args(PermissionChoice::Auto, user),
        crate::api::CanonicalMode::FullAccess => codex_args(PermissionChoice::FullAccess, user),
    }
}

/// Recorded `ran_mode` name for a Codex session launched via a typed `CanonicalMode`.
pub(crate) fn codex_canonical_mode(
    mode: crate::api::CanonicalMode,
    user: &[String],
) -> Option<&'static str> {
    (!codex_stated(user)).then_some(match mode {
        crate::api::CanonicalMode::Plan => "plan",
        crate::api::CanonicalMode::Manual | crate::api::CanonicalMode::AcceptEdits => "ask",
        crate::api::CanonicalMode::Auto => "auto",
        crate::api::CanonicalMode::FullAccess => "full-access",
    })
}

/// Claude CLI permission flags for a typed `CanonicalMode` (`StartSession.permission_mode`).
pub(crate) fn claude_canonical_args(
    mode: crate::api::CanonicalMode,
    choice: PermissionChoice,
    user: &[String],
    limits: ClaudeLimits,
) -> Vec<String> {
    match mode {
        crate::api::CanonicalMode::Plan => claude_resume_args("plan", choice, user, limits)
            .unwrap_or_else(|| claude_args(PermissionChoice::Ask, user, limits)),
        crate::api::CanonicalMode::Manual => claude_args(PermissionChoice::Ask, user, limits),
        crate::api::CanonicalMode::AcceptEdits => {
            claude_args(PermissionChoice::AcceptEdits, user, limits)
        }
        crate::api::CanonicalMode::Auto => claude_args(PermissionChoice::Auto, user, limits),
        crate::api::CanonicalMode::FullAccess => {
            claude_args(PermissionChoice::FullAccess, user, limits)
        }
    }
}

#[cfg(test)]
#[path = "agent_permission_tests.rs"]
mod acp_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Look 11-17 N2: a session set to Normal (manual) resumes in manual, not in the stored Full access.
    #[test]
    fn n2_resume_keeps_the_mode_the_session_ran_in() {
        let none = ClaudeLimits::default();
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            claude_resume_args("manual", PermissionChoice::FullAccess, &[], none),
            Some(args(&["--permission-mode", "manual", ALLOW_SKIP]))
        );
        assert_eq!(
            claude_resume_args("manual", PermissionChoice::Own, &[], none),
            Some(args(&["--permission-mode", "manual"]))
        );
        assert_eq!(
            claude_resume_args("accept edits", PermissionChoice::Ask, &[], none),
            Some(args(&["--permission-mode", "acceptEdits"]))
        );
        assert_eq!(
            claude_resume_args("bypass permissions", PermissionChoice::Ask, &[], none),
            Some(args(&[START_IN_SKIP]))
        );
        let off = ClaudeLimits {
            bypass_disabled: true,
            auto_disabled: true,
        };
        assert_eq!(
            claude_resume_args("bypass permissions", PermissionChoice::FullAccess, &[], off),
            None
        );
        assert_eq!(
            claude_resume_args("auto", PermissionChoice::FullAccess, &[], off),
            None
        );
        assert_eq!(
            claude_resume_args(
                "manual",
                PermissionChoice::FullAccess,
                &args(&["--permission-mode", "plan"]),
                none
            ),
            None
        );
    }
    const FREE: ClaudeLimits = ClaudeLimits {
        bypass_disabled: false,
        auto_disabled: false,
    };
    const NO_BYPASS: ClaudeLimits = ClaudeLimits {
        bypass_disabled: true,
        auto_disabled: false,
    };
    const NEITHER: ClaudeLimits = ClaudeLimits {
        bypass_disabled: true,
        auto_disabled: true,
    };
    fn claude(choice: PermissionChoice, limits: ClaudeLimits) -> String {
        launch_args(AgentKind::Claude, choice, &[], false, limits).join(" ")
    }
    fn codex(choice: PermissionChoice) -> String {
        launch_args(AgentKind::Codex, choice, &[], false, FREE).join(" ")
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|a| a.to_string()).collect()
    }
    fn skips(args: &[String]) -> bool {
        args.iter().any(|a| {
            [START_IN_SKIP, ALLOW_SKIP, CODEX_BYPASS]
                .iter()
                .any(|f| a.starts_with(f))
        })
    }
    fn capped(kind: AgentKind, access: MachineAccess, stored: PermissionChoice) -> String {
        let args = capped_args(kind, access, stored, &[], FREE).unwrap();
        assert!(!skips(&args), "{args:?}");
        args.join(" ")
    }
    #[test]
    fn approval_required_is_manual_for_claude_and_on_request_for_codex_without_skip() {
        use PermissionChoice::*;
        for stored in [Own, Ask, AcceptEdits, Auto, FullAccess] {
            let a = MachineAccess::ApprovalRequired;
            assert_eq!(
                capped(AgentKind::Claude, a, stored),
                "--permission-mode manual"
            );
            assert_eq!(
                capped(AgentKind::Codex, a, stored),
                "-a on-request -s workspace-write -c approvals_reviewer=user"
            );
            assert_eq!(capped(AgentKind::Shell, a, stored), "");
            assert_eq!(capped(AgentKind::Acp, a, stored), "");
        }
    }
    #[test]
    fn auto_accept_edits_and_auto_cap_without_skip_in_the_cycle() {
        use PermissionChoice::FullAccess;
        let (edits, auto) = (MachineAccess::AutoAcceptEdits, MachineAccess::Auto);
        assert_eq!(
            capped(AgentKind::Claude, edits, FullAccess),
            "--permission-mode acceptEdits"
        );
        assert_eq!(
            capped(AgentKind::Codex, edits, FullAccess),
            "-a on-request -s workspace-write -c approvals_reviewer=user"
        );
        assert_eq!(
            capped(AgentKind::Claude, auto, FullAccess),
            "--permission-mode auto"
        );
        assert_eq!(
            capped(AgentKind::Codex, auto, FullAccess),
            "--approve-for-me"
        );
        let no_auto = ClaudeLimits {
            bypass_disabled: false,
            auto_disabled: true,
        };
        let args = capped_args(AgentKind::Claude, auto, FullAccess, &[], no_auto).unwrap();
        assert_eq!(args, s(&["--permission-mode", "manual"]));
        assert_eq!(
            capped_choice(MachineAccess::FullAccess, FullAccess),
            PermissionChoice::Auto
        );
    }
    #[test]
    fn capped_machine_refuses_every_other_way_to_set_the_permission() {
        let refused = |kind, form: &[&str]| {
            let form = s(form);
            let other = s(&["--model", "x"]);
            // Start arguments, and approved arguments (which come first in `user`).
            [
                [&form[..], &other[..]].concat(),
                [&other[..], &form[..]].concat(),
            ]
            .iter()
            .all(|user| {
                capped_args(
                    kind,
                    MachineAccess::Auto,
                    PermissionChoice::FullAccess,
                    user,
                    ClaudeLimits::default(),
                )
                .is_err_and(|e| e.contains("capped below Full access"))
            })
        };
        for form in [
            &["--settings", "/tmp/s.json"][..],
            &["--settings=/tmp/s.json"],
            &["--setting-sources", "user"],
            &["--setting-sources=user,project"],
            &["--allowedTools", "Bash"],
            &["--allowedTools=Bash"],
            &["--allowed-tools", "Bash"],
            &["--allowed-tools=Bash"],
            &["--inherit-permission-mode"],
            &["--inherit-permission-mode=true"],
            &["--permission-prompts", "off"],
            &["--permission-prompts=off"],
            &["--agents", "{}"],
            &["--agents={}"],
            &["--agent", "x"],
            &["--agent=x"],
            &["--bare"],
            &["--plugin-dir", "/p"],
            &["--plugin-dir=/p"],
            &["--plugin-url", "https://x"],
            &["--plugin-url=https://x"],
            &["--mcp-config", "/m.json"],
            &["--mcp-config=/m.json"],
        ] {
            assert!(refused(AgentKind::Claude, form), "{form:?}");
        }
        for form in [
            &["--yolo"][..],
            &["--full-auto"],
            &["-anever"],
            &["-a=never"],
            &["-aon-request"],
            &["-sdanger-full-access"],
            &["-s=workspace-write"],
            &["-p", "open"],
            &["-popen"],
            &["-p=open"],
            &["--profile", "open"],
            &["--profile=open"],
            &["-c", "approval_policy=never"],
            &["-c", "approval_policy=on-request"],
            &["-c", "sandbox_mode=danger-full-access"],
            &["-c", "approvals_reviewer=agent"],
            &["--config", "approval_policy=never"],
            &["--config=sandbox_mode=danger-full-access"],
            &["-capproval_policy=never"],
            &["-c=approval_policy=never"],
            &["-c", "profiles.open.approval_policy=never"],
            &[
                "-c",
                "profiles={open={sandbox_mode=\"danger-full-access\"}}",
            ],
            &["-c", "\"approval\\u005fpolicy\"=never"],
            &["-c", "'sandbox_mode'=x"],
            &["--dangerously-bypass-hook-trust"],
            &["-c", "profile=open"],
            &["-c", "sandbox_workspace_write.writable_roots=[\"/\"]"],
            &["-c", "sandbox_workspace_write.network_access=true"],
            &["-c", "sandbox_permissions=[\"disk-full-read-access\"]"],
            &["-c", "permissions.x=1"],
            &["-c", "default_permissions=x"],
            // Arrays of inline tables.
            &["-c", "x=[{approval_policy=\"never\"}]"],
            &["-c", "x=[[{sandbox_mode=\"danger-full-access\"}]]"],
            // Fail closed: no `=`, or a key that is no TOML key.
            &["-c", "approval_policy"],
            &["-c", "model"],
            &["-c", "profiles.\"a=b\".approval_policy=never"],
            &["-c", "\"unclosed=x"],
            &["-c", "=never"],
            &["--config=a b=c"],
        ] {
            assert!(refused(AgentKind::Codex, form), "{form:?}");
        }
        // Flags that set no permission still start, capped.
        for (kind, user) in [
            (AgentKind::Claude, s(&["--model", "x", "--add-dir", "/a"])),
            (
                AgentKind::Codex,
                s(&["-m", "x", "-c", "model_reasoning_effort=high", "--search"]),
            ),
            (AgentKind::Codex, s(&["-c", "model=o3"])),
            (AgentKind::Codex, s(&["--config=model=\"a=b\""])),
        ] {
            let args = capped_args(
                kind,
                MachineAccess::Auto,
                PermissionChoice::FullAccess,
                &user,
                ClaudeLimits::default(),
            );
            assert!(args.is_ok(), "{kind:?}: {args:?}");
        }
    }
    #[test]
    fn machine_ceiling_never_widens_a_stricter_stored_choice() {
        use PermissionChoice::*;
        for access in [MachineAccess::AutoAcceptEdits, MachineAccess::Auto] {
            assert_eq!(capped_choice(access, Ask), Ask);
            assert_eq!(
                capped(AgentKind::Claude, access, Ask),
                "--permission-mode manual"
            );
        }
        assert_eq!(capped_choice(MachineAccess::Auto, AcceptEdits), AcceptEdits);
        assert_eq!(
            capped(AgentKind::Claude, MachineAccess::Auto, AcceptEdits),
            "--permission-mode acceptEdits"
        );
        assert_eq!(capped_choice(MachineAccess::Auto, Own), Auto);
        assert_eq!(capped_choice(MachineAccess::ApprovalRequired, Auto), Ask);
    }
    #[test]
    fn capped_machine_refuses_start_or_approved_arguments_that_state_a_permission() {
        use PermissionChoice::FullAccess;
        for access in [
            MachineAccess::ApprovalRequired,
            MachineAccess::AutoAcceptEdits,
            MachineAccess::Auto,
        ] {
            for user in [
                s(&[START_IN_SKIP]),
                s(&[ALLOW_SKIP]),
                s(&["--permission-mode", "bypassPermissions"]),
                s(&["--permission-mode=auto"]),
                s(&["--permission-prompt-tool", "mcp__x"]),
            ] {
                let e =
                    capped_args(AgentKind::Claude, access, FullAccess, &user, FREE).unwrap_err();
                assert!(e.contains("capped below Full access"), "{e}");
            }
            for user in [
                s(&[CODEX_BYPASS]),
                s(&["-a", "never"]),
                s(&["--sandbox=danger-full-access"]),
                s(&["--approve-for-me"]),
            ] {
                assert!(capped_args(AgentKind::Codex, access, FullAccess, &user, FREE).is_err());
            }
            // Other arguments pass and still get the cap.
            let args = capped_args(
                AgentKind::Claude,
                access,
                FullAccess,
                &s(&["--model", "x"]),
                FREE,
            )
            .unwrap();
            assert!(!skips(&args) && args[0] == "--permission-mode", "{args:?}");
        }
    }
    #[test]
    fn capped_machine_ignores_a_resume_mode_of_skip_permissions() {
        // `claude_resume_args` would give Skip for a session that last ran in it; the capped path never asks it.
        assert_eq!(
            claude_resume_args(
                "bypass permissions",
                PermissionChoice::FullAccess,
                &[],
                FREE
            ),
            Some(s(&[START_IN_SKIP]))
        );
        let args = capped_args(
            AgentKind::Claude,
            MachineAccess::Auto,
            PermissionChoice::FullAccess,
            &[],
            FREE,
        )
        .unwrap();
        assert_eq!(args, s(&["--permission-mode", "auto"]));
    }

    #[test]
    fn each_choice_maps_to_its_arguments() {
        use PermissionChoice::*;
        assert_eq!(claude(Own, FREE), "");
        assert_eq!(claude(FullAccess, FREE), START_IN_SKIP);
        assert_eq!(claude(Ask, FREE), "--permission-mode manual");
        assert_eq!(
            claude(AcceptEdits, FREE),
            format!("--permission-mode acceptEdits {ALLOW_SKIP}")
        );
        assert_eq!(
            claude(Auto, FREE),
            format!("--permission-mode auto {ALLOW_SKIP}")
        );
        assert_eq!(codex(Own), "");
        assert_eq!(codex(FullAccess), CODEX_BYPASS);
        assert_eq!(codex(Auto), "--approve-for-me");
        let ask = "-a on-request -s workspace-write -c approvals_reviewer=user";
        assert_eq!(codex(Ask), ask);
        assert_eq!(
            codex(AcceptEdits),
            ask,
            "Codex has no accept-edits: the nearest lower one"
        );
    }

    #[test]
    fn claude_settings_that_disable_bypass_downgrade_the_launch() {
        use PermissionChoice::*;
        assert_eq!(claude(FullAccess, NO_BYPASS), "--permission-mode auto");
        assert_eq!(claude(FullAccess, NEITHER), "--permission-mode manual");
        assert_eq!(claude(Auto, NEITHER), "--permission-mode manual");
        assert_eq!(claude(Ask, NO_BYPASS), "--permission-mode manual");
    }

    #[test]
    fn what_the_owner_typed_wins() {
        let args = |user: &[&str]| {
            let user: Vec<String> = user.iter().map(|s| s.to_string()).collect();
            (
                launch_args(
                    AgentKind::Claude,
                    PermissionChoice::FullAccess,
                    &user,
                    false,
                    FREE,
                ),
                launch_args(
                    AgentKind::Codex,
                    PermissionChoice::FullAccess,
                    &user,
                    false,
                    FREE,
                ),
            )
        };
        assert_eq!(args(&["--permission-mode", "plan"]).0, [ALLOW_SKIP]);
        assert_eq!(args(&["--permission-mode=plan"]).0, [ALLOW_SKIP]);
        assert!(args(&[START_IN_SKIP]).0.is_empty());
        let user = ["--permission-mode".to_string(), "plan".to_string()];
        let asked = launch_args(AgentKind::Claude, PermissionChoice::Ask, &user, false, FREE);
        assert!(asked.is_empty(), "Ask never adds the allow flag");
        let own = launch_args(AgentKind::Claude, PermissionChoice::Own, &user, false, FREE);
        assert!(own.is_empty(), "Own never adds the allow flag");
        assert!(args(&["-s", "read-only"]).1.is_empty());
        assert!(args(&["--sandbox=read-only"]).1.is_empty());
        let side = launch_args(
            AgentKind::Claude,
            PermissionChoice::FullAccess,
            &[],
            true,
            FREE,
        );
        assert!(side.is_empty(), "a side chat stays read-only");
    }

    #[test]
    fn absent_means_full_access_and_damage_means_own() {
        use PermissionChoice::*;
        assert_eq!(stored_choice(None, "claude"), FullAccess);
        assert_eq!(
            stored_choice(Some(&json!({"codex":"ask"})), "claude"),
            FullAccess
        );
        assert_eq!(stored_choice(Some(&json!({"claude":"ask"})), "claude"), Ask);
        assert_eq!(
            stored_choice(Some(&json!({"claude":"accept-edits"})), "claude"),
            AcceptEdits
        );
        assert_eq!(
            stored_choice(Some(&json!({"claude":"nonsense"})), "claude"),
            Own
        );
        assert_eq!(stored_choice(Some(&json!("full-access")), "claude"), Own);
    }

    #[test]
    fn any_layer_that_disables_counts() {
        let dir = std::env::temp_dir().join(format!("np-{}", std::process::id()));
        let (config, cwd) = (dir.join("config"), dir.join("cwd"));
        fs::create_dir_all(cwd.join(".claude")).unwrap();
        fs::create_dir_all(&config).unwrap();
        assert!(!claude_limits(Some(&config), &cwd).bypass_disabled);
        let off = json!({"permissions":{"disableBypassPermissionsMode":"disable"},"disableAutoMode":"disable"});
        fs::write(cwd.join(".claude/settings.local.json"), off.to_string()).unwrap();
        let limits = claude_limits(Some(&config), &cwd);
        assert!(limits.bypass_disabled && limits.auto_disabled);
        fs::remove_file(cwd.join(".claude/settings.local.json")).unwrap();
        fs::write(config.join("settings.json"), off.to_string()).unwrap();
        assert!(claude_limits(Some(&config), &cwd).bypass_disabled);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ultracode_is_the_highest_layer_that_sets_it() {
        // Ticket 1018 (managed files are the machine's own and are not written here).
        let dir = std::env::temp_dir().join(format!("np-uc-{}", std::process::id()));
        let (config, cwd) = (dir.join("config"), dir.join("cwd"));
        fs::create_dir_all(cwd.join(".claude")).unwrap();
        fs::create_dir_all(&config).unwrap();
        assert_eq!(claude_ultracode(Some(&config), &cwd), Some(false)); // nothing sets it: off
        fs::write(config.join("settings.json"), r#"{"ultracode":true}"#).unwrap();
        assert_eq!(claude_ultracode(Some(&config), &cwd), Some(true));
        fs::write(cwd.join(".claude/settings.json"), r#"{"model":"opus"}"#).unwrap();
        assert_eq!(claude_ultracode(Some(&config), &cwd), Some(true)); // a layer without the key says nothing
        fs::write(
            cwd.join(".claude/settings.local.json"),
            r#"{"ultracode":false}"#,
        )
        .unwrap();
        assert_eq!(claude_ultracode(Some(&config), &cwd), Some(false)); // the folder's local file wins over the user's
        fs::write(cwd.join(".claude/settings.local.json"), "{not json").unwrap();
        assert_eq!(claude_ultracode(Some(&config), &cwd), None); // a layer that cannot be read: not known
        fs::remove_dir_all(dir).unwrap();
    }
}
