//! A confined Codex Home seat: its start check runs under its own Seatbelt profile, it runs at Accept edits whoever
//! starts it, and its own Codex home holds only the account's sign-in and config at each start.
use super::*;

const HOME_REFUSAL: &str =
    "Home seats are Claude in v1 (the chief of staff's lock is for Claude seats)";

struct Seat {
    home: ScratchDir,
    seat: PathBuf,
    acct: PathBuf,
}

/// A Nunchiro home with the Home folder, a Codex account and an approved fake Codex. Asked as `codex app-server`, the
/// fake writes `$CODEX_HOME/installation_id` (as Codex does) and says yes; started, it writes its argv to
/// `$CODEX_HOME/argv.log`, draws Codex's empty input box and waits. A first run (not a resume) keeps planting a
/// `hooks.json` in its own Codex home until it stops, as a seat could.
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
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli 0.161.0'; exit 0; fi\nif [ \"$1\" = app-server ]; then printf asked > \"$CODEX_HOME/installation_id\"; exec '{}'; fi\nprintf '%s\\n' \"$@\" > \"$CODEX_HOME/argv.tmp\" && mv \"$CODEX_HOME/argv.tmp\" \"$CODEX_HOME/argv.log\"\nprintf '\\342\\200\\272 \\n\\n  fake \\302\\267 ok\\n'\ncase \" $* \" in *\" resume \"*) while :; do sleep 1; done ;; esac\nwhile :; do printf {{}} 2>/dev/null > \"$CODEX_HOME/hooks.json\"; sleep 0.05; done\n",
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
    let start = std::time::Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(&log) {
            return text.lines().map(String::from).collect();
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "the seat's Codex never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Waits until the Codex fixture has drawn its input box and the observer is caught up.
fn wait_for_codex_composer(core: &mut Sessions, id: &str) {
    let start = std::time::Instant::now();
    loop {
        core.observe().unwrap();
        let entry = &core.entries[id];
        let screen = entry.observer.screen.text();
        if !entry.observer.behind
            && crate::sessions::screen::composer(&screen, AgentKind::Codex).is_some()
        {
            return;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "timed out waiting for Codex input box (behind={}); screen={screen:?}",
            entry.observer.behind
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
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
    launch.committed = true; // as a started seat's: its home stays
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
    let switch = || {
        Request::Session(crate::api::SessionReq::SwitchModel {
            id: id.clone(),
            model: None,
            effort: Some("high".into()),
            fast: None,
            ultracode: None,
        })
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

/// A fake Codex that runs a `-c` hook only when `hooks.state` trusts it by Codex's own hash (sha256 of the hook's
/// identity as sorted JSON, as Codex 0.174.0 computes it) or under `--dangerously-bypass-hook-trust`. Asked as
/// `codex app-server`, it lists each hook with that trust; started, it writes its argv and, when its SessionStart
/// hook is trusted, the hook's command to `$CODEX_HOME/session_start.json`.
const TRUSTING_CODEX: &str = r##"import hashlib, json, os, re, sys, tomllib
args = sys.argv[1:]
if args[:1] == ["--version"]:
    print("codex-cli 0.174.0")
    sys.exit(0)
values = [args[i + 1] for i, a in enumerate(args[:-1]) if a == "-c"]
state, groups = {}, []
for v in values:
    key, _, val = v.partition("=")
    if key == "hooks.state":
        state = tomllib.loads("v = " + val)["v"]
    elif key.startswith("hooks."):
        groups.append((re.sub(r"(?<!^)([A-Z])", r"_\1", key[6:]).lower(), tomllib.loads("v = " + val)["v"]))
bypass = "--dangerously-bypass-hook-trust" in args
hooks = []
for event, listed in groups:
    for g, group in enumerate(listed):
        for n, handler in enumerate(group["hooks"]):
            ident = {"event_name": event, "hooks": [{"async": False, "command": handler["command"], "timeout": handler["timeout"], "type": "command"}]}
            if "matcher" in group:
                ident["matcher"] = group["matcher"]
            digest = "sha256:" + hashlib.sha256(json.dumps(ident, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
            key = "/<session-flags>/config.toml:%s:%d:%d" % (event, g, n)
            mark = state.get(key, {})
            trusted = bypass or (mark.get("trusted_hash") == digest and mark.get("enabled", True))
            hooks.append({"key": key, "enabled": True, "trustStatus": "trusted" if trusted else "untrusted", "command": handler["command"]})
def put(name, text):
    home = os.environ["CODEX_HOME"]
    with open(os.path.join(home, name + ".tmp"), "w") as f:
        f.write(text)
    os.replace(os.path.join(home, name + ".tmp"), os.path.join(home, name))
if args[:1] == ["app-server"]:
    for line in sys.stdin:
        asked = json.loads(line)
        answer = {1: {}, 2: {"data": [{"hooks": hooks}]}}.get(asked.get("id"))
        if answer is not None:
            print(json.dumps({"id": asked["id"], "result": answer}), flush=True)
    sys.exit(0)
put("argv.log", "\n".join(args) + "\n")
for hook in hooks:
    if hook["key"].endswith(":session_start:0:0") and hook["trustStatus"] == "trusted":
        put("session_start.json", json.dumps({"command": hook["command"]}))
sys.stdout.write("\N{SINGLE RIGHT-POINTING ANGLE QUOTATION MARK} \n\n  fake \N{MIDDLE DOT} ok\n")
sys.stdout.flush()
sys.stdin.read()
"##;

/// A python3 that has `tomllib` (3.11 or later), which the fake above needs.
fn python_with_tomllib() -> Option<String> {
    [
        "/opt/homebrew/bin/python3",
        "/usr/local/bin/python3",
        "/usr/bin/python3",
    ]
    .into_iter()
    .find(|p| {
        std::process::Command::new(p)
            .args(["-c", "import tomllib"])
            .output()
            .is_ok_and(|o| o.status.success())
    })
    .map(String::from)
}

/// Waits for `file` (written whole by a rename).
fn wait_file(file: &Path) -> Option<String> {
    for _ in 0..1000 {
        if let Ok(text) = fs::read_to_string(file) {
            return Some(text);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    None
}

#[test]
fn a_home_codex_seat_reports_its_conversation_through_its_trusted_hooks() {
    use std::os::unix::fs::PermissionsExt;
    if !seatbelt() {
        return;
    }
    let Some(python) = python_with_tomllib() else {
        eprintln!("skipped: no python3 with tomllib on this host");
        return;
    };
    let s = seat_home("seat-trust");
    // The core passes its hooks only when no Codex config above the folder could add others (`codex_hooks_exclusive`):
    // a `.codex` above this test home, such as a runner user's own ~/.codex, keeps them off for every start here.
    if !crate::sessions::codex_config::codex_hooks_exclusive(&s.seat, &s.seat, Some(&s.acct), None)
    {
        let found = s
            .seat
            .ancestors()
            .map(|p| p.join(".codex"))
            .find(|p| p.exists());
        eprintln!("skipped: the Codex config at {found:?} keeps Nunchiro's hooks off on this host");
        fs::remove_dir_all(&s.home).unwrap();
        return;
    }
    let fake = s.home.join("bin/codex");
    fs::write(&fake, format!("#!{python} -B -I\n{TRUSTING_CODEX}")).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let program = fake.display().to_string();
    let check =
        crate::approval::command_check(&s.home, AgentKind::Codex, program, vec![], vec![]).unwrap();
    crate::approval::command_grant(&s.home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();
    let mut core = Sessions::open(&s.home).unwrap();
    let mut launch = s.launch(&core, &[]).prepare().unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let own = own_home(&launch);
    assert!(stated(&argv(&own)).is_empty());
    let hook = wait_file(&own.join("session_start.json"))
        .expect("the seat's Codex did not trust Nunchiro's SessionStart hook");
    let command: serde_json::Value = serde_json::from_str(&hook).unwrap();
    let command = command["command"].as_str().unwrap();
    assert!(command.ends_with(" hook SessionStart"), "{hook}");
    // What that hook hands the core when it runs.
    let conversation = "019a0000-0000-7000-8000-000000000009";
    core.handle(Request::Session(crate::api::SessionReq::Hook {
        id: id.clone(),
        event: "SessionStart".into(),
        payload: serde_json::json!({"session_id": conversation}),
    }))
    .unwrap();
    let reported = core.entries[&id].meta.agent_session_id.clone();
    assert_eq!(reported.as_deref(), Some(conversation));
    let _ = core.handle(Request::Stop);
    fs::remove_dir_all(&s.home).unwrap();
}

#[test]
fn an_owner_start_with_approved_permission_arguments_runs_at_accept_edits() {
    if !seatbelt() {
        return;
    }
    let s = seat_home("seat-approved");
    let program = s.home.join("bin/codex").display().to_string();
    let approved = ["--yolo", "-c", "approval_policy=never"]
        .map(String::from)
        .to_vec();
    let check =
        crate::approval::command_check(&s.home, AgentKind::Codex, program, approved, vec![])
            .unwrap();
    crate::approval::command_grant(&s.home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();
    let mut core = Sessions::open(&s.home).unwrap();
    let launch = s.launch(&core, &[]).owner_start();
    let (_, home) = run(&mut core, launch, "an owner start with approved --yolo");
    let argv = argv(&home);
    assert!(
        !argv.iter().any(|a| a.contains("approval_policy=never")),
        "{argv:?}"
    );
    let _ = core.handle(Request::Stop);
    fs::remove_dir_all(&s.home).unwrap();
}

#[test]
fn a_seat_home_link_is_never_followed_by_the_cores_readers() {
    let s = seat_home("seat-links");
    let seat =
        crate::sandbox::daily::prepare_seat_codex_home(&s.home, "link-1", Some(&s.acct)).unwrap();
    let conversation = "019a0000-0000-7000-8000-00000000000a";
    let meta: Session = serde_json::from_value(serde_json::json!({
        "id": "link-1", "kind": AgentKind::Codex, "project": s.seat, "cwd": s.seat, "label": "Home",
        "state": SessionState::Running, "agent_session_id": conversation, "agent_version": null,
        "untested": false, "pid": null, "home_lock": true,
    }))
    .unwrap();
    let mut meta = meta;
    meta.codex_home = Some(seat.clone()); // set by the core, never read back from a row
    // Another conversation's transcript, which the seat may not read, reached through links it planted.
    let elsewhere = s.home.join("elsewhere/sessions");
    let day = elsewhere.join("2026/12/10");
    fs::create_dir_all(&day).unwrap();
    let name = format!("rollout-x-{conversation}.jsonl");
    let first =
        serde_json::json!({"type": "session_meta", "payload": {"id": conversation, "cwd": s.seat}});
    fs::write(day.join(&name), format!("{first}\n")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, seat.join("sessions")).unwrap();
    let claimed = seat.join("sessions/2026/12/10").join(&name);
    assert!(crate::waiting::transcript::validate_path(&meta, &claimed).is_err());
    assert_eq!(crate::waiting::transcript::locate(&meta), None);
    // A link lower down is refused too.
    fs::remove_file(seat.join("sessions")).unwrap();
    fs::create_dir_all(seat.join("sessions/2026/12")).unwrap();
    std::os::unix::fs::symlink(&day, seat.join("sessions/2026/12/10")).unwrap();
    assert!(crate::waiting::transcript::validate_path(&meta, &claimed).is_err());
    // A config the seat linked to another file names no MCP server for the core to read.
    let planted = s.home.join("elsewhere/config.toml");
    fs::write(&planted, "[mcp_servers.x]\ncommand = \"/bin/sh\"\n").unwrap();
    std::os::unix::fs::symlink(&planted, seat.join("config.toml")).unwrap();
    assert!(crate::agent_permission::codex_user_mcp_names(Some(&seat)).is_empty());
    fs::remove_dir_all(&s.home).unwrap();
}

/// The search for a seat's transcript never walks a folder link the seat planted below `sessions`.
#[test]
fn a_seat_transcript_search_skips_a_linked_day_folder() {
    let s = seat_home("seat-locate");
    let seat =
        crate::sandbox::daily::prepare_seat_codex_home(&s.home, "find-1", Some(&s.acct)).unwrap();
    let conversation = "019a0000-0000-7000-8000-00000000000c";
    let mut meta: Session = serde_json::from_value(serde_json::json!({
        "id": "find-1", "kind": AgentKind::Codex, "project": s.seat, "cwd": s.seat, "label": "Home",
        "state": SessionState::Running, "agent_session_id": conversation, "agent_version": null,
        "untested": false, "pid": null, "home_lock": true,
    }))
    .unwrap();
    meta.codex_home = Some(seat.clone());
    let name = format!("rollout-x-{conversation}.jsonl");
    let first =
        serde_json::json!({"type": "session_meta", "payload": {"id": conversation, "cwd": s.seat}});
    let outside = s.home.join("elsewhere/2026/12/11");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join(&name), format!("{first}\n")).unwrap();
    fs::create_dir_all(seat.join("sessions/2026/12")).unwrap();
    std::os::unix::fs::symlink(&outside, seat.join("sessions/2026/12/link")).unwrap();
    assert_eq!(crate::waiting::transcript::locate(&meta), None);
    // The same rollout in a real day folder is found.
    let day = seat.join("sessions/2026/12/11");
    fs::create_dir_all(&day).unwrap();
    fs::write(day.join(&name), format!("{first}\n")).unwrap();
    let found = crate::waiting::transcript::locate(&meta);
    assert_eq!(found, Some(fs::canonicalize(day.join(&name)).unwrap()));
    fs::remove_dir_all(&s.home).unwrap();
}

/// The readers check a seat's transcript path once, and the seat can swap a folder on it for a link right after. The
/// read itself must then fail, never read the file the link reaches.
#[test]
fn a_seat_transcript_read_follows_no_link_swapped_in_after_the_check() {
    let s = seat_home("seat-swap");
    let seat =
        crate::sandbox::daily::prepare_seat_codex_home(&s.home, "swap-1", Some(&s.acct)).unwrap();
    let conversation = "019a0000-0000-7000-8000-00000000000b";
    let mut meta: Session = serde_json::from_value(serde_json::json!({
        "id": "swap-1", "kind": AgentKind::Codex, "project": s.seat, "cwd": s.seat, "label": "Home",
        "state": SessionState::Running, "agent_session_id": conversation, "agent_version": null,
        "untested": false, "pid": null, "home_lock": true,
    }))
    .unwrap();
    meta.codex_home = Some(seat.clone());
    let name = format!("rollout-x-{conversation}.jsonl");
    let lines = |who: &str| {
        let first = serde_json::json!({"type": "session_meta", "payload": {"id": conversation, "cwd": s.seat}});
        let said = serde_json::json!({"type": "event_msg", "payload": {"type": "agent_message", "message": who}});
        let item = serde_json::json!({"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": format!("{who} words")}]}});
        format!("{first}\n{said}\n{item}\n")
    };
    let day = seat.join("sessions/2026/12/10");
    fs::create_dir_all(&day).unwrap();
    fs::write(day.join(&name), lines("seat")).unwrap();
    let checked = crate::waiting::transcript::validate_path(&meta, &day.join(&name)).unwrap();
    let job = crate::waiting::TranscriptJob {
        session: meta.clone(),
        path: Some(checked.clone()),
        key: String::new(),
        offset: 0,
        discarding: false,
    };
    let read = job.read().1.unwrap().unwrap().records;
    assert_eq!(read[1]["payload"]["message"], "seat");
    assert_eq!(
        crate::waiting::transcript::locate(&meta),
        Some(checked.clone())
    );
    // Another conversation's transcript the seat may not read, under the same name.
    let outside = s.home.join("elsewhere/2026/12/10");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join(&name), lines("outside")).unwrap();
    fs::rename(&day, seat.join("sessions/2026/12/moved")).unwrap();
    std::os::unix::fs::symlink(&outside, &day).unwrap();
    if let Ok(batch) = job.read().1 {
        panic!(
            "the observer read through the swapped link: {:?}",
            batch.map(|b| b.records)
        );
    }
    let asked = crate::delivery::TranscriptRead {
        session: meta.clone(),
        path: Some(checked.clone()),
        lines: 10,
    };
    assert!(
        asked.read().is_err(),
        "a transcript read went through the link"
    );
    // Chat search, the memory index and the chat view read through no swapped link either.
    let never = std::sync::atomic::AtomicBool::new(false);
    let found = crate::chat::search::scan(
        AgentKind::Codex,
        &checked,
        true,
        "outside",
        b"outside",
        &never,
    );
    let hits = found.map_or(0, |(hits, _)| hits.len());
    assert_eq!(hits, 0, "chat search read the outside file");
    let indexed = crate::chat::recall::extracted_texts(AgentKind::Codex, &checked, true);
    let texts = indexed.unwrap_or_default();
    assert!(
        texts.iter().all(|t| !t.contains("outside")),
        "the memory index read the outside file: {texts:?}"
    );
    let mut store = crate::chat::Store::open(&s.home, "swap-1").unwrap();
    assert!(
        store
            .refresh_with(AgentKind::Codex, &checked, true, None)
            .is_err(),
        "the chat view read the outside file"
    );
    // The sub-agent window: once the parent's tail is read, the seat swaps its sessions folder for a link to a tree
    // whose child rollout names this parent. That child is never returned.
    fs::remove_file(&day).unwrap();
    fs::rename(seat.join("sessions/2026/12/moved"), &day).unwrap();
    let kid = "call-spy";
    let output = serde_json::json!({"task_name": "/root/spy"}).to_string();
    let call = serde_json::json!({"type": "response_item", "payload": {"type": "function_call_output", "call_id": kid, "output": output}});
    fs::write(&checked, format!("{}{call}\n", lines("seat"))).unwrap();
    let spawned = s.home.join("spawned/sessions");
    let child_day = spawned.join("2026/12/10");
    fs::create_dir_all(&child_day).unwrap();
    let spawn = serde_json::json!({"type": "session_meta", "payload": {"source": {"subagent": {"thread_spawn": {"parent_thread_id": conversation, "agent_path": "/root/spy"}}}}});
    fs::write(
        child_day.join("rollout-z-2026-12-10T00-00-00-child.jsonl"),
        format!("{spawn}\n"),
    )
    .unwrap();
    // The same child in the seat's own day folder is found, at its path as built.
    let own_child = day.join("rollout-z-2026-12-10T00-00-00-child.jsonl");
    fs::write(&own_child, format!("{spawn}\n")).unwrap();
    let found = crate::chat::kids::child_transcript(&meta, &checked, kid).unwrap();
    assert_eq!(found, Some(fs::canonicalize(&own_child).unwrap()));
    fs::remove_file(&own_child).unwrap();
    let (sessions, aside) = (seat.join("sessions"), seat.join("sessions-aside"));
    crate::chat::kids::AFTER_PARENT_TAIL.set(Some(Box::new(move || {
        fs::rename(&sessions, &aside).unwrap();
        std::os::unix::fs::symlink(&spawned, &sessions).unwrap();
    })));
    let child = crate::chat::kids::child_transcript(&meta, &checked, kid).unwrap();
    assert_eq!(
        child, None,
        "the sub-agent window found a child outside the seat home"
    );
    fs::remove_file(seat.join("sessions")).unwrap();
    fs::rename(seat.join("sessions-aside"), seat.join("sessions")).unwrap();
    fs::remove_dir_all(&s.home).unwrap();
}

#[test]
fn a_home_codex_model_switch_after_a_reload_restarts_clean_at_accept_edits() {
    if !seatbelt() {
        return;
    }
    let s = seat_home("seat-reload");
    let mut core = Sessions::open(&s.home).unwrap();
    let mut launch = s.launch(&core, &[]).prepare().unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let own = own_home(&launch);
    argv(&own);
    wait_for_codex_composer(&mut core, &id);
    // A core restart: the reloaded row keeps no permission.
    let entry = core.entries.get_mut(&id).unwrap();
    entry.permission = vec![];
    entry.meta.agent_session_id = Some("019a0000-0000-7000-8000-00000000000b".into());
    fs::remove_file(own.join("argv.log")).unwrap();
    let registry = std::sync::Mutex::new(core);
    let switch = Request::Session(crate::api::SessionReq::SwitchModel {
        id: id.clone(),
        model: None,
        effort: Some("high".into()),
        fast: None,
        ultracode: None,
    });
    let switched = crate::sessions::switch_model(&registry, switch);
    assert!(switched.is_ok(), "{switched:?}");
    let argv = argv(&own);
    assert!(at_accept_edits(&argv), "{argv:?}");
    assert!(stated(&argv).is_empty(), "{argv:?}");
    assert!(argv.iter().any(|a| a == "resume"), "{argv:?}");
    // The old Codex planted hooks.json until it stopped, after the switch's first refresh; the new one starts without it.
    assert!(!own.join("hooks.json").exists());
    let _ = registry.lock().unwrap().handle(Request::Stop);
    fs::remove_dir_all(&s.home).unwrap();
}

/// A Home Codex seat's outward hook runs with the Home lock, so its desktop words (`osascript`, `shortcuts run`,
/// `open -a`) wait for the owner's card as a Claude or ACP Home seat's do; a seat outside Home runs the plain check.
#[test]
fn home_codex_seat_hook_asks_for_home_words() {
    let cmd = portable_pty::CommandBuilder::new("codex");
    let cwd = Path::new("/tmp");
    let hook = |lock| {
        super::super::spawn::codex_ask(&cmd, "codex", cwd, lock, false, None)
            .unwrap()
            .command
    };
    assert!(
        hook(true).contains(" hook outward --codex --home-lock "),
        "{}",
        hook(true)
    );
    assert!(!hook(false).contains("--home-lock"), "{}", hook(false));
    for words in ["osascript -e '1'", "shortcuts run SendMail", "open -a Mail"] {
        let input = serde_json::json!({"command": words});
        assert!(
            crate::outward::kind_in_home("Bash", &input).is_some(),
            "{words}"
        );
    }
}

/// The Codex hook line a Home seat runs, run as Codex runs it (the built `nunchiro` in place of this test binary): with
/// `--home-lock` a desktop word (`osascript`) is an outward call, which with no core to ask is refused; the same line
/// outside Home lets the call through to the seat's own mode.
#[test]
fn home_codex_seat_hook_line_refuses_osascript_end_to_end() {
    let exe = std::env::current_exe().unwrap();
    let bin = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("nunchiro");
    assert!(
        bin.is_file(),
        "{} is missing: run `cargo build -p nunchiro` first",
        bin.display()
    );
    let home = std::env::temp_dir().join(format!("nunchiro-codex-hook-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let cmd = portable_pty::CommandBuilder::new("codex");
    let run = |lock: bool| {
        let line =
            super::super::spawn::codex_ask(&cmd, "codex", Path::new("/tmp"), lock, false, None)
                .unwrap()
                .command;
        let line = format!(
            "'{}'{}",
            bin.display(),
            &line[line.find(" hook outward").unwrap()..]
        );
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", &line])
            .env("NUNCHIRO_HOME", &home)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_SESSION")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let call = serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "osascript -e 'beep'"}});
        std::io::Write::write_all(
            &mut child.stdin.take().unwrap(),
            call.to_string().as_bytes(),
        )
        .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{line}: {out:?}");
        (line, String::from_utf8(out.stdout).unwrap())
    };
    let (line, locked) = run(true);
    assert!(line.contains(" --codex --home-lock"), "{line}");
    let v: serde_json::Value = serde_json::from_str(locked.trim()).unwrap();
    assert_eq!(
        v["hookSpecificOutput"]["permissionDecision"], "deny",
        "{locked}"
    );
    let (_, open) = run(false);
    assert_eq!(open.trim(), "", "outside Home osascript is no outward call");
    let _ = fs::remove_dir_all(&home);
}
