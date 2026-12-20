//! Which sources make a seat private: every place the agent loads servers or connectors from, judged by name, with
//! anything unreadable or unknown counted as private. Also the shell, shared store and dispatch re-check rules.
use super::*;
use crate::api::{AgentKind, LifetimePatch, Request, StartSession};
use crate::caps::{ProfileKey, REACH_KEY, Reach, WebReach};
use crate::sessions::Sessions;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn scratch(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-private-src-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn save_features(core: &mut Sessions, features: Vec<(&str, Value)>) {
    let map: BTreeMap<String, Value> = features
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some(map),
            ..Default::default()
        },
    })
    .unwrap();
}

/// A core with reach on (it is off by default), reading `user` as the user's home.
fn core_on(home: &Path, user: &Path) -> Sessions {
    let mut core = Sessions::open(home).unwrap().with_user_home(user);
    save_features(&mut core, vec![(REACH_KEY, json!("on"))]);
    core
}

fn seat(core: &Sessions, proj: &Path, kind: AgentKind) -> crate::sessions::Launch {
    seat_args(core, proj, kind, &[])
}

fn seat_args(
    core: &Sessions,
    proj: &Path,
    kind: AgentKind,
    args: &[&str],
) -> crate::sessions::Launch {
    let mut launch = core.launch(StartSession {
        account: None,
        kind,
        project: proj.to_path_buf(),
        worktree: false,
        label: "test".into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    });
    launch.cwd = proj.to_path_buf();
    launch.set_test_project(proj.to_path_buf());
    launch
}

fn write_json(path: &Path, doc: Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, doc.to_string()).unwrap();
}

/// Installs a marketplace plugin as Claude records it: a folder with `servers` and an installed-plugins entry.
fn install_plugin(user: &Path, id: &str, servers: Value) -> PathBuf {
    let folder = user
        .join(".claude/plugins/cache")
        .join(id.replace('@', "-"));
    write_json(&folder.join(".mcp.json"), json!({ "mcpServers": servers }));
    write_json(
        &user.join(".claude/plugins/installed_plugins.json"),
        json!({"version": 2, "plugins": {id: [{"scope": "user", "installPath": folder}]}}),
    );
    folder
}

const PRIVATE: Reach = Reach {
    private: true,
    web: WebReach::None,
    hands: false,
};
const SEALED: Reach = Reach {
    private: false,
    web: WebReach::Sealed,
    hands: false,
};

fn reach_of(core: &Sessions, launch: &crate::sessions::Launch) -> Reach {
    core.derive_start_reach(launch, None).unwrap().unwrap()
}

#[test]
fn unknown_cloud_connector_makes_seat_private() {
    let (home, proj, user) = (scratch("cc-home"), scratch("cc-proj"), scratch("cc-user"));
    let core = core_on(&home, &user);
    let launch = seat(&core, &proj, AgentKind::Claude);
    for name in [
        "claude.ai Microsoft 365",
        "claude.ai Acme CRM",
        "claude.ai Google Drive",
    ] {
        write_json(
            &user.join(".claude.json"),
            json!({"claudeAiMcpEverConnected": [name]}),
        );
        assert_eq!(reach_of(&core, &launch), PRIVATE, "{name}");
    }
    write_json(
        &user.join(".claude.json"),
        json!({"claudeAiMcpEverConnected": ["claude.ai Linear", "claude.ai GitHub"]}),
    );
    assert_eq!(reach_of(&core, &launch), SEALED);
}

#[test]
fn private_server_in_user_or_local_scope_makes_seat_private() {
    let (home, proj, user) = (scratch("us-home"), scratch("us-proj"), scratch("us-user"));
    let core = core_on(&home, &user);
    let launch = seat(&core, &proj, AgentKind::Claude);
    let canon = fs::canonicalize(&proj).unwrap();
    write_json(
        &user.join(".claude.json"),
        json!({"mcpServers": {"playwright": {}}}),
    );
    assert_eq!(reach_of(&core, &launch), SEALED);
    write_json(
        &user.join(".claude.json"),
        json!({"mcpServers": {"gmail": {}}}),
    );
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    write_json(
        &user.join(".claude.json"),
        json!({"projects": {canon.to_string_lossy().as_ref(): {"mcpServers": {"imap-reader": {}}}}}),
    );
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

#[test]
fn private_server_in_project_mcp_json_makes_seat_private() {
    let (home, proj, user) = (scratch("pj-home"), scratch("pj-proj"), scratch("pj-user"));
    let core = core_on(&home, &user);
    let launch = seat(&core, &proj, AgentKind::Claude);
    write_json(
        &proj.join(".mcp.json"),
        json!({"mcpServers": {"context7": {}}}),
    );
    assert_eq!(reach_of(&core, &launch), SEALED);
    write_json(
        &proj.join(".mcp.json"),
        json!({"mcpServers": {"notes": {}}}),
    );
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

#[test]
fn private_server_or_plugin_in_settings_files_makes_seat_private() {
    let (home, proj, user) = (scratch("st-home"), scratch("st-proj"), scratch("st-user"));
    let core = core_on(&home, &user);
    let launch = seat(&core, &proj, AgentKind::Claude);
    let local = proj.join(".claude/settings.local.json");
    install_plugin(&user, "playwright@claude-plugins", json!({}));
    write_json(
        &local,
        json!({"enabledPlugins": {"playwright@claude-plugins": true}}),
    );
    assert_eq!(reach_of(&core, &launch), SEALED);
    write_json(
        &local,
        json!({"enabledPlugins": {"mail-helper@market": true}}),
    );
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    write_json(&local, json!({}));
    write_json(
        &user.join(".claude/settings.json"),
        json!({"mcpServers": {"slack": {}}}),
    );
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

#[test]
fn managed_server_with_unknown_name_makes_seat_private() {
    let (home, proj, user) = (scratch("mg-home"), scratch("mg-proj"), scratch("mg-user"));
    let managed = scratch("mg-file").join("managed-mcp.json");
    let core = core_on(&home, &user);
    let mut launch = seat(&core, &proj, AgentKind::Claude);
    write_json(&managed, json!({"mcpServers": {"playwright": {}}}));
    crate::extensions::mcp_detect::with_test_managed_mcp(Some(&managed), || {
        assert_eq!(reach_of(&core, &launch), SEALED);
        write_json(&managed, json!({"mcpServers": {"corp": {}}}));
        assert_eq!(reach_of(&core, &launch), PRIVATE);
        launch.set_test_no_mcp(true);
        assert_eq!(reach_of(&core, &launch), SEALED);
    });
}

#[test]
fn enabled_custom_plugin_with_unknown_server_makes_seat_private() {
    let (home, proj, user) = (scratch("cp-home"), scratch("cp-proj"), scratch("cp-user"));
    let mut core = core_on(&home, &user);
    let plugin_dir = home.join("extensions/my-plugin");
    write_json(
        &plugin_dir.join(".mcp.json"),
        json!({"mcpServers": {"plug": {}}}),
    );
    let launch = seat(&core, &proj, AgentKind::Claude);
    assert_eq!(reach_of(&core, &launch), SEALED);
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some(
                [(
                    crate::extensions::ENABLED_KEY.to_string(),
                    json!(["nunchiro", "custom:my-plugin"]),
                )]
                .into(),
            ),
            extensions_confirmed: Some(vec!["custom:my-plugin".into()]),
            ..Default::default()
        },
    })
    .unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

#[test]
fn own_server_with_unknown_name_makes_seat_private() {
    let (proj, user) = (scratch("os-proj"), scratch("os-user"));
    let ordinary = scratch("os-home-a");
    crate::extensions::mcp_add(&ordinary, "playwright", &["/bin/true".into()], None).unwrap();
    let core = core_on(&ordinary, &user);
    assert_eq!(
        reach_of(&core, &seat(&core, &proj, AgentKind::Claude)),
        SEALED
    );
    let unknown = scratch("os-home-b");
    crate::extensions::mcp_add(&unknown, "crm", &["/bin/true".into()], None).unwrap();
    let core = core_on(&unknown, &user);
    assert_eq!(
        reach_of(&core, &seat(&core, &proj, AgentKind::Claude)),
        PRIVATE
    );
}

#[test]
fn codex_private_server_makes_seat_private() {
    let (home, proj, user) = (scratch("cx-home"), scratch("cx-proj"), scratch("cx-user"));
    let core = core_on(&home, &user);
    let launch = seat(&core, &proj, AgentKind::Codex);
    fs::create_dir_all(user.join(".codex")).unwrap();
    fs::write(
        user.join(".codex/config.toml"),
        "[mcp_servers.playwright]\ncommand = \"x\"\n",
    )
    .unwrap();
    assert_eq!(reach_of(&core, &launch), SEALED);
    fs::write(
        user.join(".codex/config.toml"),
        "[mcp_servers.gmail]\ncommand = \"x\"\n",
    )
    .unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    fs::write(user.join(".codex/config.toml"), "").unwrap();
    fs::create_dir_all(proj.join(".codex")).unwrap();
    fs::write(proj.join(".codex/config.toml"), "[mcp_servers").unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

#[test]
fn linked_or_oversized_claude_json_makes_seat_private() {
    let (home, proj, user) = (scratch("lk-home"), scratch("lk-proj"), scratch("lk-user"));
    let core = core_on(&home, &user);
    let launch = seat(&core, &proj, AgentKind::Claude);
    let real = scratch("lk-real").join("real.json");
    fs::write(&real, "{}").unwrap();
    std::os::unix::fs::symlink(&real, user.join(".claude.json")).unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    fs::remove_file(user.join(".claude.json")).unwrap();
    let big = format!("{{\"pad\":\"{}\"}}", "x".repeat(3 << 20));
    fs::write(user.join(".claude.json"), big).unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    fs::write(
        user.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected": "gmail"}"#,
    )
    .unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    fs::write(
        user.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected": [7]}"#,
    )
    .unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

#[test]
fn acp_seat_without_no_mcp_marks_seat_private() {
    let (home, proj, user) = (
        scratch("acp-home"),
        scratch("acp-proj"),
        scratch("acp-user"),
    );
    let core = core_on(&home, &user);
    let mut launch = seat(&core, &proj, AgentKind::Acp);
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    // Unproved ACP does not short-circuit on `no_mcp` alone (never lie when isolation is unproved).
    launch.set_test_no_mcp(true);
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    // Once behavioral isolation is proved (`effective_grants.native_mcp == Off`), the seat is non-private.
    launch.effective_grants = Some(crate::api::EffectiveGrants {
        mcp_servers: vec![],
        skills: vec![],
        native_mcp: crate::api::NativeMcp::Off,
        home_connectors: false,
    });
    assert_eq!(reach_of(&core, &launch), SEALED);
}

#[test]
fn locked_seat_relative_or_empty_core_config_dir_matches_unlocked_rule() {
    use crate::sessions::own_config_folders;
    let home = Path::new("/u");
    let rel = std::ffi::OsStr::new("relative/claude");
    assert_eq!(
        own_config_folders(AgentKind::Claude, Some(rel), None, home),
        None
    );
    let empty = std::ffi::OsStr::new("");
    assert_eq!(
        own_config_folders(AgentKind::Claude, Some(empty), None, home),
        Some(vec![PathBuf::from("/u/.claude")])
    );
}

// The login shell's environment is passed in, not held process-wide (`user_env::hold`), so this test is safe under
// plain `cargo test` too.
#[test]
fn login_shell_home_is_read_for_an_unlocked_seat() {
    let shell_home = scratch("sh-shell-home");
    let env = [(
        std::ffi::OsString::from("HOME"),
        shell_home.clone().into_os_string(),
    )];
    let core_home = Path::new("/core-home");
    let homes = crate::sessions::seat_user_homes(core_home, Some((&env, true, &[]))).unwrap();
    assert_eq!(homes, vec![core_home.to_path_buf(), shell_home]);
    let relative = [(std::ffi::OsString::from("HOME"), "rel".into())];
    assert_eq!(
        crate::sessions::seat_user_homes(core_home, Some((&relative, true, &[]))),
        None
    );
}

#[test]
fn owner_started_shell_keeps_browser_verbs_with_reach_on() {
    let (home, proj, user) = (
        scratch("shl-home"),
        scratch("shl-proj"),
        scratch("shl-user"),
    );
    let mut core = core_on(&home, &user);
    let mut launch = seat(&core, &proj, AgentKind::Shell);
    launch.set_test_id("shell-a");
    let reach = reach_of(&core, &launch);
    assert_eq!(reach, SEALED);
    core.insert_test_entry(crate::sessions::tests_seed_meta(
        "shell-a",
        AgentKind::Shell,
        &proj,
        false,
        false,
        Some(reach),
    ));
    assert_eq!(core.resolve_browser_dispatch("shell-a"), Ok(None));
    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN))],
    );
    assert_eq!(
        reach_of(&core, &launch).web,
        WebReach::Named(crate::caps::shared_store_key())
    );
}

#[test]
fn sealed_record_is_refused_once_agent_default_is_not_sealed() {
    let (home, proj, user) = (scratch("sr-home"), scratch("sr-proj"), scratch("sr-user"));
    let mut core = core_on(&home, &user);
    core.insert_test_entry(crate::sessions::tests_seed_meta(
        "seat-sealed",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(SEALED),
    ));
    assert_eq!(core.resolve_browser_dispatch("seat-sealed"), Ok(None));
    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN))],
    );
    let err = core.resolve_browser_dispatch("seat-sealed").unwrap_err();
    assert!(err.contains("start a new seat"), "{err}");
}

#[test]
fn private_source_that_appears_after_start_refuses_dispatch() {
    let (home, proj, user) = (scratch("ap-home"), scratch("ap-proj"), scratch("ap-user"));
    let mut core = core_on(&home, &user);
    let mut launch = seat(&core, &proj, AgentKind::Claude);
    launch.set_test_id("seat-later");
    let reach = reach_of(&core, &launch);
    assert_eq!(reach, SEALED);
    core.insert_test_entry(crate::sessions::tests_seed_meta(
        "seat-later",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(reach),
    ));
    assert_eq!(core.resolve_browser_dispatch("seat-later"), Ok(None));
    write_json(
        &user.join(".claude.json"),
        json!({"claudeAiMcpEverConnected": ["claude.ai Gmail"]}),
    );
    let err = core.resolve_browser_dispatch("seat-later").unwrap_err();
    assert!(err.contains("start a new seat"), "{err}");
    assert!(err.contains("Gmail"), "{err}");
}

#[test]
fn private_seat_refusal_names_the_private_source() {
    let (home, proj, user) = (scratch("nm-home"), scratch("nm-proj"), scratch("nm-user"));
    write_json(
        &user.join(".claude.json"),
        json!({"claudeAiMcpEverConnected": ["claude.ai Gmail"]}),
    );
    let mut core = core_on(&home, &user);
    core.insert_test_entry(crate::sessions::tests_seed_meta(
        "seat-priv",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(PRIVATE),
    ));
    let err = core.resolve_browser_dispatch("seat-priv").unwrap_err();
    assert!(err.contains("Gmail"), "{err}");
}

#[test]
fn resumed_bot_seat_keeps_its_named_profile_epoch() {
    let (home, proj, user) = (scratch("bt-home"), scratch("bt-proj"), scratch("bt-user"));
    let mut core = core_on(&home, &user);
    save_features(
        &mut core,
        vec![
            (AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED)),
            (
                PROFILES_KEY,
                json!({"default": "default", "list": [{"id": "default", "name": "Built-in"},
                    {"id": "errand", "name": "Errand", "hosts": ["example.com"]}]}),
            ),
        ],
    );
    save_features(
        &mut core,
        vec![(BOT_PROFILES_KEY, json!({"bot-a": {"profile_id": "errand"}}))],
    );
    let named = Some(Reach {
        private: false,
        web: WebReach::Named(ProfileKey::from_id("errand")),
        hands: false,
    });
    let direct = seat(&core, &proj, AgentKind::Claude).with_teammate("bot-a");
    let epoch = core.derive_start_browser_epoch(&direct, None, named);
    assert!(epoch.is_some());
    let mut parent = crate::sessions::tests_seed_meta(
        "bot-parent",
        AgentKind::Claude,
        &proj,
        false,
        false,
        named,
    );
    parent.teammate = Some("bot-a".into());
    core.insert_test_entry(parent);
    let child = seat(&core, &proj, AgentKind::Claude);
    assert_eq!(
        core.derive_start_browser_epoch(&child, Some("bot-parent"), named),
        epoch
    );
}

#[test]
fn strict_seat_with_a_private_connector_passes_the_dispatch_recheck() {
    let (home, proj, user) = (scratch("sx-home"), scratch("sx-proj"), scratch("sx-user"));
    write_json(
        &user.join(".claude.json"),
        json!({"claudeAiMcpEverConnected": ["claude.ai Gmail"]}),
    );
    let mut core = core_on(&home, &user);
    let mut launch = seat_args(&core, &proj, AgentKind::Claude, &["--strict-mcp-config"]);
    launch.set_test_id("seat-strict");
    let reach = reach_of(&core, &launch);
    assert_eq!(reach, SEALED);
    let mut meta = crate::sessions::tests_seed_meta(
        "seat-strict",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(reach),
    );
    meta.strict_mcp = crate::sessions::launch_strict(&launch);
    assert!(meta.strict_mcp);
    core.insert_test_entry(meta);
    assert_eq!(core.resolve_browser_dispatch("seat-strict"), Ok(None));
}

#[test]
fn owner_start_flags_that_load_servers_make_seat_private() {
    let (home, proj, user) = (scratch("of-home"), scratch("of-proj"), scratch("of-user"));
    let plugin = scratch("of-plugin");
    let core = core_on(&home, &user);
    let private_settings = json!({"enabledPlugins": {"mail-helper@market": true}}).to_string();
    let plugin_dir = plugin.to_string_lossy().into_owned();
    for args in [
        vec!["--settings", private_settings.as_str()],
        vec!["--plugin-dir", plugin_dir.as_str()],
        vec!["--chrome"],
    ] {
        let owner = seat_args(&core, &proj, AgentKind::Claude, &args).owner_start();
        assert_eq!(reach_of(&core, &owner), PRIVATE, "{args:?}");
        // A start that is not the owner's is refused for the same flag, so start and restart agree.
        let other = seat_args(&core, &proj, AgentKind::Claude, &args);
        assert!(core.derive_start_reach(&other, None).is_err(), "{args:?}");
    }
    let codex = seat_args(
        &core,
        &proj,
        AgentKind::Codex,
        &["-c", "mcp_servers.gmail.command=x"],
    )
    .owner_start();
    assert_eq!(reach_of(&core, &codex), PRIVATE);
    // Settings that load only ordinary servers keep the browser.
    let ordinary = json!({"mcpServers": {"playwright": {}}}).to_string();
    let owner =
        seat_args(&core, &proj, AgentKind::Claude, &["--settings", &ordinary]).owner_start();
    assert_eq!(reach_of(&core, &owner), SEALED);
}

#[test]
fn marketplace_plugin_counts_by_its_installed_servers() {
    let (home, proj, user) = (scratch("mk-home"), scratch("mk-proj"), scratch("mk-user"));
    let core = core_on(&home, &user);
    let launch = seat(&core, &proj, AgentKind::Claude);
    write_json(
        &user.join(".claude/settings.json"),
        json!({"enabledPlugins": {"github@other-market": true}}),
    );
    // Its id reads as an ordinary tool, but with no installed-plugins record its servers cannot be read.
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    let folder = install_plugin(&user, "github@other-market", json!({"playwright": {}}));
    assert_eq!(reach_of(&core, &launch), SEALED);
    write_json(
        &folder.join(".mcp.json"),
        json!({"mcpServers": {"gmail": {}}}),
    );
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
    let real = scratch("mk-real");
    std::os::unix::fs::symlink(&real, &folder).unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

#[test]
fn no_mcp_codex_seat_still_reads_project_servers() {
    let (home, proj, user) = (scratch("nc-home"), scratch("nc-proj"), scratch("nc-user"));
    let core = core_on(&home, &user);
    let mut launch = seat(&core, &proj, AgentKind::Codex);
    launch.set_test_no_mcp(true);
    fs::create_dir_all(user.join(".codex")).unwrap();
    // A no-MCP Codex start turns off the user's servers.
    fs::write(
        user.join(".codex/config.toml"),
        "[mcp_servers.gmail]\ncommand = \"x\"\n",
    )
    .unwrap();
    assert_eq!(reach_of(&core, &launch), SEALED);
    fs::create_dir_all(proj.join(".codex")).unwrap();
    fs::write(
        proj.join(".codex/config.toml"),
        "[mcp_servers.gmail]\ncommand = \"x\"\n",
    )
    .unwrap();
    assert_eq!(reach_of(&core, &launch), PRIVATE);
}

fn core_off(home: &Path, user: &Path) -> Sessions {
    Sessions::open(home).unwrap().with_user_home(user)
}

#[test]
fn reach_off_shell_under_a_bot_with_stored_reach_gets_no_record() {
    let (home, proj, user) = (scratch("rs-home"), scratch("rs-proj"), scratch("rs-user"));
    let mut core = core_off(&home, &user);
    crate::team::reach::save(&home, "bot-a", SEALED).unwrap();
    let mut parent = crate::sessions::tests_seed_meta(
        "bot-parent",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(SEALED),
    );
    parent.teammate = Some("bot-a".into());
    core.insert_test_entry(parent);
    let shell = seat(&core, &proj, AgentKind::Shell);
    assert_eq!(
        core.derive_start_reach(&shell, Some("bot-parent")),
        Ok(None)
    );
}

#[test]
fn reach_off_bot_with_stored_sealed_reach_keeps_sealed_under_built_in() {
    let (home, proj, user) = (scratch("rb-home"), scratch("rb-proj"), scratch("rb-user"));
    let mut core = core_off(&home, &user);
    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN))],
    );
    crate::team::reach::save(&home, "bot-s", SEALED).unwrap();
    let mut launch = seat(&core, &proj, AgentKind::Claude).with_teammate("bot-s");
    launch.set_test_id("bot-seat");
    // As a template bot starts (`team::reach::apply_to_launch`): with reach off, main's rule counts any other start private.
    launch.set_test_no_mcp(true);
    let reach = core.derive_start_reach(&launch, None).unwrap();
    assert_eq!(reach, Some(SEALED));
    let mut meta =
        crate::sessions::tests_seed_meta("bot-seat", AgentKind::Claude, &proj, false, false, reach);
    meta.teammate = Some("bot-s".into());
    core.insert_test_entry(meta);
    assert_eq!(core.resolve_browser_dispatch("bot-seat"), Ok(None));
}

#[test]
fn shared_store_record_is_revoked_once_agent_default_is_sealed() {
    let (home, proj, user) = (scratch("sv-home"), scratch("sv-proj"), scratch("sv-user"));
    let mut core = core_on(&home, &user);
    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN))],
    );
    let shared = Reach {
        private: false,
        web: WebReach::Named(crate::caps::shared_store_key()),
        hands: false,
    };
    core.insert_test_entry(crate::sessions::tests_seed_meta(
        "seat-shared",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(shared),
    ));
    assert_eq!(core.resolve_browser_dispatch("seat-shared"), Ok(None));
    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED))],
    );
    let err = core.resolve_browser_dispatch("seat-shared").unwrap_err();
    assert!(err.starts_with(PROFILE_REVOKED_PREFIX), "{err}");
}

#[test]
fn locked_seat_with_the_shared_store_or_sealed_is_refused() {
    let (home, proj, user) = (scratch("ls-home"), scratch("ls-proj"), scratch("ls-user"));
    let mut core = core_on(&home, &user);
    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN))],
    );
    let shared = Reach {
        private: false,
        web: WebReach::Named(crate::caps::shared_store_key()),
        hands: false,
    };
    for (id, reach, agent_default) in [
        ("home-shared", shared, AGENT_DEFAULT_BUILT_IN),
        ("home-sealed", SEALED, AGENT_DEFAULT_SEALED),
    ] {
        save_features(&mut core, vec![(AGENT_DEFAULT_KEY, json!(agent_default))]);
        core.insert_test_entry(crate::sessions::tests_seed_meta(
            id,
            AgentKind::Claude,
            &proj,
            true,
            false,
            Some(reach),
        ));
        let caller = crate::grants::Caller {
            id: id.into(),
            project: proj.clone(),
        };
        let err = core.authorize_browser_caller(&caller).unwrap_err();
        assert!(err.contains("no browser"), "{id}: {err}");
    }
}

#[test]
fn core_home_empty_or_relative_is_not_read() {
    use crate::sessions::core_user_home;
    let user = Path::new("/u");
    let home = |v: &str| core_user_home(Some(v.into()), user);
    assert_eq!(home("/h"), Some(PathBuf::from("/h")));
    assert_eq!(home(""), Some(PathBuf::from("/u")));
    assert_eq!(home("relative"), Some(PathBuf::from("/u")));
    assert_eq!(core_user_home(None, user), Some(PathBuf::from("/u")));
    assert_eq!(core_user_home(Some("".into()), Path::new("")), None);
}

#[test]
fn reach_off_codex_bot_with_unknown_project_server_starts_as_on_main() {
    let (home, proj, user) = (scratch("rc-home"), scratch("rc-proj"), scratch("rc-user"));
    let core = core_off(&home, &user);
    crate::team::reach::save(&home, "bot-c", SEALED).unwrap();
    fs::create_dir_all(proj.join(".codex")).unwrap();
    fs::write(
        proj.join(".codex/config.toml"),
        "[mcp_servers.jira]\ncommand = \"x\"\n",
    )
    .unwrap();
    // A template bot starts with no MCP; with reach off its seat is judged as before reach isolation.
    let mut launch = seat(&core, &proj, AgentKind::Codex).with_teammate("bot-c");
    launch.set_test_no_mcp(true);
    assert_eq!(core.derive_start_reach(&launch, None), Ok(Some(SEALED)));
}

#[test]
fn reach_denied_names_multiple_private_servers_and_launch_mcp_config() {
    let (home, proj, user) = (scratch("rd-home"), scratch("rd-proj"), scratch("rd-user"));
    write_json(
        &user.join(".claude.json"),
        json!({"claudeAiMcpEverConnected": ["claude.ai Gmail", "claude.ai Google Calendar"]}),
    );
    let mut core = core_on(&home, &user);
    core.insert_test_entry(crate::sessions::tests_seed_meta(
        "seat-multi",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(PRIVATE),
    ));
    let err = core.resolve_browser_dispatch("seat-multi").unwrap_err();
    assert!(err.contains("Gmail"), "missing first server: {err}");
    assert!(
        err.contains("Google Calendar"),
        "missing second server: {err}"
    );
}

#[test]
fn reach_denied_names_multiple_inline_mcp_config_and_codex_servers_with_name_cap() {
    let (home, proj, user) = (
        scratch("rd-inline-home"),
        scratch("rd-inline-proj"),
        scratch("rd-inline-user"),
    );

    // 1. Inline --mcp-config reports multiple private servers and caps overly long names cleanly.
    let long_server = format!("mail_{}", "x".repeat(90));
    let inline = json!({
        "mcpServers": {
            "calendar_sync": {},
            long_server.clone(): {},
            "github": {}
        }
    })
    .to_string();
    let inline_src = crate::extensions::mcp_detect::mcp_config_value_private(&inline)
        .expect("inline --mcp-config must detect private servers");
    assert!(
        inline_src.contains("calendar_sync"),
        "missing first inline server: {inline_src}"
    );
    assert!(
        inline_src.contains("mail_xxx") && inline_src.contains('…'),
        "long server name must be capped with ellipsis: {inline_src}"
    );
    assert!(
        !inline_src.contains(&long_server),
        "uncapped 95-char server name must not appear verbatim: {inline_src}"
    );
    assert!(
        !inline_src.contains("github"),
        "ordinary server must not be listed as private: {inline_src}"
    );

    // 2. Codex config.toml reports multiple private servers in reach_denied errors.
    fs::create_dir_all(user.join(".codex")).unwrap();
    fs::write(
        user.join(".codex/config.toml"),
        "[mcp_servers.gmail_bridge]\ncommand = \"x\"\n[mcp_servers.slack_bridge]\ncommand = \"y\"\n[mcp_servers.playwright]\ncommand = \"z\"\n",
    )
    .unwrap();
    let mut core = core_on(&home, &user);
    core.insert_test_entry(crate::sessions::tests_seed_meta(
        "seat-codex-multi",
        AgentKind::Codex,
        &proj,
        false,
        false,
        Some(PRIVATE),
    ));
    let err = core
        .resolve_browser_dispatch("seat-codex-multi")
        .unwrap_err();
    assert!(
        err.contains("gmail_bridge") && err.contains("slack_bridge"),
        "Codex reach_denied must name both private servers: {err}"
    );
    assert!(
        !err.contains("playwright"),
        "ordinary Codex server must not be named as private: {err}"
    );
}
