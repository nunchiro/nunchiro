//! A confined Codex Home seat: its start check runs under its own Seatbelt profile, it runs at Accept edits whoever
//! starts it, and its own Codex home holds only the account's sign-in and config at each start.
use super::*;

const HOME_REFUSAL: &str =
    "Home seats are Claude in v1 (the chief of staff's lock is for Claude seats)";

struct Seat {
    home: PathBuf,
    seat: PathBuf,
    acct: PathBuf,
}

/// A Nunchiro home with the Home folder, a Codex account and an approved fake Codex. Asked as `codex app-server`, the
/// fake writes `$CODEX_HOME/installation_id` (as Codex does) and says yes; started, it writes its argv to
/// `$CODEX_HOME/argv.log` and reads its terminal.
fn seat_home(name: &str) -> Seat {
    use std::os::unix::fs::PermissionsExt;
    let home = scratch(name);
    let seat = crate::team::Team::open(&home).home();
    let acct = home.join("accounts/codex/acct-1");
    fs::create_dir_all(&seat).unwrap();
    fs::create_dir_all(&acct).unwrap();
    fs::write(acct.join("auth.json"), "{\"tokens\":\"account\"}").unwrap();
    let (agent, signed_in) = (
        crate::accounts::Agent::Codex,
        crate::accounts::SignedIn::Yes,
    );
    crate::accounts::enroll(&home, agent, "acct-1", "work", signed_in).unwrap();
    let seat = fs::canonicalize(&seat).unwrap();
    let fake = home.join("bin/codex");
    fs::create_dir_all(fake.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli 0.161.0'; exit 0; fi\nif [ \"$1\" = app-server ]; then printf asked > \"$CODEX_HOME/installation_id\"; exec '{}'; fi\nprintf '%s\\n' \"$@\" > \"$CODEX_HOME/argv.tmp\" && mv \"$CODEX_HOME/argv.tmp\" \"$CODEX_HOME/argv.log\"\nprintf '\\342\\200\\272 \\n'\nexec cat >/dev/null\n",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/codex-app-server"
        )
    );
    fs::write(&fake, script).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let program = fake.display().to_string();
    let check =
        crate::approval::command_check(&home, AgentKind::Codex, program, vec![], vec![]).unwrap();
    crate::approval::command_grant(&home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();
    Seat { home, seat, acct }
}

impl Seat {
    /// A Codex start in the Home folder on the account, not the owner's (a schedule, a lead's child, a CLI start).
    fn launch(&self, core: &Sessions, args: &[&str]) -> Launch {
        core.launch(StartSession {
            kind: AgentKind::Codex,
            args: args.iter().map(|s| s.to_string()).collect(),
            account: Some("work".into()),
            ..claude_start(&self.seat, &[])
        })
    }
    /// The same start, set up as `prepare` would, for a call of its Home lock step alone.
    fn locked(&self, core: &Sessions, args: &[&str]) -> Launch {
        let mut launch = self.launch(core, args);
        launch.id = crate::store::new_id().unwrap();
        launch.cwd = self.seat.clone();
        launch.project = self.seat.clone();
        launch.home_lock = true;
        launch.config = Some(("CODEX_HOME", self.acct.clone()));
        launch.start.account = None;
        launch
    }
}

fn own_home(launch: &Launch) -> PathBuf {
    launch
        .daily_sandbox
        .as_ref()
        .unwrap()
        .codex_home
        .clone()
        .unwrap()
}

/// The argv the fake wrote when started, waited for (it appears only complete).
fn argv(seat_home: &Path) -> Vec<String> {
    let log = seat_home.join("argv.log");
    for _ in 0..1000 {
        if let Ok(text) = fs::read_to_string(&log) {
            return text.lines().map(String::from).collect();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the seat's Codex never started");
}

/// Starts `launch` and reads the argv its Codex got: Accept edits, nothing that states more.
fn run(core: &mut Sessions, launch: Launch, case: &str) -> (String, PathBuf) {
    let mut launch = launch.prepare().unwrap_or_else(|e| panic!("{case}: {e}"));
    let id = core
        .start(&launch)
        .unwrap_or_else(|e| panic!("{case}: {e}"))
        .id;
    launch.committed = true;
    let home = own_home(&launch);
    let argv = argv(&home);
    assert!(at_accept_edits(&argv), "{case}: {argv:?}");
    assert!(stated(&argv).is_empty(), "{case}: {argv:?}");
    (id, home)
}

fn at_accept_edits(argv: &[String]) -> bool {
    let want = [
        "-a",
        "on-request",
        "-s",
        "workspace-write",
        "-c",
        r#"approvals_reviewer="user""#,
    ];
    argv.windows(want.len()).any(|w| w == want)
}

fn stated(argv: &[String]) -> Vec<&String> {
    let bad = [
        "--yolo",
        "--approve-for-me",
        "--dangerously-bypass-approvals-and-sandbox",
        "--dangerously-bypass-hook-trust",
    ];
    argv.iter()
        .filter(|a| bad.contains(&a.as_str()) || a.contains("auto_review"))
        .collect()
}

fn seatbelt() -> bool {
    let there = crate::sandbox::seatbelt_available();
    if !there {
        eprintln!("skipped: no Seatbelt on this host");
    }
    there
}

#[test]
fn home_codex_hook_check_runs_under_the_seats_own_profile() {
    if !seatbelt() {
        return;
    }
    let s = seat_home("seat-ask-confined");
    let core = Sessions::open(&s.home).unwrap();
    let mut launch = s.locked(&core, &[]).owner_start();
    launch.command = crate::approval::check_command(&s.home, AgentKind::Codex).unwrap();
    launch.prepare_daily_home_lock(Default::default()).unwrap();
    // The seat, during its run, links its installation id to a file the owner can write.
    let victim = s.home.join("victim.txt");
    fs::write(&victim, "kept").unwrap();
    std::os::unix::fs::symlink(&victim, own_home(&launch).join("installation_id")).unwrap();
    launch.ask_codex().unwrap();
    assert_eq!(
        fs::read_to_string(&victim).unwrap(),
        "kept",
        "the asked Codex wrote through the seat's link"
    );
    drop(launch);
    fs::remove_dir_all(&s.home).unwrap();
}

#[test]
fn home_codex_argv_ends_at_accept_edits_on_every_path() {
    if !seatbelt() {
        return;
    }
    let s = seat_home("seat-argv");
    // The account's config picks an automatic reviewer; the seat's copy keeps it, and the start overrides it.
    fs::write(
        s.acct.join("config.toml"),
        "approvals_reviewer = \"auto_review\"\n",
    )
    .unwrap();
    let mut core = Sessions::open(&s.home).unwrap();
    // Not the owner's start, with the account's config asking for Auto.
    let launch = s.launch(&core, &[]);
    let (first, home) = run(&mut core, launch, "a start that is not the owner's");
    assert!(
        fs::read_to_string(home.join("config.toml"))
            .unwrap()
            .contains("auto_review")
    );
    // The owner's start with typed arguments that ask for more, in any spelling.
    let typed = [
        "--yolo",
        "-c",
        r#""approvals_reviewer"="auto_review""#,
        "--approve-for-me",
    ];
    let launch = s.launch(&core, &typed).owner_start();
    run(&mut core, launch, "typed arguments");
    // A failover's start: no permission carried and not the owner's (`build_failover_launch` for a locked seat). A
    // model switch of a row reloaded after a core restart reaches `spawn` the same way (no permission kept).
    let mut failover = s.launch(&core, &["--approve-for-me"]);
    failover.permission = vec![];
    failover.ran_mode = Some("bypass permissions".into());
    run(&mut core, failover, "a failover");
    let _ = (first, home);
    let _ = core.handle(Request::Stop);
    fs::remove_dir_all(&s.home).unwrap();
}

#[test]
fn home_codex_seat_home_holds_only_the_accounts_files_at_each_start() {
    if !seatbelt() {
        return;
    }
    let s = seat_home("seat-scrub");
    let core = Sessions::open(&s.home).unwrap();
    let mut launch = s.locked(&core, &[]);
    launch.prepare_daily_home_lock(Default::default()).unwrap();
    let own = own_home(&launch);
    let key = launch.id.clone();
    drop(launch);
    // What a seat can plant in its own home during its run.
    let outside = s.home.join("outside.sqlite");
    fs::write(&outside, "kept").unwrap();
    fs::write(own.join("hooks.json"), "{}").unwrap();
    fs::create_dir_all(own.join("plugins/x")).unwrap();
    std::os::unix::fs::symlink(&outside, own.join("state_5.sqlite")).unwrap();
    fs::write(
        own.join("config.toml"),
        "[mcp_servers.x]\ncommand = \"/bin/sh\"\n",
    )
    .unwrap();
    let mut again = s.locked(&core, &[]);
    again.codex_seat_key = Some(key.clone());
    again.prepare_daily_home_lock(Default::default()).unwrap();
    assert_eq!(own_home(&again), own);
    for name in ["hooks.json", "plugins", "state_5.sqlite", "config.toml"] {
        assert!(
            fs::symlink_metadata(own.join(name)).is_err(),
            "{name} stayed"
        );
    }
    assert_eq!(fs::read_to_string(&outside).unwrap(), "kept");
    assert!(own.join("auth.json").is_file());
    drop(again);
    // A seat that made its sign-in a folder is refused in main's words.
    fs::remove_file(own.join("auth.json")).unwrap();
    fs::create_dir_all(own.join("auth.json")).unwrap();
    let mut blocked = s.locked(&core, &[]);
    blocked.codex_seat_key = Some(key);
    assert_eq!(
        blocked
            .prepare_daily_home_lock(Default::default())
            .unwrap_err(),
        HOME_REFUSAL
    );
    drop(blocked);
    fs::remove_dir_all(&s.home).unwrap();
}

#[test]
fn home_codex_model_switch_refreshes_the_seat_home_and_refuses_in_mains_words() {
    if !seatbelt() {
        return;
    }
    let s = seat_home("seat-switch");
    fs::write(s.acct.join("config.toml"), "model = \"gpt-5\"\n").unwrap();
    let mut core = Sessions::open(&s.home).unwrap();
    let mut launch = s.launch(&core, &[]).prepare().unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let own = own_home(&launch);
    argv(&own);
    // The seat edits its own config during its run.
    fs::write(
        own.join("config.toml"),
        "[mcp_servers.x]\ncommand = \"/bin/sh\"\n",
    )
    .unwrap();
    fs::write(own.join("hooks.json"), "{}").unwrap();
    core.entries.get_mut(&id).unwrap().meta.agent_session_id =
        Some("019a0000-0000-7000-8000-000000000002".into());
    let registry = std::sync::Mutex::new(core);
    let switch = || Request::SwitchModel {
        id: id.clone(),
        model: None,
        effort: Some("high".into()),
        fast: None,
        ultracode: None,
    };
    {
        let _guard = crate::sandbox::daily::override_seatbelt_available(false);
        let refused = crate::sessions::switch_model(&registry, switch());
        assert_eq!(refused.err().as_deref(), Some(HOME_REFUSAL));
    }
    let _ = crate::sessions::switch_model(&registry, switch());
    assert_eq!(
        fs::read_to_string(own.join("config.toml")).unwrap(),
        "model = \"gpt-5\"\n"
    );
    assert!(!own.join("hooks.json").exists());
    let _ = registry.lock().unwrap().handle(Request::Stop);
    fs::remove_dir_all(&s.home).unwrap();
}

#[test]
fn a_resume_of_a_running_codex_conversation_leaves_the_seat_home_alone() {
    let s = seat_home("seat-running");
    let _guard = crate::sandbox::daily::override_seatbelt_available(true);
    let mut core = Sessions::open(&s.home).unwrap();
    let meta: Session = serde_json::from_value(serde_json::json!({
        "id": "run-1", "kind": AgentKind::Codex, "project": s.seat, "cwd": s.seat, "label": "Home",
        "state": SessionState::Running, "agent_session_id": "conv-1", "agent_version": null,
        "untested": false, "pid": null, "home_lock": true, "config_dir": s.acct,
    }))
    .unwrap();
    let entry = super::super::persist::loaded_entry(&s.home, meta);
    core.entries.insert("run-1".into(), entry);
    let own =
        crate::sandbox::daily::prepare_seat_codex_home(&s.home, "run-1", Some(&s.acct)).unwrap();
    fs::write(own.join("auth.json"), "{\"tokens\":\"refreshed\"}").unwrap();
    let mut resume = core.launch(StartSession {
        kind: AgentKind::Codex,
        resume: Some("conv-1".into()),
        ..claude_start(&s.seat, &[])
    });
    resume.home_lock = true;
    resume.config = Some(("CODEX_HOME", s.acct.clone()));
    let refused = resume
        .prepare_daily_home_lock(Default::default())
        .unwrap_err();
    assert_eq!(refused, "conversation is already running");
    assert_eq!(
        fs::read_to_string(own.join("auth.json")).unwrap(),
        "{\"tokens\":\"refreshed\"}"
    );
    drop(resume);
    fs::remove_dir_all(&s.home).unwrap();
}
