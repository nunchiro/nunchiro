//! SET-2 PR 2C: Owner-only remote Settings forwarding (`Request::MachineSettings`).
//!
//! Fail-closed allow-list validated BEFORE SSH on origin AND re-validated on destination.
//! Uses a dedicated `Request::MachineSettings` variant so pre-SET-2 cores fail closed with
//! `unsupported_version:` and existing `Request::Remote` (`nunchiro --machine`) stays untouched.
use super::{ChannelState, RefusalCode, channel, known, valid_alias};
use crate::{
    api::{LifetimePatch, MachineReq, PermissionReq, Reply, Request, Response},
    library::role_skills::line_outside,
    plugins::{self, Action as PluginAction, Asker},
    sessions::Sessions,
};
use std::{
    ops::ControlFlow,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

type Registry = Mutex<Sessions>;

/// Exact closed set of `QuitSettings.patch.features` keys permitted on a remote machine.
/// Zero prefix wildcards (`env.*`, local window keys, and unknown keys are refused).
const ALLOWED_FEATURE_KEYS: &[&str] = &[
    "accounts.default.claude",
    "accounts.default.codex",
    "agents.custom_models",
    "git.auto_pull",
    "git.branch_prefix",
    "orchestration.enabled",
    "orchestration.create_override",
];

/// Validate a `LifetimePatch` exhaustively. Returns `Ok(true)` if any field is set (a write),
/// `Ok(false)` if the patch is completely empty (a read), or `Err(...)` if any field/key is local-only.
pub(crate) fn check_quit_patch(patch: &LifetimePatch) -> Result<bool, String> {
    let LifetimePatch {
        lifetime,
        start_at_login,
        disable_hook_injection,
        keep_history,
        mask_history,
        auto_clean_worktrees,
        keep_awake,
        script_widgets,
        orchestration,
        usage_allow_link,
        worktrees_dir,
        features,
        extensions_confirmed,
        expected,
    } = patch;

    if start_at_login.is_some() {
        return Err("start_at_login is local to this Mac and cannot be changed remotely".into());
    }
    if keep_history.is_some() || mask_history.is_some() {
        return Err("terminal history settings are local-only".into());
    }
    if script_widgets.is_some() {
        return Err("script_widgets is local-only and cannot be changed remotely".into());
    }
    if extensions_confirmed.is_some() {
        return Err("enabling extensions that can run commands is local-only".into());
    }
    if usage_allow_link.is_some() {
        return Err("usage_allow_link is a local folder grant and cannot run remotely".into());
    }
    let written = features.iter().flat_map(|map| map.keys());
    for key in written.chain(expected.iter().flat_map(|map| map.keys())) {
        if !ALLOWED_FEATURE_KEYS.contains(&key.as_str()) {
            return Err(format!(
                "setting key {key:?} is local-only or not allowed on a remote machine"
            ));
        }
    }

    let is_write = lifetime.is_some()
        || disable_hook_injection.is_some()
        || auto_clean_worktrees.is_some()
        || keep_awake.is_some()
        || orchestration.is_some()
        || worktrees_dir.is_some()
        || features.as_ref().is_some_and(|m| !m.is_empty());
    Ok(is_write)
}

/// Validate `inner` against the strict closed allow-list for the 4 scoped Settings pages
/// (General, Providers, Git, Skills & hooks). Returns `Ok(is_write)` or `Err(msg)`.
pub(crate) fn validate_inner(inner: &Request) -> Result<bool, String> {
    match inner {
        // General / Git / Providers / Skills & hooks core settings read or exact-key write
        Request::QuitSettings { patch } => check_quit_patch(patch),

        // Minimal read-only views for the 4 scoped pages (no Snapshot, usage, update, or grant ops)
        Request::AccountList
        | Request::AccountCheck { .. }
        | Request::AcpAgents
        | Request::Permission(PermissionReq::AgentPermissionGet)
        | Request::PrLive { .. }
        | Request::GitProviders {
            login: None,
            logout: None,
        }
        | Request::ExtensionsList
        | Request::ExtensionsItemFiles { .. }
        | Request::ExtensionsItemRead { .. }
        | Request::Machine(MachineReq::RoleSkillsSeen) => Ok(false),

        Request::Plugin { action } => match action {
            PluginAction::List | PluginAction::Catalog => Ok(false),
            PluginAction::Set { .. } | PluginAction::Setting { .. } => Ok(true),
            _ => Err("plugin install, remove, and run are local-only".into()),
        },

        // Scoped safe writes (Git live PR toggle; AgentPermissionSet is grant-like and stays local-only)
        Request::PrLiveSet { .. } | Request::PrFront { .. } => Ok(true),

        // Everything else (sign-ins, grants, installers, sessions, tasks, machine edits, nested remote/settings)
        _ => Err("operation is local-only and cannot run through machine settings".into()),
    }
}

/// Destination-side unwrap when `Request::MachineSettings { machine: "", inner }` arrives over SSH relay.
/// Re-validates the allow-list and runs plugin `check_request` before local owner execution.
pub(crate) fn unwrap_destination(
    home: &Path,
    owner: bool,
    mut inner: Request,
) -> Result<Request, String> {
    if !owner {
        return Err("operation not granted".into());
    }
    let _is_write = validate_inner(&inner)?;
    plugins::check_request(home, Asker::Owner, "", &mut inner, true)?;
    Ok(inner)
}

/// The socket's side of the envelope: sent to a named machine, answered here, or unwrapped for the owner's dispatch.
/// What the roles carry is for the window of the user's other Mac: this socket never asks another Mac for it, and
/// `roles` answers only the relay of that Mac.
pub(crate) fn at_socket(
    registry: &Registry,
    home: &Path,
    owner: bool,
    roles: impl FnOnce() -> Response,
    machine: String,
    inner: Request,
    stopping: &AtomicBool,
) -> ControlFlow<Response, Request> {
    let seen = matches!(inner, Request::Machine(MachineReq::RoleSkillsSeen));
    if !owner || (seen && !machine.is_empty()) {
        return ControlFlow::Break(Err("operation not granted".into()));
    }
    if !machine.is_empty() {
        return ControlFlow::Break(dispatch(registry, home, owner, machine, inner, stopping));
    }
    match unwrap_destination(home, owner, inner) {
        Err(why) => ControlFlow::Break(Err(why)),
        Ok(_) if seen => ControlFlow::Break(roles()),
        Ok(inner) => ControlFlow::Continue(inner),
    }
}

/// Origin-side owner dispatch wired from BOTH `server.rs` (owner socket) AND `http/mod.rs` (Mac window).
/// Validates owner authority, allow-list, plugin checks, and channel version compatibility BEFORE SSH.
pub(crate) fn dispatch(
    registry: &Registry,
    home: &Path,
    owner: bool,
    machine: String,
    mut inner: Request,
    stopping: &AtomicBool,
) -> Response {
    if !owner {
        return Err("operation not granted".into());
    }
    if stopping.load(Ordering::SeqCst) {
        return Err("core is stopping".into());
    }
    valid_alias(&machine)?;
    let is_write = validate_inner(&inner)?;
    let seen = matches!(inner, Request::Machine(MachineReq::RoleSkillsSeen));
    plugins::check_request(home, Asker::Owner, "", &mut inner, true)?;
    let wire = Request::Machine(MachineReq::MachineSettings {
        machine: String::new(),
        inner: Box::new(inner),
    });
    super::read_only::check_read_only_send(home, &machine, &wire)?;

    let master = {
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        if sessions.remote.forgetting.contains(&machine) {
            return Err(RefusalCode::Offline.format("machine is being removed"));
        }
        if is_write && sessions.remote.updating_access.contains(&machine) {
            return Err(super::read_only::updating_access_refusal(&machine));
        }
        let aliases = sessions.remote_aliases(known(home)?);
        if !aliases.iter().any(|a| a == &machine) {
            return Err(
                RefusalCode::Offline.format(&format!("machine alias {machine:?} is not paired"))
            );
        }
        let slot = match sessions.remote.channels.get(&machine) {
            Some(c) if c.state == ChannelState::VersionMismatch => {
                if is_write {
                    let msg = c
                        .error
                        .clone()
                        .unwrap_or_else(|| "remote machine version does not match".into());
                    return Err(RefusalCode::UnsupportedVersion.format(&format!(
                        "{machine} has a version mismatch; settings are read-only until updated ({msg})"
                    )));
                }
                None
            }
            Some(c) if c.state == ChannelState::Up => Some(c.slot),
            _ => None,
        };
        if is_write {
            *sessions
                .remote
                .in_flight_mutations
                .entry(machine.clone())
                .or_default() += 1;
        }
        slot
    };

    struct OnDrop<F: FnOnce()>(Option<F>);
    impl<F: FnOnce()> Drop for OnDrop<F> {
        fn drop(&mut self) {
            if let Some(f) = self.0.take() {
                f();
            }
        }
    }
    let _in_flight = OnDrop(is_write.then(|| {
        let alias = machine.clone();
        move || {
            if let Ok(mut s) = registry.lock()
                && let Some(count) = s.remote.in_flight_mutations.get_mut(&alias)
            {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    s.remote.in_flight_mutations.remove(&alias);
                }
            }
        }
    }));

    let master_path = master.and_then(|slot| channel::control_path(home, slot).ok());
    let unread = || format!("the answer of {machine} cannot be read");
    let reply = super::send(home, &machine, wire, master_path.as_deref()).map_err(|e| {
        let e = map_dispatch_error(&machine, e);
        // SSH, the login shell and the core there write their own words, also with a path in them. The code stays.
        let hide = seen && line_outside(e.clone()).is_empty();
        match RefusalCode::parse(&e) {
            _ if !hide => e,
            Some(RefusalCode::UnsupportedVersion) => {
                map_dispatch_error(&machine, "version mismatch".into())
            }
            Some(code) => code.format(&unread()),
            None => unread(),
        }
    })?;
    if seen && !matches!(reply, Reply::RoleSkillsSeen { .. }) {
        return Err(unread());
    }
    Ok(reply)
}

pub(super) fn map_dispatch_error(machine: &str, e: String) -> String {
    if RefusalCode::parse(&e).is_some() {
        e
    } else if e.contains("machine_settings")
        || e.contains("unknown variant")
        || e.contains("version mismatch")
    {
        RefusalCode::UnsupportedVersion.format(&format!(
            "{machine} runs an older Nunchiro that does not support remote settings. Update Nunchiro there."
        ))
    } else {
        crate::api::refusal::classify_remote_error(machine, &e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{AgentKind, ApprovalReq, Lifetime, MachineReq, PermissionReq, SessionReq};
    use std::{collections::BTreeMap, path::PathBuf};

    #[test]
    fn allow_list_accepts_scoped_reads_and_exact_writes() {
        // Reads
        assert!(
            !validate_inner(&Request::QuitSettings {
                patch: LifetimePatch::default()
            })
            .unwrap()
        );
        assert!(!validate_inner(&Request::AccountList).unwrap());
        assert!(!validate_inner(&Request::AcpAgents).unwrap());
        assert!(!validate_inner(&Request::Permission(PermissionReq::AgentPermissionGet)).unwrap());
        assert!(!validate_inner(&Request::PrLive { url: None }).unwrap());
        assert!(
            !validate_inner(&Request::GitProviders {
                login: None,
                logout: None
            })
            .unwrap()
        );
        assert!(!validate_inner(&Request::ExtensionsList).unwrap());
        assert!(
            !validate_inner(&Request::Plugin {
                action: PluginAction::List
            })
            .unwrap()
        );
        assert!(
            !validate_inner(&Request::Plugin {
                action: PluginAction::Catalog
            })
            .unwrap()
        );
        assert!(
            validate_inner(&Request::CodexResetRead {
                account: "own".into()
            })
            .is_err()
        );

        // Allowed writes (exact §2.1 closed set)
        let mut features = BTreeMap::new();
        features.insert("git.auto_pull".into(), serde_json::json!(true));
        features.insert("accounts.default.claude".into(), serde_json::json!("work"));
        features.insert("agents.custom_models".into(), serde_json::json!({}));
        features.insert("orchestration.enabled".into(), serde_json::json!(true));
        assert!(
            validate_inner(&Request::QuitSettings {
                patch: LifetimePatch {
                    keep_awake: Some(true),
                    auto_clean_worktrees: Some(true),
                    disable_hook_injection: Some(false),
                    lifetime: Some(Lifetime::KeepRunning),
                    features: Some(features),
                    ..Default::default()
                }
            })
            .unwrap()
        );
        assert!(
            validate_inner(&Request::PrLiveSet {
                on: Some(true),
                offered: Some(true)
            })
            .unwrap()
        );
        assert!(
            validate_inner(&Request::Plugin {
                action: PluginAction::Set {
                    id: "demo".into(),
                    on: true
                }
            })
            .unwrap()
        );
    }

    #[test]
    fn allow_list_refuses_local_only_fields_signins_grants_installers_and_nesting() {
        // Local-only and grant-like LifetimePatch fields
        for patch in [
            LifetimePatch {
                start_at_login: Some(true),
                ..Default::default()
            },
            LifetimePatch {
                keep_history: Some(false),
                ..Default::default()
            },
            LifetimePatch {
                mask_history: Some(true),
                ..Default::default()
            },
            LifetimePatch {
                script_widgets: Some(true),
                ..Default::default()
            },
            LifetimePatch {
                extensions_confirmed: Some(vec!["custom:ext".into()]),
                ..Default::default()
            },
            LifetimePatch {
                usage_allow_link: Some(PathBuf::from("/tmp")),
                ..Default::default()
            },
        ] {
            assert!(
                validate_inner(&Request::QuitSettings { patch }).is_err(),
                "local-only or grant-like LifetimePatch must be refused"
            );
        }

        // Non-allow-listed feature keys (no wildcards, no extensions.enabled, no env.*, no editor.app)
        for bad_key in [
            "env.FOO",
            "extensions.enabled",
            "editor.app",
            "pr.strip_agent_credits",
            "accounts.default.other",
            "git.secret",
            "settings.scope.project",
        ] {
            let mut features = BTreeMap::new();
            features.insert(bad_key.into(), serde_json::json!(true));
            assert!(
                validate_inner(&Request::QuitSettings {
                    patch: LifetimePatch {
                        features: Some(features),
                        ..Default::default()
                    }
                })
                .is_err(),
                "feature key {bad_key} must be refused"
            );
        }

        // Sign-ins, grants, installers, broad reads, mutations, nesting
        let refused: Vec<Request> = vec![
            serde_json::from_str(
                r#"{"op":"agent_permission_set","agent":"claude","choice":"full-access"}"#,
            )
            .unwrap(),
            Request::Session(SessionReq::Snapshot),
            Request::FirstRun,
            Request::Widget(crate::api::WidgetReq::WidgetList),
            Request::AgentModels,
            Request::AgentUpdateState,
            Request::Approval(ApprovalReq::AgentCommandStatus {
                agent: AgentKind::Claude,
            }),
            serde_json::from_str(r#"{"op":"account_usage"}"#).unwrap(),
            Request::AccountAdd {
                agent: crate::accounts::Agent::Claude,
                label: "x".into(),
            },
            Request::AccountRename {
                agent: crate::accounts::Agent::Claude,
                id: "1".into(),
                label: "y".into(),
            },
            Request::GitProviders {
                login: Some(crate::git_providers::Id::Github),
                logout: None,
            },
            Request::Plugin {
                action: PluginAction::Install { id: "x".into() },
            },
            Request::Plugin {
                action: PluginAction::Remove { id: "x".into() },
            },
            Request::CodexResetUse {
                account: None,
                reason: "test".into(),
            },
            Request::Approval(ApprovalReq::AgentCommandGrant {
                agent: AgentKind::Claude,
                hash: "abc".into(),
            }),
            Request::AgentUpdateStart {
                tool: crate::agent_update::Tool::Claude,
            },
            Request::Permission(PermissionReq::PermissionAnswers {
                project: PathBuf::from("/tmp/p"),
                on: true,
            }),
            serde_json::from_value(serde_json::json!({
                "op": "machine_meta_set",
                "target": { "kind": "this_mac" },
            }))
            .unwrap(),
            Request::Machine(MachineReq::Remote {
                machine: "mbp".into(),
                user: None,
                request: Box::new(Request::AccountList),
            }),
            Request::Machine(MachineReq::MachineSettings {
                machine: "mbp".into(),
                inner: Box::new(Request::AccountList),
            }),
            Request::Stop,
            Request::Exit,
        ];
        for req in refused {
            assert!(validate_inner(&req).is_err(), "must refuse {req:?}");
        }
    }
    #[test]
    fn unwrap_destination_rechecks_owner_and_allow_list() {
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-ms-unwrap-{}",
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // Owner + allow-listed read and write succeed
        assert!(matches!(
            unwrap_destination(
                &dir,
                true,
                Request::QuitSettings {
                    patch: LifetimePatch::default()
                }
            ),
            Ok(Request::QuitSettings { .. })
        ));
        assert!(matches!(
            unwrap_destination(
                &dir,
                true,
                Request::QuitSettings {
                    patch: LifetimePatch {
                        keep_awake: Some(true),
                        ..Default::default()
                    }
                }
            ),
            Ok(Request::QuitSettings { .. })
        ));

        // Non-owner refused even for allow-listed read
        assert_eq!(
            unwrap_destination(&dir, false, Request::AccountList).unwrap_err(),
            "operation not granted"
        );

        // Disallowed, grant-like, and nested ops refused on destination
        for bad in [
            Request::Stop,
            Request::Session(SessionReq::Snapshot),
            serde_json::from_str(
                r#"{"op":"agent_permission_set","agent":"claude","choice":"full-access"}"#,
            )
            .unwrap(),
            Request::QuitSettings {
                patch: LifetimePatch {
                    script_widgets: Some(true),
                    ..Default::default()
                },
            },
            Request::Machine(MachineReq::MachineSettings {
                machine: String::new(),
                inner: Box::new(Request::AccountList),
            }),
            Request::Machine(MachineReq::Remote {
                machine: "mbp".into(),
                user: None,
                request: Box::new(Request::AccountList),
            }),
        ] {
            assert!(
                unwrap_destination(&dir, true, bad).is_err(),
                "destination must refuse disallowed inner"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dispatch_refuses_non_owner_and_version_mismatch_before_ssh() {
        let dir =
            std::env::temp_dir().join(format!("nunchiro-ms-{}", crate::store::new_id().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "machines": { "mbp": { "host": "mbp.local" } }
            }))
            .unwrap(),
        )
        .unwrap();
        let mut s = Sessions::open(&dir).unwrap();
        s.remote.channels.insert(
            "mbp".into(),
            crate::machines::Channel {
                state: ChannelState::VersionMismatch,
                since_ms: 0,
                local_protocol: 2,
                remote_protocol: Some(1),
                remote_version: Some("0.1.1".into()),
                latency_ms: None,
                error: Some("version mismatch".into()),
                ..crate::machines::Channel::new(0)
            },
        );
        let reg = Mutex::new(s);
        let stopping = AtomicBool::new(false);
        // Non-owner refused immediately
        let err = dispatch(
            &reg,
            &dir,
            false,
            "mbp".into(),
            Request::AccountList,
            &stopping,
        )
        .unwrap_err();
        assert_eq!(err, "operation not granted");

        // VersionMismatch write refused before SSH with unsupported_version:
        let err = dispatch(
            &reg,
            &dir,
            true,
            "mbp".into(),
            Request::QuitSettings {
                patch: LifetimePatch {
                    keep_awake: Some(true),
                    ..Default::default()
                },
            },
            &stopping,
        )
        .unwrap_err();
        assert_eq!(
            RefusalCode::parse(&err),
            Some(RefusalCode::UnsupportedVersion)
        );

        // Unpaired alias refused with offline:
        let err = dispatch(
            &reg,
            &dir,
            true,
            "ghost".into(),
            Request::AccountList,
            &stopping,
        )
        .unwrap_err();
        assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::Offline));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wire_downgrade_on_machine_settings_fails_closed() {
        #[derive(serde::Deserialize)]
        #[serde(tag = "op", rename_all = "snake_case")]
        enum LegacyRequest {
            AccountList,
        }
        let wire = serde_json::to_string(&Request::Machine(MachineReq::MachineSettings {
            machine: String::new(),
            inner: Box::new(Request::AccountList),
        }))
        .unwrap();
        let err = serde_json::from_str::<LegacyRequest>(&wire)
            .err()
            .expect("older core must reject Request::MachineSettings")
            .to_string();
        assert!(err.contains("machine_settings"));
    }
}
