//! Launch grants resolver integration tests: fail-closed ACP Home isolation (new + resumed),
//! opt-in Home connector clamp, per-seat Codex CODEX_HOME stripping, and lean skill index +
//! seat-scoped `nunchiro skill get` hook allow-listing.
use super::*;
mod own_skills_tests; // Codex adds its own skills to a worker's private home
use crate::acp::isolation::{BEHAVIORAL_CANARY_PROOF, identify_variant, record_probe_verdict};
use crate::api::NativeMcp;
use crate::team::{
    bot_skills,
    grants::{BotGrants, save as save_grants},
    reach::save as save_reach,
};

fn setup_fake_acp(home: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin = home.join(format!("bin/fake-{name}"));
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let toml = format!(
        "[[agent]]\nname = {name:?}\ncommand = {:?}\nargs = []\nenv = []\n",
        bin.display().to_string()
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(home, name).unwrap();
    crate::approval::grant_agent(home, name, &view.hash).unwrap();
}

fn add_home_bot(home: &Path, name: &str, private: bool, grants: Option<&BotGrants>) -> String {
    let team = crate::team::Team::open(home);
    let seat = team.home();
    fs::create_dir_all(&seat).unwrap();
    let list = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: name.into(),
                job: "help with daily notes".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(seat),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let bot = list
        .into_iter()
        .find(|t| t.name == name)
        .expect("saved bot");
    let reach = crate::caps::Reach {
        private,
        ..crate::caps::Reach::default()
    };
    save_reach(home, &bot.id, reach).unwrap();
    if let Some(g) = grants {
        save_grants(home, &bot.id, g).unwrap();
    }
    bot.id
}

fn seed_sealed_home_only_server(home: &Path, name: &str) {
    crate::extensions::mcp_add_scoped(home, name, &["/usr/bin/true".into()], None, true).unwrap();
}

#[test]
fn locked_home_acp_seat_needing_mcp_off_is_refused_until_variant_proved() {
    let home = scratch("acp-home-isolation-gate");
    setup_fake_acp(&home, "gemini-cli");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();
    let bot_id = add_home_bot(&home, "Scout", false, None);

    let mut core = Sessions::open(&home).unwrap();
    let make_start = |resume: Option<&str>| StartSession {
        kind: AgentKind::Acp,
        project: seat.clone(),
        args: vec!["gemini-cli".into()],
        resume: resume.map(String::from),
        ..claude_start(&seat, &[])
    };

    // 1) New locked Home ACP session needing native_mcp == Off is refused fail-closed.
    let mut fresh = core.launch(make_start(None)).owner_start();
    fresh.teammate = Some(bot_id.clone());
    let err = fresh
        .prepare()
        .err()
        .expect("new locked Home ACP seat must be refused");
    assert!(
        err.contains("native MCP isolation") && err.contains("not proved"),
        "unexpected new-session error: {err}"
    );

    // Probe verdict was recorded as unproved for this variant.
    let variant = identify_variant(&home, "gemini-cli");
    assert!(!crate::acp::isolation::is_isolation_proved(
        &home,
        &variant.key
    ));

    // 2) Resumed locked Home ACP session needing native_mcp == Off is ALSO refused fail-closed.
    let conv_id = crate::store::new_id().unwrap();
    let prior: Session = serde_json::from_value(serde_json::json!({
        "id": "acp-prior-1",
        "kind": AgentKind::Acp,
        "project": seat,
        "cwd": seat,
        "label": "Scout",
        "state": SessionState::Exited,
        "agent_session_id": conv_id,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "acp_agent": "gemini-cli",
        "home_lock": true,
        "teammate": bot_id,
    }))
    .unwrap();
    core.entries.insert(
        prior.id.clone(),
        super::super::persist::loaded_entry(&home, prior),
    );
    let mut resumed = core.launch(make_start(Some(&conv_id))).owner_start();
    resumed.teammate = Some(bot_id.clone());
    let err = resumed
        .prepare()
        .err()
        .expect("resumed locked Home ACP seat must be refused");
    assert!(
        err.contains("native MCP isolation") && err.contains("not proved"),
        "unexpected resumed-session error: {err}"
    );

    // 3) Help-text and binary-string claims are refused as proof and never unlock launch.
    assert!(
        record_probe_verdict(&home, &variant, true, vec!["--no-mcp".into()], "help_text").is_err()
    );
    assert!(
        record_probe_verdict(
            &home,
            &variant,
            true,
            vec!["--no-mcp".into()],
            "binary_strings"
        )
        .is_err()
    );

    // 4) Once behavioral canary proof is recorded for this exact variant, BOTH new and resumed
    // locked Home ACP seats prepare cleanly with the proved isolation arg and effective_grants.
    record_probe_verdict(
        &home,
        &variant,
        true,
        vec!["--strict-no-mcp".into()],
        BEHAVIORAL_CANARY_PROOF,
    )
    .unwrap();

    let mut fresh_ok = core.launch(make_start(None)).owner_start();
    fresh_ok.teammate = Some(bot_id.clone());
    let fresh_ok = fresh_ok.prepare().unwrap();
    assert!(fresh_ok.permission.contains(&"--strict-no-mcp".to_string()));
    assert_eq!(
        fresh_ok.effective_grants.as_ref().unwrap().native_mcp,
        NativeMcp::Off
    );

    let mut resumed_ok = core.launch(make_start(Some(&conv_id))).owner_start();
    resumed_ok.teammate = Some(bot_id);
    let resumed_ok = resumed_ok.prepare().unwrap();
    assert!(
        resumed_ok
            .permission
            .contains(&"--strict-no-mcp".to_string())
    );
    assert_eq!(
        resumed_ok.effective_grants.as_ref().unwrap().native_mcp,
        NativeMcp::Off
    );
}

#[test]
fn locked_home_bot_connectors_and_home_only_servers_are_opt_in_only() {
    let home = scratch("home-opt-in-clamp");
    approve_fake_claude(&home, &[]);
    seed_sealed_home_only_server(&home, "vault-home");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();

    // Non-private Home bot (even with grants.json asking for connectors + server) is clamped off.
    let public_bot = add_home_bot(
        &home,
        "PublicScout",
        false,
        Some(&BotGrants {
            mcp: vec!["vault-home".into()],
            native_mcp: Some(NativeMcp::Inherit),
            home_connectors: true,
        }),
    );
    // Private Home bot without opt-in grants.json gets no connectors and no home_only servers.
    let quiet_private = add_home_bot(&home, "QuietPrivate", true, None);
    // Private Home bot WITH opt-in grants.json gets opted-in connectors + sealed intersection only.
    let opted_private = add_home_bot(
        &home,
        "ChiefOptIn",
        true,
        Some(&BotGrants {
            mcp: vec!["vault-home".into(), "unsealed-rogue".into()],
            native_mcp: None,
            home_connectors: true,
        }),
    );

    let mut core = Sessions::open(&home).unwrap();
    let launch_for = |core: &Sessions, bid: &str| {
        let mut l = core
            .launch(StartSession {
                kind: AgentKind::Claude,
                project: seat.clone(),
                args: vec![],
                ..claude_start(&seat, &[])
            })
            .owner_start();
        l.teammate = Some(bid.into());
        l.prepare().unwrap()
    };

    let l_pub = launch_for(&core, &public_bot);
    let g_pub = l_pub.effective_grants.as_ref().unwrap();
    assert!(!g_pub.home_connectors);
    assert_eq!(g_pub.native_mcp, NativeMcp::Off);
    assert!(g_pub.mcp_servers.is_empty());
    assert!(
        l_pub
            .permission
            .contains(&"--strict-mcp-config".to_string())
    );

    let l_quiet = launch_for(&core, &quiet_private);
    let g_quiet = l_quiet.effective_grants.as_ref().unwrap();
    assert!(!g_quiet.home_connectors);
    assert_eq!(g_quiet.native_mcp, NativeMcp::Off);
    assert!(g_quiet.mcp_servers.is_empty());
    assert!(
        l_quiet
            .permission
            .contains(&"--strict-mcp-config".to_string())
    );
    assert!(
        l_quiet
            .permission
            .iter()
            .any(|a| a.contains("mcp__claude_ai_Gmail__*")
                && a.contains("mcp__claude_ai_Google_Calendar__*")),
        "layer-1 deny list must deny Mail/Calendar when !home_connectors: {:?}",
        l_quiet.permission
    );

    let mut l_opt = launch_for(&core, &opted_private);
    let g_opt = l_opt.effective_grants.clone().unwrap();
    assert!(g_opt.home_connectors);
    assert_eq!(g_opt.native_mcp, NativeMcp::Inherit);
    assert_eq!(g_opt.mcp_servers, vec!["vault-home"]);
    assert!(
        !l_opt
            .permission
            .contains(&"--strict-mcp-config".to_string())
    );
    assert!(
        !l_opt
            .permission
            .iter()
            .any(|a| a.contains("mcp__claude_ai_Gmail__*")),
        "opted-in home_connectors must not wildcard-deny Gmail: {:?}",
        l_opt.permission
    );

    // Starting the seat exposes read-only `effective_grants` on the Session snapshot.
    let started = core.start(&l_opt).unwrap();
    l_opt.committed = true;
    let crate::api::Reply::Snapshot { sessions, .. } =
        core.snapshot(&crate::queue::view::Device::MAC).unwrap()
    else {
        panic!("expected Snapshot reply");
    };
    let snap = sessions
        .into_iter()
        .find(|s| s.id == started.id)
        .expect("started session in snapshot");
    assert_eq!(snap.effective_grants.as_ref(), Some(&g_opt));
    core.close(&started.id, true, false).unwrap();
}

#[test]
fn locked_home_codex_seat_always_strips_owner_mcp_and_mounts_only_granted_sealed_servers() {
    use std::os::unix::fs::PermissionsExt;
    let home = scratch("home-codex-strip-owner-mcp");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();
    let seat = fs::canonicalize(&seat).unwrap();
    let acct = home.join("accounts/codex/acct-1");
    fs::create_dir_all(&acct).unwrap();
    fs::write(acct.join("auth.json"), "{\"tokens\":\"account\"}").unwrap();
    fs::write(
        acct.join("config.toml"),
        "model = \"gpt-5\"\n\n[mcp_servers.user_db]\ncommand = \"/usr/bin/env\"\n",
    )
    .unwrap();
    crate::accounts::enroll(
        &home,
        crate::accounts::Agent::Codex,
        "acct-1",
        "work",
        crate::accounts::SignedIn::Yes,
    )
    .unwrap();
    seed_sealed_home_only_server(&home, "home_notes");
    seed_sealed_home_only_server(&home, "other_home");

    let fake = home.join("bin/codex");
    fs::create_dir_all(fake.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli 0.161.0'; exit 0; fi\nif [ \"$1\" = app-server ]; then exec '{}'; fi\nprintf '%s\\n' \"$@\" > \"$CODEX_HOME/argv.tmp\" && mv \"$CODEX_HOME/argv.tmp\" \"$CODEX_HOME/argv.log\"\nprintf '\\342\\200\\272 \\n\\n  fake \\302\\267 ok\\n'\nwhile :; do sleep 1; done\n",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/codex-app-server"
        )
    );
    fs::write(&fake, script).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let check = crate::approval::command_check(
        &home,
        AgentKind::Codex,
        fake.display().to_string(),
        vec![],
        vec![],
    )
    .unwrap();
    crate::approval::command_grant(&home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    let bot_id = add_home_bot(
        &home,
        "CodexOptIn",
        true,
        Some(&BotGrants {
            mcp: vec!["home_notes".into()],
            native_mcp: Some(NativeMcp::Inherit),
            home_connectors: true,
        }),
    );

    // 1) Non-bot Home Codex seat (effective_grants.native_mcp == Inherit): strips user_db, mounts sealed home_only.
    let mut non_bot = core
        .launch(StartSession {
            kind: AgentKind::Codex,
            project: seat.clone(),
            account: Some("work".into()),
            ..claude_start(&seat, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    let nb_codex_home = non_bot
        .daily_sandbox
        .as_ref()
        .and_then(|s| s.codex_home.clone())
        .expect("locked Home Codex seat must have per-seat CODEX_HOME");
    let nb_cfg = fs::read_to_string(nb_codex_home.join("config.toml")).unwrap();
    assert!(
        !nb_cfg.contains("user_db") && !nb_cfg.contains("mcp_servers"),
        "non-bot locked Home Codex seat must strip owner [mcp_servers]: {nb_cfg}"
    );
    let nb_started = core.start(&non_bot).unwrap();
    non_bot.committed = true;
    let nb_argv = wait_argv(&nb_codex_home);
    assert!(
        nb_argv
            .iter()
            .any(|a| a.starts_with("mcp_servers.home_notes.command=")),
        "expected home_notes mounted: {nb_argv:?}"
    );
    assert!(
        !nb_argv.iter().any(|a| a.contains("user_db")),
        "owner user_db must not be mounted: {nb_argv:?}"
    );
    core.close(&nb_started.id, true, false).unwrap();

    // 2) Private Home bot with native_mcp=Inherit + grant=[home_notes]: strips user_db, mounts ONLY home_notes (not other_home).
    let mut bot_launch = core
        .launch(StartSession {
            kind: AgentKind::Codex,
            project: seat.clone(),
            account: Some("work".into()),
            ..claude_start(&seat, &[])
        })
        .owner_start();
    bot_launch.teammate = Some(bot_id);
    let mut bot_launch = bot_launch.prepare().unwrap();
    let bot_codex_home = bot_launch
        .daily_sandbox
        .as_ref()
        .and_then(|s| s.codex_home.clone())
        .unwrap();
    let bot_cfg = fs::read_to_string(bot_codex_home.join("config.toml")).unwrap();
    assert!(
        !bot_cfg.contains("user_db") && !bot_cfg.contains("mcp_servers"),
        "bot locked Home Codex seat must strip owner [mcp_servers]: {bot_cfg}"
    );
    let bot_started = core.start(&bot_launch).unwrap();
    bot_launch.committed = true;
    let bot_argv = wait_argv(&bot_codex_home);
    assert!(
        bot_argv
            .iter()
            .any(|a| a.starts_with("mcp_servers.home_notes.command=")),
        "expected granted home_notes mounted: {bot_argv:?}"
    );
    assert!(
        !bot_argv.iter().any(|a| a.contains("other_home")),
        "ungranted sealed server other_home must not be mounted: {bot_argv:?}"
    );
    core.close(&bot_started.id, true, false).unwrap();
}

fn wait_argv(seat_home: &Path) -> Vec<String> {
    let log = seat_home.join("argv.log");
    for _ in 0..400 {
        if let Ok(text) = fs::read_to_string(&log) {
            return text.lines().map(String::from).collect();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("fake codex never wrote argv.log in {}", seat_home.display());
}

#[test]
fn child_of_home_bot_cannot_bypass_per_bot_opt_in_or_widen_parent_grants() {
    let home = scratch("home-bot-child-attenuation");
    approve_fake_claude(&home, &[]);
    seed_sealed_home_only_server(&home, "vault-home");
    seed_sealed_home_only_server(&home, "extra-home");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();
    let seat = fs::canonicalize(&seat).unwrap();

    // 1) Private Home bot with NO grants.json -> home_connectors=false, native_mcp=Off, 0 servers.
    let quiet_bot = add_home_bot(&home, "QuietBot", true, None);
    let mut core = Sessions::open(&home).unwrap();
    let mut parent_launch = core
        .launch(StartSession {
            kind: AgentKind::Claude,
            project: seat.clone(),
            args: vec![],
            ..claude_start(&seat, &[])
        })
        .owner_start();
    parent_launch.teammate = Some(quiet_bot.clone());
    let mut parent_launch = parent_launch.prepare().unwrap();
    let parent_session = core.start(&parent_launch).unwrap();
    parent_launch.committed = true;

    let caller = crate::grants::Caller {
        id: parent_session.id.clone(),
        project: seat.clone(),
    };
    let child_launch = core
        .launch_as(
            Some(&caller),
            StartSession {
                kind: AgentKind::Claude,
                project: seat.clone(),
                args: vec![],
                ..claude_start(&seat, &[])
            },
            false,
        )
        .unwrap()
        .prepare()
        .unwrap();
    let cg = child_launch.effective_grants.as_ref().unwrap();
    assert!(
        !cg.home_connectors,
        "child of private Home bot with no grants.json must stay home_connectors=false: {cg:?}"
    );
    assert_eq!(cg.native_mcp, NativeMcp::Off);
    assert!(
        cg.mcp_servers.is_empty(),
        "child of private Home bot with no grants.json must mount 0 home_only servers: {cg:?}"
    );

    // 2) Even if grants.json is later widened on disk while parent is still running with tighter
    // effective_grants, monotonic attenuation caps the child at its parent's effective_grants.
    save_grants(
        &home,
        &quiet_bot,
        &BotGrants {
            mcp: vec!["vault-home".into(), "extra-home".into()],
            home_connectors: true,
            native_mcp: Some(NativeMcp::Inherit),
        },
    )
    .unwrap();
    let child_after_widen = core
        .launch_as(
            Some(&caller),
            StartSession {
                kind: AgentKind::Claude,
                project: seat.clone(),
                args: vec![],
                ..claude_start(&seat, &[])
            },
            false,
        )
        .unwrap()
        .prepare()
        .unwrap();
    let cg2 = child_after_widen.effective_grants.as_ref().unwrap();
    assert!(
        !cg2.home_connectors && cg2.native_mcp == NativeMcp::Off && cg2.mcp_servers.is_empty(),
        "child must be monotonically attenuated to parent's effective_grants: {cg2:?}"
    );
    core.close(&parent_session.id, true, false).unwrap();
}

#[test]
fn codex_switch_model_reuses_isolated_home_passes_hook_verify_and_reresolves_grants() {
    use std::os::unix::fs::PermissionsExt;
    let home = scratch("codex-switch-isolated-reresolve");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let acct = home.join("accounts/codex/acct-1");
    fs::create_dir_all(&acct).unwrap();
    fs::write(acct.join("auth.json"), "{\"tokens\":\"account\"}").unwrap();
    fs::write(
        acct.join("config.toml"),
        "model = \"gpt-5\"\n\n[mcp_servers.user_db]\ncommand = \"/usr/bin/env\"\n",
    )
    .unwrap();
    crate::accounts::enroll(
        &home,
        crate::accounts::Agent::Codex,
        "acct-1",
        "work",
        crate::accounts::SignedIn::Yes,
    )
    .unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "bot_srv",
        &["/usr/bin/true".into()],
        Some(&project),
        false,
    )
    .unwrap();

    // Non-Home project bot with native_mcp=Off + bot_srv granted.
    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "ProjBot".into(),
                job: "work".into(),
                kind: AgentKind::Codex,
                model: None,
                effort: None,
                project: Some(project.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let bot_id = saved.into_iter().find(|t| t.name == "ProjBot").unwrap().id;
    save_grants(
        &home,
        &bot_id,
        &BotGrants {
            mcp: vec!["bot_srv".into()],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        },
    )
    .unwrap();

    let fake = home.join("bin/codex");
    fs::create_dir_all(fake.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli 0.161.0'; exit 0; fi\nif [ \"$1\" = app-server ]; then exec '{}'; fi\nprintf '%s\\n' \"$@\" > \"$CODEX_HOME/argv.tmp\" && mv \"$CODEX_HOME/argv.tmp\" \"$CODEX_HOME/argv.log\"\nprintf '\\342\\200\\272 \\n\\n  fake \\302\\267 ok\\n'\nwhile :; do sleep 1; done\n",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/codex-app-server"
        )
    );
    fs::write(&fake, script).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let check = crate::approval::command_check(
        &home,
        AgentKind::Codex,
        fake.display().to_string(),
        vec![],
        vec![],
    )
    .unwrap();
    crate::approval::command_grant(&home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(StartSession {
            kind: AgentKind::Codex,
            project: project.clone(),
            account: Some("work".into()),
            ..claude_start(&project, &[])
        })
        .owner_start();
    launch.teammate = Some(bot_id.clone());
    let mut launch = launch.prepare().unwrap();
    let seat_home = launch
        .effective_codex_home()
        .expect("non-Home Codex seat with native_mcp=Off must have isolated CODEX_HOME")
        .to_path_buf();
    let started = core.start(&launch).unwrap();
    launch.committed = true;
    let first_argv = wait_argv(&seat_home);
    assert!(
        first_argv
            .iter()
            .any(|a| a.starts_with("mcp_servers.bot_srv.command=")),
        "expected bot_srv mounted before switch: {first_argv:?}"
    );
    let conv_id = crate::store::new_id().unwrap();
    core.entries
        .get_mut(&started.id)
        .unwrap()
        .meta
        .agent_session_id = Some(conv_id);
    for _ in 0..200 {
        let _ = core.observe();
        let screen = core.entries[&started.id].observer.screen.text();
        if crate::sessions::screen::composer(&screen, AgentKind::Codex).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Simulate a Codex rollout file written inside the seat's CODEX_HOME.
    fs::create_dir_all(seat_home.join("sessions")).unwrap();
    let rollout = seat_home.join("sessions/rollout.jsonl");
    fs::write(&rollout, "{\"turn\":1}\n").unwrap();
    let _ = fs::remove_file(seat_home.join("argv.log"));

    // Revoke bot_srv from grants.json before switching models (and keep native_mcp=Off).
    // Remove project-scoped server via removing grant & switching project scope off.
    crate::extensions::mcp_remove(&home, "bot_srv").unwrap();
    save_grants(
        &home,
        &bot_id,
        &BotGrants {
            mcp: vec![],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        },
    )
    .unwrap();

    let registry = std::sync::Mutex::new(core);
    let reply = super::super::switch_hooks::switch_model(
        &registry,
        crate::api::Request::Session(crate::api::SessionReq::SwitchModel {
            id: started.id.clone(),
            model: None,
            effort: Some("high".into()),
            fast: None,
            ultracode: None,
        }),
    )
    .expect("switch_model on non-Home isolated Codex seat must succeed");
    let crate::api::Reply::Started {
        session: switched, ..
    } = reply
    else {
        panic!("expected Started reply, got {reply:?}");
    };
    let mut core = registry.into_inner().unwrap();
    let switched_home = core.entries[&switched.id]
        .meta
        .codex_home
        .clone()
        .expect("switched Codex seat must preserve codex_home");
    assert_eq!(
        switched_home, seat_home,
        "switch_model must reuse existing isolated CODEX_HOME"
    );
    assert!(
        rollout.exists(),
        "conversation rollout in isolated CODEX_HOME must survive switch_model"
    );
    let cfg = fs::read_to_string(switched_home.join("config.toml")).unwrap();
    assert!(
        !cfg.contains("user_db") && !cfg.contains("mcp_servers"),
        "refreshed isolated CODEX_HOME must strip owner [mcp_servers]: {cfg}"
    );
    let switched_grants = switched
        .effective_grants
        .as_ref()
        .expect("switched session has effective_grants");
    assert!(
        switched_grants.mcp_servers.is_empty(),
        "revoked MCP grant must not survive switch_model: {switched_grants:?}"
    );
    let second_argv = wait_argv(&switched_home);
    assert!(
        !second_argv.iter().any(|a| a.contains("bot_srv")),
        "revoked bot_srv must not be passed in switched argv: {second_argv:?}"
    );
    core.close(&switched.id, true, false).unwrap();
}

#[test]
fn cross_project_seal_scope_no_mcp_arg_and_private_source_bypasses_closed() {
    let home = scratch("m4-scope-nomcp-private");
    let proj_a = home.join("proj-a");
    let proj_b = home.join("proj-b");
    let user = home.join("user-home");
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();
    fs::create_dir_all(&user).unwrap();
    let proj_a = fs::canonicalize(&proj_a).unwrap();
    let proj_b = fs::canonicalize(&proj_b).unwrap();
    approve_fake_claude(&home, &[]);

    crate::extensions::mcp_add_scoped(
        &home,
        "proj_a_tool",
        &["/usr/bin/true".into()],
        Some(&proj_a),
        false,
    )
    .unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "proj_b_secret",
        &["/usr/bin/true".into()],
        Some(&proj_b),
        false,
    )
    .unwrap();

    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "BotA".into(),
                job: "work".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj_a.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let bot_a = saved.into_iter().find(|t| t.name == "BotA").unwrap().id;
    save_grants(
        &home,
        &bot_a,
        &BotGrants {
            mcp: vec!["proj_a_tool".into(), "proj_b_secret".into()],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        },
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap().with_user_home(&user);
    core.settings
        .features
        .insert(crate::caps::REACH_KEY.into(), serde_json::json!("on"));

    // 1) Cross-project SealScope::Project(proj_b) must NOT mount in proj_a!
    let mut l_proj = core.launch(claude_start(&proj_a, &[])).owner_start();
    l_proj.teammate = Some(bot_a.clone());
    let l_proj = l_proj.prepare().unwrap();
    let g_proj = l_proj.effective_grants.as_ref().unwrap();
    assert_eq!(
        g_proj.mcp_servers,
        vec!["proj_a_tool".to_string()],
        "SealScope::Project(proj_b) must be denied in proj_a: {g_proj:?}"
    );
    // 2) private_source detects private effective_grants.mcp_servers even when native_mcp == Off!
    let (src, is_priv) = core.start_private(&l_proj, false);
    assert!(
        is_priv && src.as_deref().is_some_and(|s| s.contains("proj_a_tool")),
        "private_source must detect private effective_grants.mcp_servers: src={src:?} is_priv={is_priv}"
    );

    // 3) Explicit NO_MCP_ARG MUST mount 0 MCP servers even on a bot seat with grants.json!
    let mut l_nomcp = core
        .launch(claude_start(&proj_a, &[crate::api::NO_MCP_ARG]))
        .owner_start();
    l_nomcp.teammate = Some(bot_a.clone());
    let l_nomcp = l_nomcp.prepare().unwrap();
    let g_nomcp = l_nomcp.effective_grants.as_ref().unwrap();
    assert!(
        g_nomcp.mcp_servers.is_empty(),
        "NO_MCP_ARG must mount 0 MCP servers even on a bot seat: {g_nomcp:?}"
    );

    // 4) Codex seat with <cwd>/.codex/config.toml private server is STILL private even in Home
    // with native_mcp == Off and empty mcp_servers!
    let seat_dir = crate::team::Team::open(&home).home();
    fs::create_dir_all(seat_dir.join(".codex")).unwrap();
    fs::write(
        seat_dir.join(".codex/config.toml"),
        "[mcp_servers.private_crm]\ncommand = \"/usr/bin/true\"\n",
    )
    .unwrap();
    let mut l_codex = core.launch(StartSession {
        kind: AgentKind::Codex,
        project: seat_dir.clone(),
        ..claude_start(&seat_dir, &[])
    });
    l_codex.cwd = seat_dir.clone();
    l_codex.set_test_project(seat_dir.clone());
    l_codex.effective_grants = Some(crate::api::EffectiveGrants {
        mcp_servers: vec![],
        skills: vec![],
        native_mcp: NativeMcp::Off,
        home_connectors: false,
    });
    let (codex_src, codex_priv) = core.start_private(&l_codex, true);
    assert!(
        codex_priv && codex_src.is_some(),
        "private_source must still check <cwd>/.codex/config.toml when native_mcp == Off: {codex_src:?}"
    );
}

#[test]
fn agent_get_self_resolves_to_authenticated_caller_and_blocks_spoofing() {
    let home = scratch("m5-agent-get-self");
    approve_fake_claude(&home, &[]);
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();
    let seat = fs::canonicalize(&seat).unwrap();
    let bot_a = add_home_bot(&home, "BotAlpha", true, None);
    let bot_b = add_home_bot(&home, "BotBeta", true, None);

    let mut core = Sessions::open(&home).unwrap();
    let start_bot = |core: &mut Sessions, bid: &str| {
        let mut l = core.launch(claude_start(&seat, &[])).owner_start();
        l.teammate = Some(bid.to_string());
        let mut l = l.prepare().unwrap();
        let s = core.start(&l).unwrap();
        l.committed = true;
        s
    };
    let s_a = start_bot(&mut core, &bot_a);
    let s_b = start_bot(&mut core, &bot_b);

    let caller_a = crate::grants::Caller {
        id: s_a.id.clone(),
        project: seat.clone(),
    };
    // 1) AgentGet { id: "self" } resolves strictly to authenticated caller_a (even on a locked Home seat).
    let reply = core
        .handle_agent(
            &caller_a,
            crate::api::Request::Session(crate::api::SessionReq::AgentGet { id: "self".into() }),
        )
        .expect("AgentGet id=self must succeed for authenticated seat caller");
    let crate::api::Reply::Agent { session } = reply else {
        panic!("expected Reply::Agent");
    };
    assert_eq!(session.id, s_a.id);
    assert_eq!(session.teammate.as_deref(), Some(bot_a.as_str()));

    // 2) Owner handle (no seat caller) fails closed on "self".
    assert!(
        core.handle(crate::api::Request::Session(
            crate::api::SessionReq::AgentGet { id: "self".into() }
        ))
        .is_err(),
        "owner handle must not resolve AgentGet id=self to any seat"
    );

    // 3) Locked caller_a still cannot read Bot B directly by id.
    assert!(
        core.handle_agent(
            &caller_a,
            crate::api::Request::Session(crate::api::SessionReq::AgentGet { id: s_b.id.clone() })
        )
        .is_err()
    );

    core.close(&s_a.id, true, false).unwrap();
    core.close(&s_b.id, true, false).unwrap();
}

#[test]
fn effective_grants_wire_json_always_emits_arrays_and_booleans() {
    let val = serde_json::to_value(crate::api::EffectiveGrants::default()).unwrap();
    assert_eq!(
        val,
        serde_json::json!({
            "mcp_servers": [],
            "skills": [],
            "native_mcp": "inherit",
            "home_connectors": false,
        }),
        "EffectiveGrants must always serialize arrays and booleans (never omit them)"
    );
}

#[test]
fn non_home_unproved_acp_reports_inherit_honestly_and_never_lies_to_reach() {
    let home = scratch("m7-non-home-acp-honest");
    let proj = home.join("proj");
    let user = home.join("user-home");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&user).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();
    setup_fake_acp(&home, "unproved-acp");

    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "AcpProjBot".into(),
                job: "research".into(),
                kind: AgentKind::Acp,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: Some("unproved-acp".into()),
            },
        )
        .unwrap();
    let bot_id = saved
        .into_iter()
        .find(|t| t.name == "AcpProjBot")
        .unwrap()
        .id;
    save_grants(
        &home,
        &bot_id,
        &BotGrants {
            mcp: vec![],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        },
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap().with_user_home(&user);
    core.settings
        .features
        .insert(crate::caps::REACH_KEY.into(), serde_json::json!("on"));

    let mut launch = core
        .launch(StartSession {
            kind: AgentKind::Acp,
            project: proj.clone(),
            args: vec!["unproved-acp".into()],
            ..claude_start(&proj, &[])
        })
        .owner_start();
    launch.teammate = Some(bot_id);
    let launch = launch.prepare().unwrap();
    let eg = launch.effective_grants.as_ref().unwrap();
    assert_eq!(
        eg.native_mcp,
        NativeMcp::Inherit,
        "unproved non-Home ACP must honestly report native_mcp=Inherit, not Off: {eg:?}"
    );
    let (src, is_priv) = core.start_private(&launch, false);
    assert!(
        is_priv && src.is_some(),
        "unproved non-Home ACP must remain private in Reach: src={src:?}"
    );
}

#[test]
fn codex_per_seat_home_strips_mcp_and_profiles_without_editing_source() {
    let home = scratch("codex-seat-strip-mcp");
    let source = home.join("codex-source");
    fs::create_dir_all(&source).unwrap();
    let original = concat!(
        "model = \"gpt-5\"\n\n",
        "[mcp_servers.mail]\ncommand = \"mail\"\n\n",
        "[mcp_servers.\"a.b\"]\ncommand = \"dot\"\n\n",
        "[profiles.work]\nmodel = \"gpt-5\"\n\n",
        "[profiles.work.mcp_servers.crm]\ncommand = \"crm\"\n",
    );
    fs::write(source.join("config.toml"), original).unwrap();
    fs::write(source.join("auth.json"), "{\"tokens\":\"ok\"}").unwrap();

    let seat_dir = crate::sandbox::daily::prepare_seat_codex_home_with_mcp(
        &home,
        "seat-x",
        Some(&source),
        true,
    )
    .unwrap();
    let stripped = fs::read_to_string(seat_dir.join("config.toml")).unwrap();
    assert!(stripped.contains("model = \"gpt-5\""), "{stripped}");
    assert!(!stripped.contains("mcp_servers"), "{stripped}");
    assert!(!stripped.contains("a.b"), "{stripped}");
    assert!(!stripped.contains("crm"), "{stripped}");
    assert_eq!(
        fs::read_to_string(source.join("config.toml")).unwrap(),
        original,
        "source CODEX_HOME config.toml must never be modified"
    );
}

#[test]
fn quote_brief_is_lean_index_and_home_lock_allows_only_own_skill_get() {
    let home = scratch("skill-index-and-lock");
    let team_dir = home.join("team");
    let bot_a = add_home_bot(&home, "BriefBot", false, None);
    let bot_b = add_home_bot(&home, "OtherBot", false, None);
    let big_body = format!(
        "---\nname: morning-brief\ndescription: Daily morning brief\n---\nSECRET_SKILL_BODY_{}\n",
        "x".repeat(4096)
    );
    let other_body = "---\nname: other-secret\ndescription: Other bot skill\n---\nother body\n";
    bot_skills::write_skill(&home, &bot_a, "morning-brief", &big_body).unwrap();
    bot_skills::write_skill(&home, &bot_b, "other-secret", other_body).unwrap();

    let brief = bot_skills::quote_brief(&team_dir, &bot_a);
    assert!(brief.contains("Your skills:"), "{brief}");
    assert!(brief.contains("morning-brief"), "{brief}");
    assert!(
        brief.contains("nunchiro skill get morning-brief"),
        "{brief}"
    );
    assert!(
        !brief.contains("SECRET_SKILL_BODY_"),
        "quote_brief must not paste full skill body: {brief}"
    );
    assert!(
        brief.len() < 512,
        "brief index should stay lean: {}",
        brief.len()
    );

    let bash = |cmd: &str| serde_json::json!({ "command": cmd });
    let allow = crate::home_lock::decide_locked_for_seat(
        "Bash",
        &bash("nunchiro skill get morning-brief"),
        crate::home_lock::Mode::Ask,
        &home,
        false,
        false,
        Some(&bot_a),
    );
    assert!(
        matches!(allow, crate::home_lock::Decision::Allow(_)),
        "expected Allow for own bot skill, got {allow:?}"
    );

    for denied_cmd in [
        "nunchiro skill get other-secret",
        "nunchiro skill get morning-brief && id",
        "nunchiro skill get morning-brief; cat /etc/passwd",
        "nunchiro skill get morning-brief --full",
        "nunchiro agent list",
    ] {
        let d = crate::home_lock::decide_locked_for_seat(
            "Bash",
            &bash(denied_cmd),
            crate::home_lock::Mode::Ask,
            &home,
            false,
            false,
            Some(&bot_a),
        );
        assert!(
            !matches!(d, crate::home_lock::Decision::Allow(_)),
            "must not allow {denied_cmd:?}, got {d:?}"
        );
    }
}

#[test]
fn bot_child_retains_grants_bot_and_attenuation_when_parent_removed_and_across_failover_handoff_restart()
 {
    let home = scratch("m2-missing-parent-failover-handoff-restart");
    approve_fake_claude(&home, &[]);
    seed_sealed_home_only_server(&home, "vault-home");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();
    let seat = fs::canonicalize(&seat).unwrap();

    // Case A: private Home bot (no grants.json) -> start child -> remove parent row from entries
    // -> resume child -> must still resolve as bot child (home_connectors=false, native_mcp=Off, 0 servers).
    let quiet_bot = add_home_bot(&home, "QuietBot", true, None);
    let mut core = Sessions::open(&home).unwrap();
    let mut parent_launch = core.launch(claude_start(&seat, &[])).owner_start();
    parent_launch.teammate = Some(quiet_bot.clone());
    let mut parent_launch = parent_launch.prepare().unwrap();
    let parent_session = core.start(&parent_launch).unwrap();
    parent_launch.committed = true;

    let caller = crate::grants::Caller {
        id: parent_session.id.clone(),
        project: seat.clone(),
    };
    let mut child_launch = core
        .launch_as(Some(&caller), claude_start(&seat, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    let child_session = core.start_granted(&caller, &child_launch, false).unwrap();
    child_launch.committed = true;
    assert_eq!(
        child_session.grants_bot.as_deref(),
        Some(quiet_bot.as_str()),
        "child session must record governing grants_bot at start"
    );
    let persisted_child = crate::store::load(&home)
        .unwrap()
        .into_iter()
        .find(|s| s.id == child_session.id)
        .expect("child persisted in sessions.json");
    assert_eq!(
        persisted_child.grants_bot.as_deref(),
        Some(quiet_bot.as_str()),
        "grants_bot must be persisted in sessions.json"
    );
    let conv_id = crate::store::new_id().unwrap();
    core.entries
        .get_mut(&child_session.id)
        .unwrap()
        .meta
        .agent_session_id = Some(conv_id.clone());

    // Stop child & remove parent row completely from `entries` and `grants.parents`.
    core.close(&parent_session.id, true, false).unwrap();
    core.entries.remove(&parent_session.id);
    core.grants.parents.remove(&child_session.id);
    if let Some(entry) = core.entries.get_mut(&child_session.id) {
        if let Some(mut pty) = entry.pty.take() {
            let _ = pty.stop();
        }
        entry.meta.pid = None;
        entry.meta.state = SessionState::Exited;
    }

    // Even before any disk grants change: resuming the child with missing parent must NOT
    // resolve as a non-bot Home seat.
    let resumed_launch = core
        .launch(StartSession {
            resume: Some(conv_id.clone()),
            ..claude_start(&seat, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    let rg = resumed_launch.effective_grants.as_ref().unwrap();
    assert!(
        !rg.home_connectors && rg.native_mcp == NativeMcp::Off && rg.mcp_servers.is_empty(),
        "Case A: resumed child with missing parent must not widen to non-bot Home seat: {rg:?}"
    );

    // Even if `grants.json` is widened on disk after parent removal, fail-closed attenuation caps
    // the resumed child to its own last recorded `effective_grants`.
    save_grants(
        &home,
        &quiet_bot,
        &BotGrants {
            mcp: vec!["vault-home".into()],
            home_connectors: true,
            native_mcp: Some(NativeMcp::Inherit),
        },
    )
    .unwrap();
    let resumed_after_widen = core
        .launch(StartSession {
            resume: Some(conv_id),
            ..claude_start(&seat, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    let rg_w = resumed_after_widen.effective_grants.as_ref().unwrap();
    assert!(
        !rg_w.home_connectors && rg_w.native_mcp == NativeMcp::Off && rg_w.mcp_servers.is_empty(),
        "Case A (widened): resumed child with missing parent must fail closed to prior effective_grants: {rg_w:?}"
    );

    // Case B1: `restart_launch` when child row has NO conversation id yet (`resume == None`).
    {
        let entry = core.entries.get_mut(&child_session.id).unwrap();
        entry.meta.agent_session_id = None;
        entry.meta.problem = Some(crate::problems::Problem {
            case: crate::problems::Case::Unexpected,
            cause: "ended".into(),
            reset: None,
            details: "ended".into(),
        });
    }
    let restart_l = core
        .restart_launch(&child_session.id, crate::problems::Fix::Restart)
        .unwrap()
        .prepare()
        .unwrap();
    let rlg = restart_l.effective_grants.as_ref().unwrap();
    assert!(
        !rlg.home_connectors && rlg.native_mcp == NativeMcp::Off && rlg.mcp_servers.is_empty(),
        "Case B1: restart_launch with no resume id must preserve grants_bot & cap: {rlg:?}"
    );

    // Case B2: Codex failover (`build_failover_launch`) has NO resume id (`resume == None`).
    let mut codex_child_meta = core.entries[&child_session.id].meta.clone();
    codex_child_meta.kind = AgentKind::Codex;
    codex_child_meta.agent_session_id = None;
    let (mut fo_launch, _) = super::super::failover::build_failover_launch(
        &core,
        &super::super::failover::Authority::Owner,
        &codex_child_meta,
        Some(&[]),
        crate::accounts::Agent::Codex,
        "",
        None,
        false,
        false,
    )
    .unwrap();
    fo_launch.cwd = seat.clone();
    fo_launch.set_test_project(seat.clone());
    let (fog, _) = fo_launch.resolve_launch_grants().unwrap();
    assert!(
        !fog.home_connectors && fog.native_mcp == NativeMcp::Off && fog.mcp_servers.is_empty(),
        "Case B2: Codex failover with no resume id must preserve grants_bot & cap: {fog:?}"
    );

    // Case B3: `handoff_target` to a new session (no resume id) from a non-Home bot child whose
    // parent was removed and whose bot grants were later widened on disk.
    let proj = home.join("proj-handoff");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "proj_srv",
        &["/usr/bin/true".into()],
        Some(&proj),
        false,
    )
    .unwrap();
    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "ProjBotHO".into(),
                job: "work".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let proj_bot = saved
        .into_iter()
        .find(|t| t.name == "ProjBotHO")
        .unwrap()
        .id;
    save_grants(
        &home,
        &proj_bot,
        &BotGrants {
            mcp: vec![],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        },
    )
    .unwrap();
    let mut p_launch = core.launch(claude_start(&proj, &[])).owner_start();
    p_launch.teammate = Some(proj_bot.clone());
    let mut p_launch = p_launch.prepare().unwrap();
    let p_sess = core.start(&p_launch).unwrap();
    p_launch.committed = true;

    let p_caller = crate::grants::Caller {
        id: p_sess.id.clone(),
        project: proj.clone(),
    };
    let mut ho_child_launch = core
        .launch_as(Some(&p_caller), claude_start(&proj, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    let ho_child = core
        .start_granted(&p_caller, &ho_child_launch, false)
        .unwrap();
    ho_child_launch.committed = true;
    // Tighten child's recorded effective_grants to empty mcp_servers + native_mcp=Off, remove parent,
    // and widen bot grants on disk.
    core.entries
        .get_mut(&ho_child.id)
        .unwrap()
        .meta
        .effective_grants = Some(crate::api::EffectiveGrants {
        mcp_servers: vec![],
        skills: vec![],
        native_mcp: NativeMcp::Off,
        home_connectors: false,
    });
    core.close(&p_sess.id, true, false).unwrap();
    core.entries.remove(&p_sess.id);
    core.grants.parents.remove(&ho_child.id);
    save_grants(
        &home,
        &proj_bot,
        &BotGrants {
            mcp: vec!["proj_srv".into()],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Inherit),
        },
    )
    .unwrap();

    let (_, target) = core
        .handoff_target(&ho_child.id, AgentKind::Codex, None, (None, None))
        .unwrap();
    let Err(mut ho_launch) = target else {
        panic!("expected new launch from handoff_target");
    };
    ho_launch.cwd = proj.clone();
    ho_launch.set_test_project(proj.clone());
    let (hog, _) = ho_launch.resolve_launch_grants().unwrap();
    assert!(
        hog.native_mcp == NativeMcp::Off && hog.mcp_servers.is_empty(),
        "Case B3: handoff_target with no resume id must preserve grants_bot & cap without widening: {hog:?}"
    );
    core.close(&ho_child.id, true, false).unwrap();
}

#[test]
fn claude_bot_with_native_mcp_off_and_sealed_grant_keeps_server_across_two_restarts() {
    let home = scratch("should2-claude-two-restarts");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();
    approve_fake_claude(&home, &[]);
    crate::extensions::mcp_add_scoped(
        &home,
        "bot_srv",
        &["/usr/bin/true".into()],
        Some(&proj),
        false,
    )
    .unwrap();
    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "ClaudeGrantBot".into(),
                job: "work".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let bot_id = saved
        .into_iter()
        .find(|t| t.name == "ClaudeGrantBot")
        .unwrap()
        .id;
    save_grants(
        &home,
        &bot_id,
        &BotGrants {
            mcp: vec!["bot_srv".into()],
            home_connectors: false,
            native_mcp: Some(NativeMcp::Off),
        },
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    let mut l0 = core.launch(claude_start(&proj, &[])).owner_start();
    l0.teammate = Some(bot_id.clone());
    let mut l0 = l0.prepare().unwrap();
    let s0 = core.start(&l0).unwrap();
    l0.committed = true;
    assert!(!s0.no_mcp, "initial start must not set Session::no_mcp");
    assert_eq!(
        s0.effective_grants.as_ref().unwrap().mcp_servers,
        vec!["bot_srv".to_string()]
    );
    assert_eq!(
        s0.effective_grants.as_ref().unwrap().native_mcp,
        NativeMcp::Off
    );

    let conv_id = crate::store::new_id().unwrap();
    let prep_for_restart = |core: &mut Sessions, id: &str| {
        let entry = core.entries.get_mut(id).unwrap();
        entry.meta.agent_session_id = Some(conv_id.clone());
        entry.meta.ran_mode = Some("manual".into());
        entry.launch = Some(vec![]);
    };

    // Restart 1 via `restart_resumed`
    prep_for_restart(&mut core, &s0.id);
    let crate::api::Reply::Started { session: s1, .. } = core
        .restart_resumed(&s0.id, vec![], None, None, None)
        .expect("first restart must succeed")
    else {
        panic!("expected Started");
    };
    assert!(
        !s1.no_mcp,
        "SHOULD 2: restart 1 must NOT set Session::no_mcp merely for native_mcp == Off"
    );
    let g1 = s1.effective_grants.as_ref().unwrap();
    assert_eq!(g1.native_mcp, NativeMcp::Off);
    assert_eq!(
        g1.mcp_servers,
        vec!["bot_srv".to_string()],
        "restart 1 must keep granted sealed server: {g1:?}"
    );
    assert!(
        core.entries[&s1.id]
            .permission
            .iter()
            .any(|a| a == "--strict-mcp-config"),
        "restart 1 must keep --strict-mcp-config"
    );

    // Restart 2 via `restart_resumed`
    prep_for_restart(&mut core, &s1.id);
    let crate::api::Reply::Started { session: s2, .. } = core
        .restart_resumed(&s1.id, vec![], None, None, None)
        .expect("second restart must succeed")
    else {
        panic!("expected Started");
    };
    assert!(
        !s2.no_mcp,
        "SHOULD 2: restart 2 must NOT set Session::no_mcp"
    );
    let g2 = s2.effective_grants.as_ref().unwrap();
    assert_eq!(g2.native_mcp, NativeMcp::Off);
    assert_eq!(
        g2.mcp_servers,
        vec!["bot_srv".to_string()],
        "SHOULD 2: restart 2 must STILL keep granted sealed server: {g2:?}"
    );
    // Also verify a subsequent resume keeps `bot_srv` and `native_mcp == Off`.
    core.entries.get_mut(&s2.id).unwrap().meta.agent_session_id = Some(conv_id.clone());
    if let Some(mut pty) = core.entries.get_mut(&s2.id).unwrap().pty.take() {
        let _ = pty.stop();
    }
    core.entries.get_mut(&s2.id).unwrap().meta.state = SessionState::Exited;
    let resumed_l = core
        .launch(StartSession {
            resume: Some(conv_id),
            ..claude_start(&proj, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    let g_res = resumed_l.effective_grants.as_ref().unwrap();
    assert_eq!(g_res.native_mcp, NativeMcp::Off);
    assert_eq!(
        g_res.mcp_servers,
        vec!["bot_srv".to_string()],
        "SHOULD 2: resume after two restarts must still keep granted sealed server: {g_res:?}"
    );
    core.close(&s2.id, true, false).unwrap();
}

#[test]
fn lead_opening_teammate_preserves_teammate_skills_while_attenuating_mcp_and_connectors() {
    let home = scratch("should3-lead-open-teammate-skills");
    approve_fake_claude(&home, &[]);
    seed_sealed_home_only_server(&home, "vault-home");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();
    let seat = fs::canonicalize(&seat).unwrap();

    // Non-private Lead bot in Home (reaches `lead_may_open`) with its own skill `lead-plan`,
    // and NO home_connectors / NO vault-home.
    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "PublicLead".into(),
                job: "coordinate".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(seat.clone()),
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let lead_id = saved
        .into_iter()
        .find(|t| t.name == "PublicLead")
        .unwrap()
        .id;
    save_reach(
        &home,
        &lead_id,
        crate::caps::Reach {
            private: false,
            ..crate::caps::Reach::default()
        },
    )
    .unwrap();
    bot_skills::write_skill(
        &home,
        &lead_id,
        "lead-plan",
        "---\nname: lead-plan\ndescription: Lead skill\n---\nlead body\n",
    )
    .unwrap();

    // Installed specialist teammate with its own skill `specialist-brief` and wider grants.json.
    let spec_id = add_home_bot(
        &home,
        "Specialist",
        true,
        Some(&BotGrants {
            mcp: vec!["vault-home".into()],
            home_connectors: true,
            native_mcp: Some(NativeMcp::Inherit),
        }),
    );
    bot_skills::write_skill(
        &home,
        &spec_id,
        "specialist-brief",
        "---\nname: specialist-brief\ndescription: Specialist skill\n---\nspecialist body\n",
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    let mut lead_launch = core.launch(claude_start(&seat, &[])).owner_start();
    lead_launch.teammate = Some(lead_id.clone());
    let mut lead_launch = lead_launch.prepare().unwrap();
    let lead_sess = core.start(&lead_launch).unwrap();
    lead_launch.committed = true;

    let lead_caller = crate::grants::Caller {
        id: lead_sess.id.clone(),
        project: seat.clone(),
    };
    // Exact `team.rs:1265-1267` path: Lead opens installed teammate.
    let spec_launch = core
        .launch_as(Some(&lead_caller), claude_start(&seat, &[]), false)
        .unwrap()
        .for_teammate(spec_id.clone())
        .prepare()
        .unwrap();
    let sg = spec_launch.effective_grants.as_ref().unwrap();
    assert_eq!(
        sg.skills,
        vec!["specialist-brief".to_string()],
        "SHOULD 3: teammate seat must keep its own team/<bot>/skills (never intersected with lead's skills): {sg:?}"
    );
    assert!(
        !sg.home_connectors && sg.native_mcp == NativeMcp::Off && sg.mcp_servers.is_empty(),
        "SHOULD 3: non-private lead must not escalate home_connectors/mcp_servers via teammate open: {sg:?}"
    );

    // Unnamed worker child (no `.for_teammate`) remains strictly attenuated by lead.
    let worker_launch = core
        .launch_as(Some(&lead_caller), claude_start(&seat, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    let wg = worker_launch.effective_grants.as_ref().unwrap();
    assert!(
        !wg.home_connectors && wg.native_mcp == NativeMcp::Off && wg.mcp_servers.is_empty(),
        "unnamed worker child must remain strictly attenuated: {wg:?}"
    );

    core.close(&lead_sess.id, true, false).unwrap();
}

#[test]
fn lead_opened_teammate_keeps_own_skills_on_plain_resume_and_handoff_without_widening() {
    let home = scratch("teammate-resume-skills");
    approve_fake_claude(&home, &[]);
    let proj = scratch("teammate-resume-skills-proj");
    let proj = fs::canonicalize(&proj).unwrap();

    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "LeadBot".into(),
                job: "coordinate".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let lead_id = saved.into_iter().find(|t| t.name == "LeadBot").unwrap().id;
    bot_skills::write_skill(
        &home,
        &lead_id,
        "lead-plan",
        "---\nname: lead-plan\ndescription: Lead skill\n---\nlead body\n",
    )
    .unwrap();

    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "SpecBot".into(),
                job: "specialize".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let spec_id = saved.into_iter().find(|t| t.name == "SpecBot").unwrap().id;
    bot_skills::write_skill(
        &home,
        &spec_id,
        "specialist-brief",
        "---\nname: specialist-brief\ndescription: Specialist skill\n---\nspec body\n",
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    let mut lead_launch = core.launch(claude_start(&proj, &[])).owner_start();
    lead_launch.teammate = Some(lead_id.clone());
    let mut lead_launch = lead_launch.prepare().unwrap();
    let lead_sess = core.start(&lead_launch).unwrap();
    lead_launch.committed = true;
    assert_eq!(
        lead_sess.effective_grants.as_ref().unwrap().skills,
        vec!["lead-plan".to_string()]
    );

    let lead_caller = crate::grants::Caller {
        id: lead_sess.id.clone(),
        project: proj.clone(),
    };
    let mut spec_launch = core
        .launch_as(Some(&lead_caller), claude_start(&proj, &[]), false)
        .unwrap()
        .for_teammate(spec_id.clone())
        .prepare()
        .unwrap();
    let spec_sess = core
        .start_granted(&lead_caller, &spec_launch, false)
        .unwrap();
    spec_launch.committed = true;
    // As `team::open_seat` does right after `start_granted`, mark the opened seat as `spec_id`.
    core.entries.get_mut(&spec_sess.id).unwrap().meta.teammate = Some(spec_id.clone());
    assert_eq!(spec_sess.parent.as_deref(), Some(lead_sess.id.as_str()));
    assert_eq!(
        spec_sess.effective_grants.as_ref().unwrap().skills,
        vec!["specialist-brief".to_string()]
    );

    // 1) Plain resume of the lead-opened specialist while lead row still exists must keep `specialist-brief`.
    let conv_id = crate::store::new_id().unwrap();
    if let Some(mut pty) = core.entries.get_mut(&spec_sess.id).unwrap().pty.take() {
        let _ = pty.stop();
    }
    {
        let entry = core.entries.get_mut(&spec_sess.id).unwrap();
        entry.meta.agent_session_id = Some(conv_id.clone());
        entry.meta.state = SessionState::Exited;
    }
    let resumed_launch = core
        .launch(StartSession {
            resume: Some(conv_id),
            ..claude_start(&proj, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(
        resumed_launch.effective_grants.as_ref().unwrap().skills,
        vec!["specialist-brief".to_string()],
        "plain resume of lead-opened teammate must keep its own skills while lead row still exists"
    );

    // 2) Add `skill-b` after specialist launched; hand-off while lead row still exists must keep
    //    `["specialist-brief"]` (NOT intersected with lead's `["lead-plan"]` -> `[]`, and NOT gaining `skill-b`).
    bot_skills::write_skill(
        &home,
        &spec_id,
        "skill-b",
        "---\nname: skill-b\ndescription: Added after launch\n---\nbody b\n",
    )
    .unwrap();
    let (_, target) = core
        .handoff_target(&spec_sess.id, AgentKind::Codex, None, (None, None))
        .unwrap();
    let Err(handoff_launch) = target else {
        panic!("expected new Codex hand-off launch");
    };
    let handoff_launch = handoff_launch.prepare().unwrap();
    assert_eq!(
        handoff_launch.effective_grants.as_ref().unwrap().skills,
        vec!["specialist-brief".to_string()],
        "hand-off of lead-opened teammate must keep recorded own skills without widening to skill-b"
    );

    core.close(&lead_sess.id, true, false).unwrap();
}

#[test]
fn explicit_no_mcp_on_unproved_non_home_acp_is_refused() {
    let home = scratch("acp-no-mcp-refused");
    let proj = scratch("acp-no-mcp-proj");
    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/acp/fake_agent.py"
    );
    let log = home.join("agent.log").display().to_string();
    fs::write(
        home.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [{fake:?}, {log:?}]\nenv = []\n"
        ),
    )
    .unwrap();
    let hash = crate::approval::agent_status(&home, "fake").unwrap().hash;
    crate::approval::grant_agent(&home, "fake", &hash).unwrap();

    let core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            permission_mode: None,
            account: None,
            kind: AgentKind::Acp,
            project: proj.to_path_buf(),
            worktree: false,
            label: "fake".into(),
            args: vec!["fake".into(), crate::api::NO_MCP_ARG.into()],
            model: None,
            effort: None,
            resume: None,
        })
        .owner_start();
    let err = match launch.prepare() {
        Ok(_) => panic!("explicit --no-mcp on unproved non-Home ACP must fail closed"),
        Err(err) => err,
    };
    assert!(
        err.contains("--no-mcp") && err.contains("not proved"),
        "expected clear --no-mcp ACP refusal, got: {err}"
    );
}

#[test]
fn unproved_acp_side_chat_outside_home_receives_zero_mcp_servers() {
    let home = scratch("acp-side-chat-zero-mcp");
    let proj = scratch("acp-side-chat-proj");
    setup_fake_acp(&home, "unproved-acp");
    crate::extensions::mcp_add_scoped(
        &home,
        "proj_sealed",
        &["/usr/bin/true".into()],
        Some(&proj),
        false,
    )
    .unwrap();

    let core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            permission_mode: None,
            account: None,
            kind: AgentKind::Acp,
            project: proj.to_path_buf(),
            worktree: false,
            label: "side".into(),
            args: vec![
                "unproved-acp".into(),
                crate::api::SIDE_CHAT_ARG.into(),
                crate::api::READ_ONLY_ARG.into(),
            ],
            model: None,
            effort: None,
            resume: None,
        })
        .owner_start()
        .prepare()
        .expect("unproved ACP side chat outside Home must prepare cleanly");
    let grants = launch
        .effective_grants
        .as_ref()
        .expect("prepared launch has effective_grants");
    assert!(
        grants.mcp_servers.is_empty(),
        "unproved ACP side chat outside Home must receive zero delivered MCP servers, got: {:?}",
        grants.mcp_servers
    );
}

#[test]
fn non_private_template_acp_bot_outside_home_does_not_fail_with_no_mcp_refusal() {
    let home = scratch("acp-non-private-template-bot");
    let proj = scratch("acp-non-private-template-proj");
    setup_fake_acp(&home, "unproved-acp");
    crate::extensions::mcp_add_scoped(
        &home,
        "proj_sealed",
        &["/usr/bin/true".into()],
        Some(&proj),
        false,
    )
    .unwrap();

    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "TemplateAcp".into(),
                job: "Assists in project.".into(),
                kind: AgentKind::Acp,
                model: None,
                effort: None,
                project: Some(proj.to_path_buf()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: Some("unproved-acp".into()),
            },
        )
        .unwrap();
    let bot_id = saved
        .into_iter()
        .find(|t| t.name == "TemplateAcp")
        .unwrap()
        .id;
    save_reach(&home, &bot_id, crate::caps::Reach::default()).unwrap();

    let core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            permission_mode: None,
            account: None,
            kind: AgentKind::Acp,
            project: proj.to_path_buf(),
            worktree: false,
            label: "TemplateAcp".into(),
            args: vec!["unproved-acp".into()],
            model: None,
            effort: None,
            resume: None,
        })
        .owner_start();
    let launch = crate::team::reach::apply_to_launch(&home, &bot_id, launch).unwrap();
    let prepared = launch
        .prepare()
        .expect("private=false template ACP bot without explicit --no-mcp must not be refused");
    let grants = prepared
        .effective_grants
        .as_ref()
        .expect("prepared launch has effective_grants");
    assert!(
        grants.mcp_servers.is_empty(),
        "private=false template ACP bot must still drop sealed MCP servers, got: {:?}",
        grants.mcp_servers
    );
}
