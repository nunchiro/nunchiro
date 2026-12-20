//! End-to-end ACP `mcpServers` wiring tests: granted sealed MCP servers are forwarded on
//! `session/new` and `session/load`, while ungranted, other-project, and non-opted-in Home
//! servers are excluded (default-deny).
use super::*;
use crate::acp::isolation::{BEHAVIORAL_CANARY_PROOF, identify_variant, record_probe_verdict};
use crate::api::NativeMcp;
use crate::caps::Reach;
use crate::team::grants::BotGrants;
use std::sync::atomic::{AtomicU64, Ordering};

fn acp_home(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "nunchiro-acp-mcp-e2e-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let base = fs::canonicalize(&base).unwrap();
    let home = base.join("home");
    let proj_a = base.join("proj-a");
    let proj_b = base.join("proj-b");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();
    (home, proj_a, proj_b)
}

fn fake_agent_py() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py")
}

fn approve_fake_acp(home: &Path, name: &str, log: &Path, extra: &[&str]) {
    let mut args = vec![
        fake_agent_py().display().to_string(),
        log.display().to_string(),
    ];
    args.extend(extra.iter().map(|s| (*s).to_string()));
    let toml = format!(
        "[[agent]]\nname = {name:?}\ncommand = \"/usr/bin/python3\"\nargs = {args:?}\nenv = []\n"
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(home, name).unwrap();
    crate::approval::grant_agent(home, name, &view.hash).unwrap();
}

fn wait_step(core: &mut Sessions, mut cond: impl FnMut(&mut Sessions) -> bool, what: &str) {
    for _ in 0..250 {
        core.refresh().unwrap();
        if cond(core) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

fn logged_methods(log: &Path, method: &str) -> Vec<serde_json::Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["method"] == method)
        .collect()
}

#[test]
fn acp_session_new_and_load_pass_only_granted_mcp_servers() {
    let (home, proj_a, proj_b) = acp_home("new-and-load");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "demo-acp", &log, &["load"]);

    // Seed sealed servers: one valid for proj_a, one unresolvable for proj_a (must be dropped
    // from both ACP mcpServers and exposed effective_grants), one for proj_b, and one home_only.
    crate::extensions::mcp_add_scoped(
        &home,
        "alpha-tools",
        &["/bin/echo".into(), "--alpha".into()],
        Some(&proj_a),
        false,
    )
    .unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "alpha-missing",
        &["nunchiro-nonexistent-mcp-bin-xyz".into()],
        Some(&proj_a),
        false,
    )
    .unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "beta-only",
        &["/bin/echo".into(), "--beta".into()],
        Some(&proj_b),
        false,
    )
    .unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "home-vault",
        &["/bin/echo".into(), "--home".into()],
        None,
        true,
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: proj_a.clone(),
            worktree: false,
            label: "acp-new".into(),
            args: vec!["demo-acp".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let first = core.start(&launch).unwrap();
    assert_eq!(
        first.effective_grants.as_ref().unwrap().mcp_servers,
        vec!["alpha-tools".to_string()]
    );
    assert_eq!(
        core.entries[&first.id]
            .meta
            .effective_grants
            .as_ref()
            .unwrap()
            .mcp_servers,
        vec!["alpha-tools".to_string()]
    );

    wait_step(
        &mut core,
        |c| c.entries[&first.id].meta.agent_session_id.is_some(),
        "initial session/new ready",
    );
    let conv_id = core.entries[&first.id]
        .meta
        .agent_session_id
        .clone()
        .unwrap();

    // Attach non-default placed_by provenance and verify ACP resume (`session/load`) preserves it.
    let expected_placed = crate::api::PlacedBy {
        rule: "project_pinned".into(),
        reason: Some("pinned to local".into()),
    };
    core.entries.get_mut(&first.id).unwrap().meta.placed_by = Some(expected_placed.clone());
    assert_eq!(
        crate::sessions::spawn::prior_placed_by(&core.entries, std::slice::from_ref(&first.id)),
        Some(expected_placed.clone())
    );

    let opened = logged_methods(&log, "session/new");
    assert_eq!(opened.len(), 1);
    assert_eq!(
        opened[0]["params"]["mcpServers"],
        serde_json::json!([{
            "name": "alpha-tools",
            "command": "/bin/echo",
            "args": ["--alpha"],
            "env": [],
        }])
    );

    // Stop the first run and resume via `session/load`: the same granted server is wired cleanly.
    core.close_now(&first.id, true).unwrap();
    let resume_launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: proj_a.clone(),
            worktree: false,
            label: "acp-load".into(),
            args: vec!["demo-acp".into()],
            model: None,
            effort: None,
            resume: Some(conv_id.clone()),
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let resumed = core.start(&resume_launch).unwrap();
    assert_eq!(
        resumed.effective_grants.as_ref().unwrap().mcp_servers,
        vec!["alpha-tools".to_string()]
    );
    assert_eq!(
        core.entries[&resumed.id]
            .meta
            .effective_grants
            .as_ref()
            .unwrap()
            .mcp_servers,
        vec!["alpha-tools".to_string()]
    );
    assert_eq!(
        resumed.placed_by.as_ref(),
        Some(&expected_placed),
        "ACP session/load resume must preserve placed_by from the prior run"
    );
    wait_step(
        &mut core,
        |c| {
            c.entries
                .get(&resumed.id)
                .is_some_and(|e| e.meta.agent_session_id.as_deref() == Some(conv_id.as_str()))
        },
        "resumed session/load ready",
    );

    let loaded = logged_methods(&log, "session/load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0]["params"]["mcpServers"],
        serde_json::json!([{
            "name": "alpha-tools",
            "command": "/bin/echo",
            "args": ["--alpha"],
            "env": [],
        }])
    );

    core.close_now(&resumed.id, true).unwrap();
    let _ = fs::remove_dir_all(home.parent().unwrap());
}

#[test]
fn acp_home_bot_default_deny_excludes_ungranted_home_servers() {
    let (home, _, _) = acp_home("home-default-deny");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();

    use std::os::unix::fs::PermissionsExt;
    let local_agent = seat.join("fake-acp.sh");
    fs::write(
        &local_agent,
        "#!/bin/sh\n\
         while IFS= read -r line; do\n\
           case \"$line\" in\n\
             *'\"method\":\"initialize\"'*)\n\
               printf '{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"loadSession\":true}}}\\n'\n\
               ;;\n\
             *'\"method\":\"session/new\"'*)\n\
               printf '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"sessionId\":\"home-acp-sess-1\",\"configOptions\":[]}}\\n'\n\
               esc=$(printf '%s' \"$line\" | /usr/bin/sed 's/\\\\/\\\\\\\\/g; s/\"/\\\\\"/g')\n\
               printf '{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"home-acp-sess-1\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"%s\"}}}}\\n' \"$esc\"\n\
               printf '{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"sessionId\":\"home-acp-sess-1\",\"update\":{\"sessionUpdate\":\"agent_thought_chunk\",\"content\":{\"type\":\"text\",\"text\":\"done\"}}}}\\n'\n\
               ;;\n\
           esac\n\
         done\n",
    )
    .unwrap();
    fs::set_permissions(&local_agent, fs::Permissions::from_mode(0o755)).unwrap();
    let toml = format!(
        "[[agent]]\nname = \"home-acp\"\ncommand = \"/bin/sh\"\nargs = [{:?}]\nenv = []\n",
        local_agent.display().to_string()
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(&home, "home-acp").unwrap();
    crate::approval::grant_agent(&home, "home-acp", &view.hash).unwrap();

    // Record behavioral isolation proof for this fake runtime so locked Home ACP can launch.
    let variant = identify_variant(&home, "home-acp");
    record_probe_verdict(&home, &variant, true, vec![], BEHAVIORAL_CANARY_PROOF).unwrap();

    let wait_opened = |core: &mut Sessions, sid: &str| -> serde_json::Value {
        let mut captured = None;
        wait_step(
            core,
            |c| {
                let text = c
                    .acp_chat(sid, None, None)
                    .and_then(Result::ok)
                    .and_then(|page| {
                        page.events
                            .into_iter()
                            .find_map(|e| e.data["text"].as_str().map(str::to_string))
                    });
                if let Some(t) = text
                    && let Ok(v) = serde_json::from_str::<serde_json::Value>(&t)
                {
                    captured = Some(v);
                    return true;
                }
                false
            },
            "echoed session/new payload",
        );
        captured.unwrap()
    };

    crate::extensions::mcp_add_scoped(
        &home,
        "home-granted",
        &["/bin/echo".into(), "--granted".into()],
        None,
        true,
    )
    .unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "home-ungranted",
        &["/bin/echo".into(), "--secret".into()],
        None,
        true,
    )
    .unwrap();

    let add_bot = |name: &str, grants: Option<&BotGrants>| -> String {
        let team = crate::team::Team::open(&home);
        let list = team
            .save(
                None,
                crate::team::Teammate {
                    id: String::new(),
                    name: name.into(),
                    job: "Handles Home tasks".into(),
                    kind: AgentKind::Acp,
                    model: None,
                    effort: None,
                    project: Some(seat.clone()),
                    lead: false,
                    level: None,
                    level_max: None,
                    next_level: None,
                    agent: Some("home-acp".into()),
                },
            )
            .unwrap();
        let bot = list.into_iter().find(|t| t.name == name).unwrap();
        crate::team::reach::save(
            &home,
            &bot.id,
            Reach {
                private: true,
                web: crate::caps::WebReach::None,
                hands: false,
            },
        )
        .unwrap();
        if let Some(g) = grants {
            crate::team::grants::save(&home, &bot.id, g).unwrap();
        }
        bot.id
    };
    let quiet_bot_id = add_bot("QuietAcp", None);
    let opted_bot_id = add_bot(
        "OptedAcp",
        Some(&BotGrants {
            mcp: vec!["home-granted".into(), "not-sealed".into()],
            native_mcp: Some(NativeMcp::Off),
            home_connectors: false,
        }),
    );

    let mut core = Sessions::open(&home).unwrap();

    // 1) Quiet bot without grants.json receives empty `mcpServers: []` (default-deny).
    let mut l_quiet = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: seat.clone(),
            worktree: false,
            label: "quiet-acp".into(),
            args: vec!["home-acp".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start();
    l_quiet.teammate = Some(quiet_bot_id);
    let l_quiet = l_quiet.prepare().unwrap();
    let s_quiet = core.start(&l_quiet).unwrap();
    assert!(
        s_quiet
            .effective_grants
            .as_ref()
            .unwrap()
            .mcp_servers
            .is_empty()
    );
    assert!(
        core.entries[&s_quiet.id]
            .meta
            .effective_grants
            .as_ref()
            .unwrap()
            .mcp_servers
            .is_empty()
    );
    let quiet_opened = wait_opened(&mut core, &s_quiet.id);
    assert_eq!(quiet_opened["params"]["mcpServers"], serde_json::json!([]));
    core.close_now(&s_quiet.id, true).unwrap();

    // 2) Opted-in bot receives ONLY `home-granted`, never `home-ungranted` or `not-sealed`.
    let mut l_opted = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: seat.clone(),
            worktree: false,
            label: "opted-acp".into(),
            args: vec!["home-acp".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start();
    l_opted.teammate = Some(opted_bot_id);
    let l_opted = l_opted.prepare().unwrap();
    let s_opted = core.start(&l_opted).unwrap();
    assert_eq!(
        s_opted.effective_grants.as_ref().unwrap().mcp_servers,
        vec!["home-granted".to_string()]
    );
    assert_eq!(
        core.entries[&s_opted.id]
            .meta
            .effective_grants
            .as_ref()
            .unwrap()
            .mcp_servers,
        vec!["home-granted".to_string()]
    );
    let opted_opened = wait_opened(&mut core, &s_opted.id);
    assert_eq!(
        opted_opened["params"]["mcpServers"],
        serde_json::json!([{
            "name": "home-granted",
            "command": "/bin/echo",
            "args": ["--granted"],
            "env": [],
        }])
    );
    core.close_now(&s_opted.id, true).unwrap();
    let _ = fs::remove_dir_all(home.parent().unwrap());
}

#[test]
fn problem_fix_restart_preserves_placed_by_even_without_resume_id() {
    restart_owner_tab(false);
}

#[test]
fn problem_fix_on_owner_tab_uses_tab_admission_and_is_never_refused_at_cap() {
    restart_owner_tab(true);
}

fn restart_owner_tab(at_cap: bool) {
    let (home, proj_a, _) = acp_home("problem-fix-placed");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "demo-acp", &log, &[]);

    let mut core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: proj_a.clone(),
            worktree: false,
            label: "restart-me".into(),
            args: vec!["demo-acp".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let first = core.spawn_acp(&launch).unwrap();
    let expected = crate::api::PlacedBy {
        rule: "named".into(),
        reason: Some("selected machine".into()),
    };
    {
        let entry = core.entries.get_mut(&first.id).unwrap();
        entry.args = Some(vec!["demo-acp".into()]);
        entry.meta.placed_by = Some(expected.clone());
        entry.meta.state = SessionState::Exited;
        entry.meta.agent_session_id = None;
        entry.meta.problem = Some(crate::problems::Problem {
            case: crate::problems::Case::Unexpected,
            cause: "Agent stopped".into(),
            reset: None,
            details: String::new(),
        });
        if let Some(mut acp) = entry.acp.take() {
            acp.stop();
        }
    }
    core.save().unwrap();

    let reg = std::sync::Mutex::new(core);
    if at_cap {
        let mut config = crate::machines::meta::load(&home).unwrap();
        config.this_mac.max_workers = Some(1);
        crate::machines::meta::save(&home, &config).unwrap();
        reg.lock().unwrap().reserve_worker_slot(Some(1)).unwrap();
    }
    let reply = crate::sessions::handoff_acp::problem_fix(
        &reg,
        None,
        &first.id,
        crate::problems::Fix::Restart,
    )
    .expect("problem_fix restart succeeds");
    let Reply::Started { session, .. } = reply else {
        panic!("expected Reply::Started");
    };
    assert!(session.start_receipt.is_none() && session.parent.is_none());
    assert!(!home.join("place-starts.json").exists());
    assert_eq!(
        session.placed_by.as_ref(),
        Some(&expected),
        "problem_fix restart must preserve placed_by from the restarted session"
    );
    let mut core = reg.into_inner().unwrap();
    assert_eq!(
        core.entries[&session.id].meta.placed_by.as_ref(),
        Some(&expected)
    );
    core.close_now(&session.id, true).unwrap();
    let _ = fs::remove_dir_all(home.parent().unwrap());
}
