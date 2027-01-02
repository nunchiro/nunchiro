//! Launch environment, permission flags and folder grants.
use super::{
    ALLOW_SKIP, AgentKind, BTreeMap, Path, PathBuf, PermissionChoice, START_IN_SKIP, Settings,
};

pub(super) fn codex_source_home_for(account_dir: Option<&Path>) -> Option<PathBuf> {
    #[cfg(test)]
    if account_dir.is_none()
        && let Some(test_home) =
            crate::agent_permission::CODEX_HOME_IN_TEST.with_borrow(Clone::clone)
    {
        return Some(test_home);
    }
    crate::accounts::config_home(AgentKind::Codex, account_dir)
}

/// Resolves whether a non-Home Codex restart requires a per-seat isolated `CODEX_HOME`
/// (`no_mcp` or live `effective_grants.native_mcp == Off`).
pub(super) fn codex_restart_needs_isolation(
    home: &Path,
    settings: &Settings,
    project: &Path,
    no_mcp: bool,
    effective_bot: Option<&str>,
    parent_grants: Option<&crate::api::EffectiveGrants>,
) -> Result<bool, String> {
    if no_mcp {
        return Ok(true);
    }
    let legacy_off = settings
        .features
        .get(crate::home_lock::CONNECTORS_OFF_KEY)
        .is_some_and(|v| !v.is_null() && v != &serde_json::Value::Bool(false));
    let (bot_private, bot_grants) = match effective_bot {
        Some(bid) => {
            let reach = crate::team::reach::load(home, bid)?;
            let grants = crate::team::grants::load(home, bid)?.unwrap_or_default();
            (reach.map(|r| r.private), grants)
        }
        None => (None, Default::default()),
    };
    let input = nunchiro_safety::grants::LaunchGrantsInput {
        kind: AgentKind::Codex,
        home_lock: false,
        is_bot: effective_bot.is_some(),
        bot_private,
        bot_mcp: bot_grants.mcp,
        bot_native_mcp: bot_grants.native_mcp,
        bot_home_connectors: bot_grants.home_connectors,
        sealed_servers: Vec::new(),
        project_servers: crate::extensions::own_server_names_for(home, project),
        session_preset_servers: Vec::new(),
        skills: Vec::new(),
        legacy_home_connectors_off: legacy_off,
        request_no_mcp: false,
        explicit_no_mcp: false,
        acp_variant: String::new(),
        acp_isolation_proved: false,
        parent_grants: parent_grants.cloned(),
    };
    let resolved =
        nunchiro_safety::grants::resolve_launch_grants(&input).map_err(|e| e.to_string())?;
    Ok(resolved.effective.native_mcp == crate::api::NativeMcp::Off)
}

/// Ticket 595: what `agent start --env` may set, as an allow list (ticket 573's deny list missed any name nobody thought
/// of, such as `SSL_CERT_FILE` or `PERL5OPT`). The 11-14 survey found no guide, skill, spec or loop script passing any
/// name; the list is the task context a lead hands a worker (`TASK_*`, `LANE_*`) and the log, colour, CI and locale
/// names a test run reads. A secret word is refused even inside those prefixes. cmux takes any name; this does not.
pub(crate) fn check_start_env(env: &BTreeMap<String, String>) -> Result<(), String> {
    const ALLOW: &[&str] = &[
        "RUST_LOG",
        "RUST_BACKTRACE",
        "NO_COLOR",
        "FORCE_COLOR",
        "CI",
        "TZ",
        "LANG",
        "LC_ALL",
    ];
    const ALLOW_PREFIX: &[&str] = &["TASK_", "LANE_", "CLAUDE_CODE_EXPERIMENTAL_"];
    if env.len() > 64 {
        return Err("at most 64 --env values".into());
    }
    for (key, value) in env {
        let upper = key.to_ascii_uppercase();
        let well_formed = key.len() <= 128
            && key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !well_formed || value.len() > 4096 || value.contains('\0') {
            return Err(format!("--env {key}: invalid name or value"));
        }
        if ["TOKEN", "SECRET", "KEY", "PASSWORD", "CREDENTIAL", "AUTH"]
            .iter()
            .any(|word| upper.contains(word))
            || crate::start_secrets::is_secret(key)
        {
            return Err(format!("--env {key}: secrets are not passed this way"));
        }
        if !ALLOW.contains(&upper.as_str()) && !ALLOW_PREFIX.iter().any(|p| upper.starts_with(p)) {
            return Err(format!(
                "--env {key}: not on the allow list (TASK_*, LANE_*, CLAUDE_CODE_EXPERIMENTAL_*, RUST_LOG, RUST_BACKTRACE, NO_COLOR, FORCE_COLOR, CI, TZ, LANG, LC_ALL); pass task context as a TASK_ name, or ask the owner to add the name (docs/cli.md)"
            ));
        }
    }
    Ok(())
}
/// Ticket 362: launch args that put Claude in Skip permissions or in reach of it. `--settings` counts: such a file can set
/// `permissions.defaultMode`.
pub(super) fn reaches_skip(args: &[String]) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        a.starts_with(ALLOW_SKIP)
            || a.starts_with(START_IN_SKIP)
            || a == "--settings"
            || a.starts_with("--settings=")
            || a == "--permission-mode=bypassPermissions"
            || a == "--permission-mode" && args.get(i + 1).is_some_and(|m| m == "bypassPermissions")
    })
}
/// Main's refusal of a Codex or ACP seat in Home, kept for a start whose Seatbelt check fails. The reason goes to the
/// core's log only.
pub(super) fn home_refusal(why: String) -> String {
    eprintln!("Home seat not started, its Seatbelt check failed: {why}");
    crate::sandbox::daily::HOME_REFUSAL.into()
}
/// A Home Codex seat runs at Accept edits or lower, so the arguments that ask Codex to approve for the person (Auto)
/// go too: `--approve-for-me` and an `approvals_reviewer` override other than `user`.
pub(super) fn strip_codex_auto_args(args: &mut Vec<String>) {
    let auto = |kv: &str| {
        kv.split_once('=').is_some_and(|(k, v)| {
            k.trim() == "approvals_reviewer" && v.trim().trim_matches(['"', '\'']) != "user"
        })
    };
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).map(String::as_str);
        let inline = a.strip_prefix("--config=").or_else(|| {
            a.strip_prefix("-c")
                .map(|v| v.strip_prefix('=').unwrap_or(v))
        });
        if a == "--approve-for-me" || inline.is_some_and(auto) {
            i += 1;
        } else if matches!(a, "-c" | "--config") && next.is_some_and(auto) {
            i += 2;
        } else {
            out.push(args[i].clone());
            i += 1;
        }
    }
    *args = out;
}
/// Strips every Codex bypass/full-access argument spelling matching `reaches_codex_bypass`
/// so a Home Codex seat never disables approvals or its sandbox via stored, approved, or typed flags.
pub(super) fn strip_codex_bypass_args(args: &mut Vec<String>) {
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).map(String::as_str);
        match a {
            "--dangerously-bypass-approvals-and-sandbox"
            | "--yolo"
            | "--full-auto"
            | "--ask-for-approval=never"
            | "-a=never"
            | "-anever"
            | "--sandbox=danger-full-access"
            | "-s=danger-full-access"
            | "-sdanger-full-access" => {
                i += 1;
            }
            "-a" | "--ask-for-approval" if next == Some("never") => {
                i += 2;
            }
            "-s" | "--sandbox" if next == Some("danger-full-access") => {
                i += 2;
            }
            "-p" | "--profile" => {
                i += if next.is_some() { 2 } else { 1 };
            }
            other
                if other.starts_with("--profile=")
                    || (other.starts_with("-p") && other.len() > 2) =>
            {
                i += 1;
            }
            "-c" | "--config"
                if next.is_some_and(|v| bypass_override(v) || is_codex_profile_override(v)) =>
            {
                i += 2;
            }
            other
                if other
                    .strip_prefix("--config=")
                    .or_else(|| {
                        other
                            .strip_prefix("-c")
                            .map(|v| v.strip_prefix('=').unwrap_or(v))
                    })
                    .is_some_and(|v| bypass_override(v) || is_codex_profile_override(v)) =>
            {
                i += 1;
            }
            _ => {
                out.push(args[i].clone());
                i += 1;
            }
        }
    }
    *args = out;
}
/// Ticket 362: the Codex half of `reaches_skip`: launch args that turn off its approvals or its sandbox.
pub(super) fn reaches_codex_bypass(args: &[String]) -> bool {
    let next = |i: usize| args.get(i + 1).map(String::as_str);
    args.iter().enumerate().any(|(i, a)| match a.as_str() {
        "--dangerously-bypass-approvals-and-sandbox"
        | "--yolo"
        | "--full-auto"
        | "--ask-for-approval=never"
        | "-a=never"
        | "-anever"
        | "--sandbox=danger-full-access"
        | "-s=danger-full-access"
        | "-sdanger-full-access" => true,
        "-a" | "--ask-for-approval" => next(i) == Some("never"),
        "-s" | "--sandbox" => next(i) == Some("danger-full-access"),
        // Q9 tt-J5-1: `-c approval_policy=never` and `-c sandbox_mode=danger-full-access` (also `--config`, `=` or
        // attached, a quoted key or value, a profile's key) set the same through Codex's config overrides.
        "-c" | "--config" => next(i).is_some_and(bypass_override),
        a => a
            .strip_prefix("--config=")
            .or_else(|| {
                a.strip_prefix("-c")
                    .map(|v| v.strip_prefix('=').unwrap_or(v))
            }) // `-c=k=v` as `-a=never`
            .is_some_and(bypass_override),
    })
}
/// One `-c key=value` override that turns off Codex's approvals or its sandbox. The value is read as Codex reads it: a
/// TOML value (escapes, an inline table such as `profiles={x={approval_policy="never"}}`), else the bare text.
fn bypass_override(kv: &str) -> bool {
    // The whole override as one TOML line decodes a quoted or escaped key (`"approval\u005fpolicy"="never"`) and dotted
    // keys; a bare value (`never`) does not parse as TOML and is read below.
    if kv
        .parse::<toml::Table>()
        .is_ok_and(|doc| doc.iter().any(|(k, v)| bypasses(k, v)))
    {
        return true;
    }
    let Some((key, value)) = kv.split_once('=') else {
        return false;
    };
    // A key that is no TOML key fails closed: `split_once` may have cut inside a quoted key
    // (`profiles."a=b".approval_policy=never`), which Codex reads whole.
    if format!("{key} = true").parse::<toml::Table>().is_err() {
        return true;
    }
    let value = value.trim();
    let value = format!("v = {value}")
        .parse::<toml::Table>()
        .ok()
        .and_then(|mut t| t.remove("v"))
        .unwrap_or_else(|| toml::Value::String(value.into()));
    let key = key.rsplit('.').next().unwrap_or_default();
    bypasses(key.trim().trim_matches(['"', '\'']), &value)
}
fn is_codex_profile_override(kv: &str) -> bool {
    if kv
        .parse::<toml::Table>()
        .is_ok_and(|doc| doc.contains_key("profile"))
    {
        return true;
    }
    kv.split_once('=').is_some_and(|(key, _)| {
        let key = key.trim().trim_matches(['"', '\'']);
        key == "profile" || key.starts_with("profile.")
    })
}
fn bypasses(key: &str, value: &toml::Value) -> bool {
    match value {
        toml::Value::String(v) => matches!(
            (key, v.as_str()),
            ("approval_policy", "never") | ("sandbox_mode", "danger-full-access")
        ),
        toml::Value::Table(table) => table.iter().any(|(k, v)| bypasses(k, v)),
        _ => false,
    }
}

/// Loads active granted folders from one or more real session ids plus fallback metadata folders,
/// excluding any folders marked removed in the grant store.
pub(super) fn load_granted_folders(
    home: &Path,
    session_ids: &[String],
    meta_folders: &[PathBuf],
) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    let mut granted = Vec::new();
    for sid in session_ids {
        let g = crate::folder_grant::load(home, sid);
        for r in g.removed {
            if !removed.contains(&r) {
                removed.push(r);
            }
        }
        for p in g.granted {
            if !granted.contains(&p) {
                granted.push(p);
            }
        }
    }
    for p in meta_folders {
        if !granted.contains(p) {
            granted.push(p.clone());
        }
    }
    granted.retain(|p| !removed.contains(p));
    granted
}

/// Persists inherited granted folders under the new run's session id so later restarts and core
/// reattaches continue to include them in the Seatbelt profile.
pub(super) fn persist_daily_grants(home: &Path, id: &str, granted: &[PathBuf]) {
    if granted.is_empty() {
        return;
    }
    let mut store = crate::folder_grant::load(home, id);
    let mut changed = false;
    for folder in granted {
        if !store.granted.contains(folder) {
            store.granted.push(folder.clone());
            changed = true;
        }
    }
    store.removed.retain(|r| !store.granted.contains(r));
    if changed && let Err(e) = crate::folder_grant::save(home, id, &store) {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Settings,
            format_args!("session {id}: failed to persist daily grants: {e}"),
        );
    }
}

/// `args` without the words that set the permission of `kind`.
pub(super) fn without_mode_words(kind: AgentKind, args: &[String]) -> Vec<String> {
    if kind != AgentKind::Codex {
        return super::claude_modes::without_permission_flags(args);
    }
    let mut left = args.to_vec();
    crate::agent_permission::strip_codex_stated(&mut left);
    left
}

/// Whether `word` makes the agent go on in an earlier conversation. A value that only looks like one counts too.
pub(super) fn continues_word(kind: AgentKind, word: &str) -> bool {
    let name = word.split('=').next().unwrap_or_default();
    let long = [
        "--continue",
        "--resume",
        "--fork-session",
        "--from-pr",
        "--session-id",
    ];
    match kind {
        AgentKind::Codex => matches!(word, "resume" | "fork"),
        // The short ones also stand together with others (`-pc`) or with their value (`-rID`).
        AgentKind::Claude => {
            let short = word.starts_with('-') && !word.starts_with("--");
            long.contains(&name) || short && word.contains(['c', 'r'])
        }
        _ => false,
    }
}

/// `args` up to a prompt behind `--`. Codex never takes `--` as a value; Claude may, right behind an option: then all of
/// them.
pub(super) fn before_prompt(kind: AgentKind, args: &[String]) -> &[String] {
    let ends = |a: &String| kind == AgentKind::Codex || !a.starts_with('-') || a == "--verbose";
    match args.iter().position(|a| a == "--") {
        Some(at) if args[..at].last().is_none_or(ends) => &args[..at],
        _ => args,
    }
}

/// True when `args` carry permission-widening flags above `Auto` (matching `machines::admission::mode_from_start`).
pub(super) fn widens_above_auto(kind: AgentKind, args: &[String]) -> bool {
    widens_above(kind, PermissionChoice::Auto, args).is_some()
}

/// The first of `args` that widens the permission above `cap`, while still permitting explicit read-only Codex
/// `--sandbox read-only` / `-s read-only` flags.
pub(super) fn widens_above(
    kind: AgentKind,
    cap: PermissionChoice,
    args: &[String],
) -> Option<String> {
    if kind == AgentKind::Codex && crate::caps::codex_sandbox_stays_read_only(args) {
        let mut stripped = Vec::with_capacity(args.len());
        let mut i = 0;
        while i < args.len() {
            let low = args[i].trim().to_ascii_lowercase();
            let next_ro = args
                .get(i + 1)
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("read-only"));
            if (low == "--sandbox" || low == "-s") && next_ro {
                i += 2;
                continue;
            }
            if low == "--sandbox=read-only" || low == "-s=read-only" || low == "-sread-only" {
                i += 1;
                continue;
            }
            stripped.push(args[i].clone());
            i += 1;
        }
        return crate::caps::names_widening(kind, cap, &stripped);
    }
    crate::caps::names_widening(kind, cap, args)
}

pub(super) fn check_picks(start: &super::StartSession) -> Result<(), String> {
    // v1a-10: a model or effort is one argv value after `--model`/`-m`; it can never read as a flag.
    if [&start.model, &start.effort]
        .into_iter()
        .flatten()
        .any(|v| {
            v.is_empty()
                || v.len() > 100
                || v.starts_with('-')
                || v.chars().any(|c| c.is_whitespace() || c.is_control())
        })
    {
        return Err("invalid model or effort".into());
    }
    Ok(())
}
