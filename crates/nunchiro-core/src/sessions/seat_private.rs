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
        }
    }
    /// A recorded seat. Its start arguments are not kept, so its `--mcp-config` values were judged at start only, and a
    /// `--strict-mcp-config` seat is judged on every source here (fail closed).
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
        }
    }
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
    /// The first private connector or server `seat` may load, or the source that could not be read; `None` when the
    /// seat reaches no private data this way.
    pub(crate) fn private_source(&self, seat: &SeatSources) -> Private {
        match seat.kind {
            _ if seat.no_mcp => return None,
            AgentKind::Shell => return None,
            AgentKind::Acp => {
                return Some(
                    "an ACP agent's own connectors and servers, which are not read".into(),
                );
            }
            AgentKind::Claude | AgentKind::Codex => {}
        }
        // Home-only own servers reach Home seats alone (`extensions::sealed_for` skips them elsewhere).
        if seat.in_home && !crate::extensions::claude_home_only_mcp_flags(&self.home).is_empty() {
            let connectors_off = self
                .settings
                .features
                .get(crate::home_lock::CONNECTORS_OFF_KEY)
                .is_some_and(|v| !v.is_null() && v != &serde_json::Value::Bool(false));
            if !(seat.kind == AgentKind::Claude && connectors_off) {
                return Some("an own server marked home-only".into());
            }
        }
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
        let Some(homes) = seat_user_homes(&self.mcp_user_home(), shell) else {
            return Some("the login shell's HOME (a relative path cannot be checked)".into());
        };
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(dir) = seat.account_dir {
            dirs.extend((!dir.as_os_str().is_empty()).then(|| dir.to_path_buf()));
        } else {
            let core = self.mcp_core_config_var(seat.kind);
            for home in &homes {
                let Some(found) = own_config_folders(seat.kind, core.as_deref(), shell, home)
                else {
                    return Some(
                        "the agent's config folder (a relative path cannot be checked)".into(),
                    );
                };
                dirs.extend(
                    found
                        .into_iter()
                        .filter(|d| !dirs.contains(d))
                        .collect::<Vec<_>>(),
                );
            }
        }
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
        let locked = seat.in_home && seat.kind == AgentKind::Claude;
        let own = || {
            let project =
                std::fs::canonicalize(seat.project).unwrap_or_else(|_| seat.project.to_path_buf());
            crate::extensions::own_server_names_for(&self.home, &project)
                .into_iter()
                .find(|name| mcp_detect::name_is_private(name))
                .map(|name| format!("the own server \"{name}\""))
        };
        match seat.kind {
            AgentKind::Claude => {
                let (strict, flags) = mcp_detect::claude_flags_private(seat.args.iter().copied());
                if flags.is_some() {
                    return flags;
                }
                if locked {
                    let connectors_off = self
                        .settings
                        .features
                        .get(crate::home_lock::CONNECTORS_OFF_KEY)
                        .is_some_and(|v| !v.is_null() && v != &serde_json::Value::Bool(false));
                    if connectors_off {
                        return None;
                    }
                } else if let Some(found) = own() {
                    return Some(found);
                }
                if strict {
                    return None;
                }
                let enabled = (!locked).then(|| {
                    crate::extensions::enabled(
                        self.settings.feature(crate::extensions::ENABLED_KEY),
                    )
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
            _ => own().or_else(|| {
                each(&|home, cfg| mcp_detect::codex_private(home, cfg, seat.cwd, seat.project))
            }),
        }
    }
}
