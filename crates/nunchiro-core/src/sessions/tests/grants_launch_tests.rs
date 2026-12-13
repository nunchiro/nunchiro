//! Launch grants resolver integration tests: fail-closed ACP Home isolation (new + resumed),
//! opt-in Home connector clamp, per-seat Codex CODEX_HOME stripping, and lean skill index +
//! seat-scoped `nunchiro skill get` hook allow-listing.
use super::*;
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

    let l_opt = launch_for(&core, &opted_private);
    let g_opt = l_opt.effective_grants.as_ref().unwrap();
    assert!(g_opt.home_connectors);
    assert_eq!(g_opt.native_mcp, NativeMcp::Inherit);
    assert_eq!(g_opt.mcp_servers, vec!["vault-home"]);
    assert!(
        !l_opt
            .permission
            .contains(&"--strict-mcp-config".to_string())
    );

    // Starting the seat exposes read-only `effective_grants` on the Session snapshot.
    let started = core.start(&l_opt).unwrap();
    let crate::api::Reply::Snapshot { sessions, .. } =
        core.snapshot(&crate::queue::view::Device::MAC).unwrap()
    else {
        panic!("expected Snapshot reply");
    };
    let snap = sessions
        .into_iter()
        .find(|s| s.id == started.id)
        .expect("started session in snapshot");
    assert_eq!(snap.effective_grants.as_ref(), Some(g_opt));
    core.close(&started.id, true, false).unwrap();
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
