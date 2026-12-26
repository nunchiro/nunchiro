//! A session never starts a Claude or Codex child above its own mode: a named mode is refused, a start without one is
//! lowered, and the starter's mode is read again under the lock.
use super::perm_canon_r2_tests::{IsolatedHome, set_allow_full, stub_codex};
use super::*;
use crate::api::PermissionChoice::{self, AcceptEdits, Ask, Auto, FullAccess};

pub(super) struct Own {
    pub(super) core: Sessions,
    pub(super) lead: crate::grants::Caller,
    pub(super) home: PathBuf,
    user: PathBuf,
    pub(super) project: PathBuf,
    _env: IsolatedHome,
    _dir: tempfile::TempDir,
}

/// A core with Allow Full access on and one running session, `lead`: `start` is the mode its start words stated,
/// `ran` the last one seen.
pub(super) fn own(kind: AgentKind, start: Option<PermissionChoice>, ran: Option<&str>) -> Own {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    approve_fake_claude(&home, &[]);
    stub_codex(&home);
    let (user, project) = (home.join("user"), home.join("proj"));
    fs::create_dir_all(&project).unwrap();
    let env = IsolatedHome::new(&user);
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full(&mut core, true);
    let mut lead = crate::sessions::tests_seed_meta("lead", kind, &project, false, false, None);
    lead.start_mode = start;
    lead.ran_mode = ran.map(String::from);
    core.insert_test_entry(lead);
    let lead = crate::grants::Caller {
        id: "lead".into(),
        project: project.clone(),
    };
    Own {
        core,
        lead,
        home,
        user,
        project,
        _env: env,
        _dir: dir,
    }
}

pub(super) fn child_start(kind: AgentKind, project: &Path, args: &[&str]) -> StartSession {
    StartSession {
        kind,
        ..claude_start(project, args)
    }
}

impl Own {
    pub(super) fn child(&self, kind: AgentKind, args: &[&str]) -> Result<Launch, String> {
        let start = child_start(kind, &self.project, args);
        self.core.launch_as(Some(&self.lead), start, false)
    }
    pub(super) fn prepared(&self, kind: AgentKind, args: &[&str]) -> Launch {
        self.child(kind, args).unwrap().prepare().unwrap()
    }
}

#[test]
fn a_session_cannot_start_a_child_above_its_own_mode() {
    let known = own(AgentKind::Claude, Some(Ask), Some("auto"));
    let refused = |own: &Own, kind, args: &[&str]| own.child(kind, args).err().unwrap();
    // The start words decide, not the older mode of an earlier run.
    assert_eq!(
        refused(&known, AgentKind::Claude, &["--permission-mode", "auto"]),
        "caps_escalation_denied: --permission-mode auto is above your own mode, manual. Name manual, or leave the mode out."
    );
    for (kind, args) in [
        (AgentKind::Claude, &["--dangerously-skip-permissions"][..]),
        (AgentKind::Codex, &["--approve-for-me"][..]),
        (AgentKind::Codex, &["-a", "never"][..]),
        (AgentKind::Codex, &["-s", "danger-full-access"][..]),
    ] {
        let e = refused(&known, kind, args);
        assert!(e.starts_with("caps_escalation_denied: "), "{args:?}: {e}");
        assert!(!e.contains("not known"), "{args:?}: {e}");
    }
    // What does not go above manual passes, the core's own words for Codex Ask too.
    let ask = crate::agent_permission::internal_codex_mode(&[]);
    let ask: Vec<&str> = ask.iter().map(String::as_str).collect();
    for (kind, args) in [
        (AgentKind::Claude, &["--permission-mode", "manual"][..]),
        (AgentKind::Claude, &["--permission-mode", "plan"][..]),
        (AgentKind::Codex, &["-s", "read-only"][..]),
        (AgentKind::Codex, &ask[..]),
    ] {
        assert!(known.child(kind, args).is_ok(), "{args:?}");
    }
    drop(known);

    let unknown = own(AgentKind::Claude, None, None);
    let e = refused(&unknown, AgentKind::Claude, &["--permission-mode", "auto"]);
    assert!(
        e.ends_with(" Your own mode is not known, so it counts as manual."),
        "{e}"
    );
}

#[test]
fn a_child_start_without_a_mode_is_not_above_the_starter() {
    // Each agent's own configuration asks less than a lead in manual.
    let configure = |own: &Own| {
        fs::write(
            own.user.join(".claude/settings.json"),
            r#"{"permissions":{"defaultMode":"acceptEdits"}}"#,
        )
        .unwrap();
        fs::write(
            own.user.join(".codex/config.toml"),
            "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n",
        )
        .unwrap();
    };
    let manual = own(AgentKind::Claude, Some(Ask), None);
    configure(&manual);
    let claude = manual.prepared(AgentKind::Claude, &[]);
    assert_eq!(claude.permission, ["--permission-mode", "manual"]);
    let codex = manual.prepared(AgentKind::Codex, &[]);
    assert_eq!(codex.stated_mode(), Some(Ask), "{:?}", codex.permission);
    assert!(codex.permission.iter().any(|a| a == "workspace-write"));
    drop((claude, codex, manual));

    let auto = own(AgentKind::Claude, Some(Auto), None);
    configure(&auto);
    // The starter's mode is a limit: it never raises a child whose configuration asks more.
    let claude = auto.prepared(AgentKind::Claude, &[]);
    assert_eq!(claude.stated_mode(), Some(AcceptEdits));
    let codex = auto.prepared(AgentKind::Codex, &[]);
    assert_eq!(codex.stated_mode(), Some(Auto), "{:?}", codex.permission);
}

#[test]
fn a_full_access_lead_starts_auto_workers() {
    let own = own(AgentKind::Claude, None, Some("bypass permissions"));
    let named = own.prepared(AgentKind::Claude, &["--permission-mode", "auto"]);
    assert_eq!(named.start_args(), ["--permission-mode", "auto"]);
    assert!(named.permission.is_empty(), "{:?}", named.permission);
    assert!(own.child(AgentKind::Codex, &["--approve-for-me"]).is_ok());
    // Nothing is stated for a start without a mode, as before.
    let plain = own.prepared(AgentKind::Claude, &[]);
    assert_eq!(plain.stated_mode(), None, "{:?}", plain.permission);
}

#[test]
fn a_lead_in_plan_starts_workers_in_ask() {
    let own = own(AgentKind::Claude, None, Some("plan"));
    let worker = own.prepared(AgentKind::Claude, &[]);
    assert_eq!(worker.permission, ["--permission-mode", "manual"]);
    let e = own
        .child(AgentKind::Claude, &["--permission-mode", "acceptEdits"])
        .err()
        .unwrap();
    assert!(e.contains("above your own mode, manual."), "{e}");
    assert!(!e.contains("not known"), "{e}");
}

#[test]
fn a_read_only_codex_child_stays_read_only() {
    let own = own(AgentKind::Claude, Some(Ask), None);
    let read_only = |launch: &Launch| {
        let words = [&launch.permission[..], &launch.start.args[..]].concat();
        assert!(words.iter().any(|a| a == "read-only"), "{words:?}");
        assert!(!words.iter().any(|a| a == "workspace-write"), "{words:?}");
        assert!(words.iter().any(|a| a == "on-request"), "{words:?}");
    };
    read_only(&own.prepared(AgentKind::Codex, &["-s", "read-only"]));
    fs::write(
        own.user.join(".codex/config.toml"),
        "approval_policy = \"never\"\nsandbox_mode = \"read-only\"\n",
    )
    .unwrap();
    read_only(&own.prepared(AgentKind::Codex, &[]));
}

#[test]
fn a_refused_start_is_not_counted_by_the_breaker() {
    use crate::machines::admission::SlotGuard;
    let Own {
        core,
        lead,
        home,
        project,
        _env,
        _dir,
        ..
    } = own(AgentKind::Claude, Some(Auto), None);
    let ledger = crate::ledger::Ledger::open(&home);
    for _ in 0..23 {
        ledger
            .admit_place_start(&project, true, queue::now_ms())
            .unwrap();
    }
    let registry = std::sync::Arc::new(std::sync::Mutex::new(core));
    let start = child_start(AgentKind::Claude, &project, &["--permission-mode", "auto"]);
    let launch = registry
        .lock()
        .unwrap()
        .launch_as(Some(&lead), start, false)
        .unwrap();
    // The user lowers the lead while its worker is prepared off the lock.
    let other = registry.clone();
    IN_PREPARE.set(Some(Box::new(move || {
        let mut core = other.lock().unwrap();
        core.entries.get_mut("lead").unwrap().meta.start_mode = Some(Ask);
    })));
    let launch = launch.prepare().unwrap();

    let mut core = registry.lock().unwrap();
    let cap = Some(1);
    let token = core.reserve_worker_slot(cap).unwrap();
    assert!(core.reserve_worker_slot(cap).is_err(), "the only slot");
    let mut guard = SlotGuard::new(&registry, token);
    let refusal =
        "the mode that limits this start went down to manual while it was prepared; try again"
            .to_string();
    assert_eq!(
        launch.commit_slot(&mut core, &mut guard, cap, Some(&lead)),
        Err(refusal.clone())
    );
    let again = core.reserve_worker_slot(cap);
    core.release_worker_slot(again.expect("the slot is free again"));
    // A start without a reserved slot meets the same check.
    let started = launch.start_as(&mut core, Some("lead"), Admission::PlainChild);
    assert_eq!(started.err(), Some(refusal));
    let file = fs::read(home.join("place-starts.json")).unwrap();
    let state: serde_json::Value = serde_json::from_slice(&file).unwrap();
    let place = &state[project.to_str().unwrap()];
    assert_eq!(place["starts"].as_array().unwrap().len(), 23);
    assert_eq!(place["breaker_open"], false);
}

#[test]
fn the_starters_mode_changes_no_acp_answer() {
    let mut own = own(AgentKind::Claude, Some(FullAccess), None);
    let ledger = crate::ledger::Ledger::open(&own.home);
    ledger
        .set_rule(&own.project, |rule| {
            rule.seats = "auto".into();
            Ok(())
        })
        .unwrap();
    let mut acp =
        crate::sessions::tests_seed_meta("acp", AgentKind::Acp, &own.project, false, false, None);
    acp.parent = Some("lead".into());
    acp.ran_mode = Some("auto".into());
    own.core.insert_test_entry(acp.clone());
    let answers = |core: &Sessions| {
        let ledger = ledger.load_snapshot();
        let cap =
            crate::sessions::model_mode::acp_mode_ceiling_with(core, &ledger, "acp", &acp, true);
        crate::sessions::refresh::acp_answers_permissions_with(
            &core.settings,
            &core.home,
            &acp,
            None,
            cap,
            Some(&ledger),
        )
    };
    assert!(!answers(&own.core), "the start mode is no seen mode");
    // The same lead with a seen mode does raise the limit, so the line above can fail.
    let lead = own.core.entries.get_mut("lead").unwrap();
    lead.meta.ran_mode = Some("auto".into());
    assert!(answers(&own.core));
}

#[test]
fn a_forwarded_full_access_lead_starts_an_auto_worker() {
    // A session on another Mac has no row here. Even a row with the same id is not that session.
    let own = own(AgentKind::Claude, Some(Ask), None);
    for id in ["lead", "on-another-mac"] {
        let caller = crate::grants::Caller {
            id: id.into(),
            project: own.project.clone(),
        };
        let start = child_start(
            AgentKind::Claude,
            &own.project,
            &["--permission-mode", "auto"],
        );
        let launch = own.core.launch_as(Some(&caller), start, true).unwrap();
        assert!(launch.limit.starter.is_none(), "{id}");
    }
}

#[test]
fn a_footer_replaces_the_start_mode() {
    let bytes = footer_bytes("\u{23f5}\u{23f5} auto mode on");
    let mut f = flood_script("own-footer", &bytes, "cat > got <&0 &\ncat burst\n");
    wait_end(&f, bytes.len());
    let meta = |f: &Flood| f.core.entries[&f.id].meta.clone();
    f.core.entries.get_mut(&f.id).unwrap().meta.start_mode = Some(Ask);
    let caller = crate::grants::Caller {
        id: f.id.clone(),
        project: f.home.to_path_buf(),
    };
    let auto = ["--permission-mode", "auto"];
    let child = |f: &Flood| {
        let start = claude_start(&f.home, &auto);
        f.core.launch_as(Some(&caller), start, false).map(drop)
    };
    assert!(child(&f).is_err());
    f.core.observe().unwrap();
    assert_eq!(meta(&f).ran_mode.as_deref(), Some("auto"));
    assert_eq!(meta(&f).start_mode, None);
    assert_eq!(child(&f), Ok(()));

    // A start keeps the mode that its words state.
    approve_fake_claude(&f.home, &[]);
    let args = ["--permission-mode", "acceptEdits"];
    let mut launch = f
        .core
        .launch(claude_start(&f.home, &args))
        .owner_start()
        .prepare()
        .unwrap();
    let id = f.core.start(&launch).unwrap().id;
    launch.committed = true;
    assert_eq!(f.core.entries[&id].meta.start_mode, Some(AcceptEdits));
}

#[test]
fn words_after_the_prompt_mark_state_no_mode() {
    let own = own(AgentKind::Claude, Some(Ask), None);
    // A prompt may name a flag.
    let prompt = ["--", "explain --dangerously-skip-permissions"];
    assert!(own.child(AgentKind::Claude, &prompt).is_ok());
    let hidden = ["--model", "--", "--dangerously-skip-permissions"];
    assert!(own.child(AgentKind::Claude, &hidden).is_err());
    // A mode named in a prompt, or as another option's value, is not the child's mode: the core states it.
    for args in [
        &["--", "--permission-mode", "manual"][..],
        &["--model", "--permission-mode", "manual"][..],
    ] {
        let child = own.prepared(AgentKind::Claude, args);
        assert_eq!(
            child.permission,
            ["--permission-mode", "manual"],
            "{args:?}"
        );
    }
    // An option that takes no value has no `--` as its value.
    let spoken = |kind, switch| own.child(kind, &[switch, "--", "explain --yolo", "--yolo"]);
    let bypass = ["--verbose", "--", "--dangerously-skip-permissions"];
    assert!(own.child(AgentKind::Claude, &bypass).is_ok());
    // For Codex the first `--` always ends the options.
    for option in ["--search", "--unknown", "-m"] {
        assert!(spoken(AgentKind::Codex, option).is_ok(), "{option}");
    }
    let trusted = format!(
        "[projects.{:?}]\ntrust_level = \"trusted\"\n",
        own.project.to_str().unwrap()
    );
    fs::write(own.user.join(".codex/config.toml"), trusted).unwrap();
    let child = own.prepared(AgentKind::Codex, &["--", "-s", "read-only"]);
    let words = &child.permission;
    assert!(words.iter().any(|a| a == "on-request"), "{words:?}");
    assert!(words.iter().any(|a| a == "workspace-write"), "{words:?}");
}

#[test]
fn a_codex_prompt_leaves_no_permission_to_the_configuration() {
    let own = own(AgentKind::Claude, Some(Ask), None);
    let config = own.user.join(".codex/config.toml");
    // What the core states, when that is not its own approval and `sandbox`.
    let wrong = |args: &[&str], sandbox: &str| {
        let words = match own.child(AgentKind::Codex, args) {
            Ok(child) => child.prepare().unwrap().permission.clone(),
            Err(e) => vec![e],
        };
        let states = |pair: [&str; 2]| words.windows(2).any(|w| w == pair);
        let right = states(["-a", "on-request"]) && states(["-s", sandbox]);
        (!right).then(|| format!("{args:?}: {words:?}"))
    };
    let configure = |sandbox: &str| {
        let text = format!("approval_policy = \"never\"\nsandbox_mode = \"{sandbox}\"\n");
        fs::write(&config, text).unwrap();
    };
    configure("danger-full-access");
    let prompts = [
        ["--oss", "--", "-sread-only"],
        ["--strict-config", "--", "--sandbox=read-only"],
        ["--strict-config", "--", "--ask-for-approval=on-request"],
        ["--oss", "--", "-aon-request"],
        ["-m", "--", "-sread-only"],
    ];
    let all = prompts
        .iter()
        .filter_map(|args| wrong(args, "workspace-write"));
    assert_eq!(all.collect::<Vec<_>>(), Vec::<String>::new());
    configure("read-only");
    let prompt = ["--oss", "--", "-sworkspace-write"];
    assert_eq!(wrong(&prompt, "read-only"), None);
}

#[test]
fn the_reviewer_of_the_core_stays_beside_the_callers_preset() {
    let own = own(AgentKind::Claude, Some(Auto), None);
    let mut child = own.child(AgentKind::Codex, &["--approve-for-me"]).unwrap();
    child.permission = crate::agent_permission::internal_codex_mode(&[]);
    let child = child.prepare().unwrap();
    let words = &child.permission;
    let reviewer = ["-c", "approvals_reviewer=user"];
    assert!(words.windows(2).any(|w| w == reviewer), "{words:?}");
}

#[test]
fn codex_words_for_full_access_state_full_access() {
    let stated = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        crate::caps::stated_mode(AgentKind::Codex, &[&args])
    };
    let core = crate::caps::permission_args(AgentKind::Codex, FullAccess);
    assert_eq!(
        crate::caps::stated_mode(AgentKind::Codex, &[&core]),
        Some(FullAccess)
    );
    let typed = ["-a", "never", "-s", "danger-full-access"];
    assert_eq!(stated(&typed), Some(FullAccess));
    assert_eq!(stated(&typed[..2]), Some(Ask));
    assert_eq!(stated(&typed[2..]), Some(Ask));
    let long = [
        "--ask-for-approval=never",
        "--sandbox",
        "danger-full-access",
    ];
    assert_eq!(stated(&long), Some(FullAccess));
}

#[test]
fn words_that_contradict_each_other_count_as_ask() {
    let stated = |kind, args: &str| {
        let args: Vec<String> = args.split(' ').map(String::from).collect();
        crate::caps::stated_mode(kind, &[&args])
    };
    for more in [
        "-a on-request",
        "-s read-only",
        "--approve-for-me",
        "-c sandbox_mode=read-only",
        "-c approval_policy=on-request",
    ] {
        let args = format!("-a never -s danger-full-access {more}");
        assert_eq!(stated(AgentKind::Codex, &args), Some(Ask), "{more}");
    }
    let claude = |args| stated(AgentKind::Claude, args);
    let both = "--permission-mode auto --permission-mode acceptEdits";
    assert_eq!(claude(both), Some(Ask));
    assert_eq!(
        claude("--permission-mode auto --permission-mode auto"),
        Some(Auto)
    );
}

#[test]
fn the_cores_own_words_are_written_again_at_the_starters_mode() {
    let own = own(AgentKind::Claude, Some(Ask), None);
    // A lower word among the caller's arguments hides neither.
    let prepared = |kind, args: &[&str], core: &[&str]| {
        let mut launch = own.child(kind, args).unwrap();
        launch.permission = core.iter().map(|a| a.to_string()).collect();
        launch.prepare().unwrap()
    };
    let text = ["--append-system-prompt", "--permission-mode", "manual"];
    let claude = prepared(AgentKind::Claude, &text, &["--permission-mode", "auto"]);
    assert_eq!(claude.permission, ["--permission-mode", "manual"]);
    let bypass = crate::agent_permission::CODEX_BYPASS;
    let codex = prepared(AgentKind::Codex, &["-s", "read-only"], &[bypass]);
    let words = &codex.permission;
    assert!(!words.iter().any(|a| a == bypass), "{words:?}");
    assert!(words.iter().any(|a| a == "on-request"), "{words:?}");
    // A tighter word of the core stays.
    let plan = prepared(AgentKind::Claude, &[], &["--permission-mode", "plan"]);
    assert_eq!(plan.permission, ["--permission-mode", "plan"]);
}

#[test]
fn a_read_only_codex_child_may_name_on_request() {
    let own = own(AgentKind::Claude, Some(Ask), None);
    for args in [
        &["-a", "on-request", "-s", "read-only"][..],
        &["--ask-for-approval", "on-request", "-s", "read-only"][..],
        &["--ask-for-approval=on-request", "--sandbox=read-only"][..],
    ] {
        let child = own.prepared(AgentKind::Codex, args);
        // Codex refuses an option that stands twice.
        let words = &child.permission;
        for flag in ["-a", "-s"] {
            assert!(!words.iter().any(|a| a == flag), "{args:?}: {words:?}");
        }
    }
    let writes = ["-a", "on-request", "-s", "danger-full-access"];
    assert!(own.child(AgentKind::Codex, &writes).is_err());
}

/// A row from before `start_mode` was stored.
#[test]
fn a_lead_from_an_older_core_keeps_its_stored_mode() {
    for (kind, ran, passes) in [
        (AgentKind::Codex, Some("full-access"), true),
        (AgentKind::Claude, Some("bypass permissions"), true),
        (AgentKind::Codex, Some("ask"), false),
        (AgentKind::Codex, Some("own"), false),
        (AgentKind::Codex, None, false),
    ] {
        let own = own(kind, None, ran);
        let child = own.child(AgentKind::Codex, &["--approve-for-me"]);
        assert_eq!(child.is_ok(), passes, "{kind:?} {ran:?}");
        if let Err(e) = child {
            assert_eq!(e.contains("not known"), ran != Some("ask"), "{ran:?}: {e}");
        }
    }
}

#[test]
fn a_staffed_seat_takes_the_lower_mode_of_the_asker_and_the_lead() {
    use crate::sessions::launch_plan::tests::{fixture, led_by};
    let (home, ledger, task) = fixture("own-mode-two-leads");
    let (mut core, task, _) = led_by(&home, &ledger, &task, "manual");
    let mut asker = crate::sessions::tests_seed_meta(
        "asker",
        AgentKind::Claude,
        &task.place,
        false,
        false,
        None,
    );
    asker.start_mode = Some(FullAccess);
    core.insert_test_entry(asker);
    let role = crate::roles::Roles::open(&home).get("Builder").unwrap();
    let args = writer::staffed_args(&core, &ledger, &task, &role, Some("asker"));
    let stated = crate::caps::stated_mode(AgentKind::Claude, &[&args]);
    assert_eq!(stated, Some(Ask), "{args:?}");
    end_handoff(std::sync::Mutex::new(core), home);
}

#[test]
fn a_staffed_seat_takes_the_lower_mode() {
    use crate::ledger::StaffFor;
    use crate::sessions::launch_plan::tests::{fixture, led_by};
    for (n, (mode, by_lead, want)) in [
        ("manual", true, Ask),
        ("manual", false, Ask), // the user staffs a task that has a lead
        ("acceptEdits", true, AcceptEdits),
        ("bypassPermissions", true, Auto), // the place's setting stays the limit
    ]
    .into_iter()
    .enumerate()
    {
        let (home, ledger, task) = fixture(&format!("own-mode-staffed-{n}"));
        let (core, task, lead) = led_by(&home, &ledger, &task, mode);
        let registry = std::sync::Mutex::new(core);
        let by = by_lead.then_some(lead.as_str());
        let reply = crate::ledger::staff_plan(
            &registry,
            &home,
            &task,
            "Builder",
            None,
            None,
            None,
            None,
            Some(AgentKind::Claude),
            StaffFor::Request(by),
        );
        let Reply::Staff { session, .. } = reply.unwrap() else {
            panic!("no seat was planned")
        };
        let stated = crate::caps::stated_mode(AgentKind::Claude, &[&session.args]);
        assert_eq!(stated, Some(want), "{mode}");
        let caller = crate::grants::Caller {
            id: lead,
            project: task.place.clone(),
        };
        let start = StartSession {
            account: None,
            ..session
        };
        let launch = registry
            .lock()
            .unwrap()
            .launch_as(Some(&caller), start, false);
        assert_eq!(launch.map(drop), Ok(()), "{mode}: the seat is not refused");
        end_handoff(registry, home);
    }
}
