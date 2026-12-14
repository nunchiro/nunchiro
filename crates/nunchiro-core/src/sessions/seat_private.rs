//! Whether a seat may reach the owner's private data through a connector or server. The same check runs at start and
//! at browser dispatch, so a private source that appears after a seat started is caught before it browses.
use super::{Launch, Session, Sessions, own_config_folders};
use crate::api::AgentKind;
use crate::extensions::mcp_detect::{self, Private};
use std::path::{Path, PathBuf};

/// What a seat's agent may load connectors and servers from: taken from its launch at start, from its record later.
pub(crate) struct SeatSources<'a> {
    kind: AgentKind,
    no_mcp: bool,
    /// An account seat's config folder (empty when that account has none).
    account_dir: Option<&'a Path>,
    /// A seat without the Home lock also gets the login shell's variables.
    unlocked: bool,
    in_home: bool,
    cwd: &'a Path,
    project: &'a Path,
    args: Vec<&'a String>,
    /// The arguments the caller gave (not the core's own), judged by `caps::names_reach_widening`.
    caller_args: Vec<String>,
    /// A recorded seat that started strict with only ordinary `--mcp-config` payloads (`Session::strict_mcp`).
    strict: bool,
    /// Resolved launch grants when available (tracks opt-in Home connectors and sealed MCPs).
    effective_grants: Option<&'a crate::api::EffectiveGrants>,
}

impl<'a> SeatSources<'a> {
    pub(crate) fn of_launch(launch: &'a Launch, in_home: bool) -> Self {
        let project = if launch.project.as_os_str().is_empty() {
            &launch.start.project
        } else {
            &launch.project
        };
        let cwd = if launch.cwd.as_os_str().is_empty() {
            project
        } else {
            &launch.cwd
        };
        Self {
            kind: launch.start.kind,
            no_mcp: launch.no_mcp,
            account_dir: launch.config.as_ref().map(|(_, dir)| dir.as_path()),
            unlocked: launch.home_mode.is_none(),
            in_home,
            cwd,
            project,
            args: launch
                .permission
                .iter()
                .chain(&launch.start.args)
                .chain(&launch.approved_args)
                .collect(),
            caller_args: launch
                .start
                .args
                .iter()
                .chain(&launch.approved_args)
                .cloned()
                .collect(),
            strict: false,
            effective_grants: launch.effective_grants.as_ref(),
        }
    }
    /// A recorded seat. Its start arguments are not kept, so its flags were judged at start only; a seat recorded as
    /// strict (`Session::strict_mcp`) skips the sources that flag turns off, as at start.
    pub(crate) fn of_meta(meta: &'a Session, home: &Path) -> Self {
        Self {
            kind: meta.kind,
            no_mcp: meta.no_mcp,
            account_dir: meta.config_dir.as_deref(),
            unlocked: meta.home_mode.is_none(),
            in_home: meta.home_lock || crate::home_lock::in_home(home, &meta.cwd),
            cwd: &meta.cwd,
            project: &meta.project,
            args: Vec::new(),
            caller_args: Vec::new(),
            strict: meta.strict_mcp,
            effective_grants: meta.effective_grants.as_ref(),
        }
    }
}

/// Whether a Claude launch starts with `--strict-mcp-config` and only ordinary `--mcp-config` payloads, recorded as
/// `Session::strict_mcp` so the dispatch re-check judges the seat as its start did.
pub(crate) fn launch_strict(launch: &Launch) -> bool {
    let seat = SeatSources::of_launch(launch, false);
    seat.kind == AgentKind::Claude
        && mcp_detect::claude_flags_private(seat.args.iter().copied()) == (true, None)
}

/// The user homes a seat's agent may read: the core's, plus each `HOME` the login shell would pass to an unlocked seat.
/// `None` when one is relative (it cannot be checked).
pub(crate) fn seat_user_homes(
    core: &Path,
    shell: Option<super::ShellPick<'_>>,
) -> Option<Vec<PathBuf>> {
    let mut homes = vec![core.to_path_buf()];
    if let Some((env, inherit, names)) = shell {
        for value in crate::user_env::picked(env, inherit, names, "HOME").filter(|v| !v.is_empty())
        {
            if Path::new(value).is_relative() {
                return None;
            }
            let home = PathBuf::from(value);
            if !homes.contains(&home) {
                homes.push(home);
            }
        }
    }
    Some(homes)
}

impl Sessions {
    fn connectors_off(&self) -> bool {
        self.settings
            .features
            .get(crate::home_lock::CONNECTORS_OFF_KEY)
            .is_some_and(|v| !v.is_null() && v != &serde_json::Value::Bool(false))
    }
    /// The user homes and config folders `seat`'s agent may read; `Err` names one that cannot be checked.
    fn seat_folders(&self, seat: &SeatSources) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
        let names = self
            .settings
            .feature::<Vec<String>>(crate::user_env::NAMES_KEY)
            .unwrap_or_default();
        let inherit = self
            .settings
            .feature(crate::user_env::INHERIT_KEY)
            .unwrap_or(true);
        // As `seat_command`: only a seat without the Home lock gets the login shell's variables.
        let shell = seat
            .unlocked
            .then_some((crate::user_env::held(), inherit, names.as_slice()));
        let core_home = self
            .mcp_user_home()
            .ok_or("the core's HOME (an empty or relative path cannot be checked)")?;
        let homes = seat_user_homes(&core_home, shell)
            .ok_or("the login shell's HOME (a relative path cannot be checked)")?;
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(dir) = seat.account_dir {
            dirs.extend((!dir.as_os_str().is_empty()).then(|| dir.to_path_buf()));
            return Ok((homes, dirs));
        }
        let core = self.mcp_core_config_var(seat.kind);
        for home in &homes {
            let found = own_config_folders(seat.kind, core.as_deref(), shell, home)
                .ok_or("the agent's config folder (a relative path cannot be checked)")?;
            for dir in found {
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
        Ok((homes, dirs))
    }
    /// A start's private source and private bool. With reach off, a bot's stored reach applies under the rule from
    /// before reach isolation: the seat is private unless it starts with no MCP server, and no source is read or named.
    pub(crate) fn start_private(&self, launch: &Launch, in_home: bool) -> (Private, bool) {
        if !self.reach_enabled() {
            let strict = launch.permission.iter().any(|a| a == "--strict-mcp-config");
            let grants_priv =
                grants_private_source(&SeatSources::of_launch(launch, in_home)).is_some();
            return (None, grants_priv || (!launch.no_mcp && !strict));
        }
        let source = self.private_source(&SeatSources::of_launch(launch, in_home));
        let private = source.is_some();
        (source, private)
    }
    /// The first private connector or server `seat` may load, or the source that could not be read; `None` when the
    /// seat reaches no private data this way.
    pub(crate) fn private_source(&self, seat: &SeatSources) -> Private {
        // A caller's flag that loads servers, plugins, agents or the owner's Chrome counts for every start, the owner's
        // too, as a restart judges it: the core does not read what most of them mount. Only the flag is named, since a
        // value can hold a token.
        if let Some(flag) = crate::caps::names_reach_widening(
            seat.kind,
            crate::caps::Reach::default(),
            &seat.caller_args,
        ) {
            let flag = flag.split('=').next().unwrap_or_default();
            return Some(format!("the start argument {flag}"));
        }
        if seat.kind == AgentKind::Shell {
            return None;
        }
        // Check resolved launch grants, argument flags, and project `.codex/config.toml` BEFORE any
        // `no_mcp` / `native_mcp == Off` short-circuit.
        if let Some(src) = grants_private_source(seat) {
            return Some(src);
        }
        let (flags_strict, flags_priv) = if seat.kind == AgentKind::Claude {
            mcp_detect::claude_flags_private(seat.args.iter().copied())
        } else {
            (false, None)
        };
        if flags_priv.is_some() {
            return flags_priv;
        }
        if seat.kind == AgentKind::Codex
            && let Some(src) = mcp_detect::codex_project_private(seat.cwd, seat.project)
        {
            return Some(src);
        }
        if seat.kind == AgentKind::Acp {
            let proved_off = seat
                .effective_grants
                .is_some_and(|eg| eg.native_mcp == crate::api::NativeMcp::Off);
            return (!proved_off)
                .then(|| "an ACP agent's own connectors and servers, which are not read".into());
        }
        if seat.no_mcp
            || seat
                .effective_grants
                .is_some_and(|eg| eg.native_mcp == crate::api::NativeMcp::Off)
        {
            return None;
        }
        self.native_private_source(seat, flags_strict)
    }
    fn native_private_source(&self, seat: &SeatSources, flags_strict: bool) -> Private {
        let locked = seat.in_home && seat.kind == AgentKind::Claude;
        if seat.in_home
            && seat.effective_grants.is_none()
            && !crate::extensions::claude_home_only_mcp_flags(&self.home).is_empty()
            && !(locked && self.connectors_off())
        {
            return Some("an own server marked home-only".into());
        }
        let (homes, dirs) = match self.seat_folders(seat) {
            Ok(found) => found,
            Err(e) => return Some(e),
        };
        let cfgs: Vec<Option<&Path>> = if dirs.is_empty() {
            vec![None]
        } else {
            dirs.iter().map(|d| Some(d.as_path())).collect()
        };
        let each = |check: &dyn Fn(&Path, Option<&Path>) -> Private| {
            homes
                .iter()
                .find_map(|home| cfgs.iter().find_map(|cfg| check(home, *cfg)))
        };
        let own = || {
            let project =
                std::fs::canonicalize(seat.project).unwrap_or_else(|_| seat.project.to_path_buf());
            crate::extensions::own_server_names_for(&self.home, &project)
                .into_iter()
                .find(|name| mcp_detect::name_is_private(name))
                .map(|name| format!("the own server \"{name}\""))
        };
        if seat.kind == AgentKind::Codex {
            return own().or_else(|| {
                each(&|home, cfg| mcp_detect::codex_private(home, cfg, seat.cwd, seat.project))
            });
        }
        let strict = flags_strict || seat.strict;
        if locked && self.connectors_off() {
            return None;
        }
        if let Some(found) = own().filter(|_| !locked) {
            return Some(found);
        }
        if strict {
            return None;
        }
        let enabled = (!locked).then(|| {
            crate::extensions::enabled(self.settings.feature(crate::extensions::ENABLED_KEY))
        });
        each(&|home, cfg| {
            mcp_detect::claude_private(
                &self.home,
                home,
                cfg,
                seat.cwd,
                seat.project,
                enabled.as_deref(),
            )
        })
    }
}

fn grants_private_source(seat: &SeatSources) -> Private {
    let eg = seat.effective_grants?;
    if eg.home_connectors {
        return Some("Home cloud connectors".into());
    }
    if seat.in_home && !eg.mcp_servers.is_empty() {
        return Some("an own server marked home-only".into());
    }
    eg.mcp_servers
        .iter()
        .find(|name| mcp_detect::name_is_private(name))
        .map(|name| format!("the own server \"{name}\""))
}
