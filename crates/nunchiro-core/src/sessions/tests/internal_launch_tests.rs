//! Every launch the core starts on its own names its permission mode and starts with no MCP server of the owner's
//! (review findings #88, #160, #268, #272). `Internal` lists those launches and `argv` builds each one's command line
//! through the code that starts it. `argv` has no wildcard arm, so a new launch does not compile until it is added here.
use super::*;
use crate::agent_permission::{ALLOW_SKIP, CODEX_HOME_IN_TEST, START_IN_SKIP};

/// Codex's own ways past asking (`agent_permission`'s `codex_stated`): no internal launch carries one.
const SKIPS: [&str; 2] = [
    "--dangerously-bypass-approvals-and-sandbox",
    "--approve-for-me",
];

#[derive(Clone, Copy, Debug)]
enum Internal {
    /// A side chat outside the Home folder (`SIDE_CHAT_ARG`).
    SideChat,
    /// The Home seat with its connectors on: the recorded exception (owner decision E1).
    HomeSeat,
    /// The canary's own turn on a new agent version.
    CanaryTurn,
    /// A seat the core staffs (`ledger::seat_args`): the Reviewer of auto-advance, or a lead's `task staff`.
    StaffedSeat { writes: bool, edits: bool },
    /// Write with AI in the Create PR and Commit forms (`text_gen::argv`), also the night tidy.
    WriteWithAi,
    /// A widget's act on a new session (`widgets::act::act_start`): its first message is built from a script's output.
    WidgetAct,
}
use Internal::*;

const ALL: [Internal; 8] = [
    SideChat,
    HomeSeat,
    CanaryTurn,
    StaffedSeat {
        writes: false,
        edits: false,
    },
    StaffedSeat {
        writes: true,
        edits: false,
    },
    StaffedSeat {
        writes: true,
        edits: true,
    },
    WriteWithAi,
    WidgetAct,
];

/// What a prepared launch runs with: its arguments in spawn's order, whether the Home seat lock's hook goes in,
/// and any isolated per-seat `CODEX_HOME` prepared when native MCP is off.
fn prepared_full(launch: Launch) -> (Vec<String>, bool, Option<PathBuf>) {
    let launch = launch.prepare().unwrap();
    let args = [
        &launch.permission[..],
        &launch.approved_args[..],
        &launch.start.args[..],
    ]
    .concat();
    let codex_home = launch.effective_codex_home().map(Path::to_path_buf);
    (args, launch.home_mode.is_some(), codex_home)
}

fn prepared(launch: Launch) -> (Vec<String>, bool) {
    let (args, hook, _) = prepared_full(launch);
    (args, hook)
}

/// The command line of `launch` on `kind`; None where that agent is not offered for it.
fn argv(
    core: &Sessions,
    home: &Path,
    launch: Internal,
    kind: AgentKind,
) -> Option<(Vec<String>, bool, Option<PathBuf>)> {
    let start = |dir: &Path, args: Vec<String>| StartSession {
        kind,
        project: dir.to_path_buf(),
        args,
        ..claude_start(home, &[])
    };
    let project = home.join("project");
    fs::create_dir_all(&project).unwrap();
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match launch {
        SideChat => {
            let first = match kind {
                AgentKind::Claude => ["--permission-mode", "plan"],
                _ => ["--sandbox", "read-only"],
            };
            let args = words(&[first[0], first[1], SIDE_CHAT_ARG, "parent-id"]);
            Some(prepared_full(
                core.launch(start(&project, args)).owner_start(),
            ))
        }
        HomeSeat => (kind == AgentKind::Claude).then(|| {
            let seat = crate::team::Team::open(home).home();
            prepared_full(core.launch(start(&seat, vec![])).owner_start())
        }),
        CanaryTurn => {
            let turn = crate::agent_canary::turn_start(kind, &project, "check");
            Some(prepared_full(core.launch_as(None, turn, false).unwrap()))
        }
        StaffedSeat { writes, edits } => {
            let seats = if edits { "edits" } else { "ask" };
            let args = crate::ledger::seat_args(kind, writes, seats, false);
            Some(prepared_full(core.launch(start(&project, args))))
        }
        WidgetAct => {
            let act = crate::widgets::act::act_start(home, kind, &project, "act");
            Some(prepared_full(core.launch(act)))
        }
        WriteWithAi => crate::text_gen::argv(kind)
            .map(|(_, args)| (args.iter().map(|s| s.to_string()).collect(), false, None)),
    }
}

/// A core whose fake Claude and Codex are approved, a Home folder, and the Codex config the starts read: two servers a
/// `-c` key can name and one it cannot (a dot in its name).
fn fixture(name: &str) -> (ScratchDir, Sessions) {
    let home = scratch(name);
    approve_fake_claude(&home, &[]);
    let codex = FAKE_AGENTS.get().unwrap().1.clone();
    let check =
        crate::approval::command_check(&home, AgentKind::Codex, codex, vec![], vec![]).unwrap();
    crate::approval::command_grant(&home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();
    fs::create_dir_all(home.join("team/home/notes")).unwrap();
    let codex_home = home.join("codex-home");
    fs::create_dir_all(&codex_home).unwrap();
    fs::write(
        codex_home.join("config.toml"),
        "[mcp_servers.mail]\ncommand = \"m\"\n[mcp_servers.db-2]\ncommand = \"d\"\n[mcp_servers.\"a.b\"]\ncommand = \"x\"\n",
    )
    .unwrap();
    CODEX_HOME_IN_TEST.set(Some(codex_home));
    fs::create_dir_all(home.join("project")).unwrap();
    let core = Sessions::open(&home).unwrap();
    (home, core)
}

#[test]
fn every_internal_launch_names_its_mode_and_loads_no_mcp_server() {
    let (home, core) = fixture("internal-launch");
    // Every launch is checked before the test fails, so one run names each launch that misses a flag.
    let mut failed = vec![];
    macro_rules! check {
        ($ok:expr, $($why:tt)*) => {
            if !$ok {
                failed.push(format!($($why)*));
            }
        };
    }
    for launch in ALL {
        for kind in [AgentKind::Claude, AgentKind::Codex] {
            let at = format!("{launch:?} on {kind:?}");
            let Some((args, hook, codex_home)) = argv(&core, &home, launch, kind) else {
                // Only these are not offered: a Home seat is Claude (Fable review R6), and Write with AI is Claude
                // (Codex's exec mode keeps its shell tool).
                assert!(
                    matches!((launch, kind), (HomeSeat | WriteWithAi, AgentKind::Codex)),
                    "{at}"
                );
                continue;
            };
            let has = |w: &[&str]| args.windows(w.len()).any(|a| a == w);
            check!(
                !args.iter().any(|a| a == START_IN_SKIP
                    || a == ALLOW_SKIP
                    || SKIPS.contains(&a.as_str())
                    || a.contains("bypassPermissions")),
                "{at}: skip permissions: {args:?}"
            );
            match kind {
                AgentKind::Claude => {
                    let mode = args
                        .iter()
                        .position(|a| a == "--permission-mode")
                        .map(|i| args[i + 1].as_str());
                    check!(
                        matches!(mode, Some("manual" | "acceptEdits" | "plan")),
                        "{at}: {args:?}"
                    );
                    if let HomeSeat = launch {
                        // The recorded exception (owner decision E1): the Home seat keeps the mail connector, so it
                        // has no strict MCP config; its equal is the deny list (every other server by wildcard and
                        // the connector's write tools) plus the lock's PreToolUse hook, which refuses any MCP tool off
                        // the read list at call time.
                        let deny = args
                            .iter()
                            .find(|a| a.starts_with("--disallowedTools="))
                            .cloned()
                            .unwrap_or_default();
                        check!(crate::home_lock::locked(&args), "{at}: {args:?}");
                        check!(deny.contains("mcp__"), "{at}: {deny}");
                        check!(hook, "{at}: the lock's hook goes in");
                        check!(!has(&["--strict-mcp-config"]), "{at}: connectors on");
                    } else {
                        check!(has(&["--strict-mcp-config"]), "{at}: {args:?}");
                        check!(
                            !args.iter().any(|a| a.starts_with("--mcp-config")),
                            "{at}: {args:?}"
                        );
                    }
                }
                _ => {
                    // Codex uses a per-seat isolated CODEX_HOME with `[mcp_servers]` stripped
                    // (including dotted names like `"a.b"`), never fragile `-c` deletion and never
                    // editing the source `config.toml`.
                    let Some(seat_codex_home) = codex_home.as_ref() else {
                        check!(false, "{at}: missing isolated per-seat CODEX_HOME");
                        continue;
                    };
                    let seat_cfg =
                        fs::read_to_string(seat_codex_home.join("config.toml")).unwrap_or_default();
                    check!(!seat_cfg.contains("mcp_servers"), "{at}: {seat_cfg}");
                    check!(!seat_cfg.contains("a.b"), "{at}: {seat_cfg}");
                    let source_cfg =
                        fs::read_to_string(home.join("codex-home/config.toml")).unwrap_or_default();
                    check!(
                        source_cfg.contains("mcp_servers.mail"),
                        "{at}: source edited"
                    );
                    check!(source_cfg.contains("\"a.b\""), "{at}: source edited");
                    let stated = ["-s", "--sandbox", "-a", "--ask-for-approval"];
                    check!(
                        args.iter().any(|a| stated.contains(&a.as_str())),
                        "{at}: {args:?}"
                    );
                }
            }
        }
    }
    CODEX_HOME_IN_TEST.set(None);
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// What `args` (a Claude or Codex command line) misses of "no MCP server of the owner's and a named mode". `owner`: the
/// owner resumes the session, so Claude keeps the owner's mode cycle (`ALLOW_SKIP` lets the owner pick Skip
/// permissions; the session still starts in the named mode, never in it).
fn misses_as(kind: AgentKind, args: &[String], owner: bool) -> Vec<&'static str> {
    let has = |w: &[&str]| args.windows(w.len()).any(|a| a == w);
    let mut out = vec![];
    if args.iter().any(|a| {
        a == START_IN_SKIP
            || a == ALLOW_SKIP && !owner
            || SKIPS.contains(&a.as_str())
            || a.contains("bypassPermissions")
    }) {
        out.push("no skip flag");
    }
    match kind {
        AgentKind::Claude => {
            if !has(&["--strict-mcp-config"]) {
                out.push("--strict-mcp-config");
            }
            if !args.iter().any(|a| a == "--permission-mode") {
                out.push("--permission-mode");
            }
        }
        _ => {
            if !has(&["-a", "on-request"]) && !args.iter().any(|a| a == "--sandbox") {
                out.push("a stated mode");
            }
        }
    }
    out
}

fn misses(kind: AgentKind, args: &[String]) -> Vec<&'static str> {
    misses_as(kind, args, false)
}

/// Review finding F1: an internal session keeps no MCP server and its mode when it is restarted (fast mode, a model
/// switch: `restart_permission`), resumed from its row, continued on another account, or replaced by a coordinator's
/// turnover (`launch_args`).
#[test]
fn an_internal_session_keeps_its_flags_on_every_relaunch() {
    let (home, mut core) = fixture("internal-relaunch");
    let project = home.join("project");
    let start =
        |kind, args: Vec<String>, resume: Option<&str>, account: Option<&str>| StartSession {
            kind,
            project: project.clone(),
            args,
            resume: resume.map(String::from),
            account: account.map(String::from),
            label: format!("Reviewer · {kind:?}"),
            ..claude_start(&home, &[])
        };
    // Review finding F3: Codex's own ways past asking count as skip flags.
    for skip in SKIPS {
        let args = ["-a".to_string(), "on-request".into(), skip.into()];
        assert!(
            misses(AgentKind::Codex, &args).contains(&"no skip flag"),
            "{skip}"
        );
    }
    let mut failed = vec![];
    let mut note = |what: String, kind, owner: bool, args: &[String]| {
        let m = misses_as(kind, args, owner);
        if !m.is_empty() {
            failed.push(format!("{what}: misses {m:?}: {args:?}"));
        }
    };
    // A staffed seat that ran one turn: its conversation id is known and Claude's footer showed manual.
    let seat = |core: &mut Sessions, kind, account: Option<&str>| {
        let args = crate::ledger::seat_args(kind, false, "ask", false);
        let launch = core
            .launch(start(kind, args, None, account))
            .prepare()
            .unwrap();
        let id = core.start(&launch).unwrap().id;
        let conversation = crate::store::new_id().unwrap();
        let e = core.entries.get_mut(&id).unwrap();
        e.meta.agent_session_id = Some(conversation.clone());
        e.meta.ran_mode = Some("manual".into());
        assert!(e.meta.no_mcp, "{kind:?}: kept on the row");
        (id, conversation)
    };
    for kind in [AgentKind::Claude, AgentKind::Codex] {
        let (id, conversation) = seat(&mut core, kind, None);
        note(
            format!("{kind:?} restart"),
            kind,
            false,
            &core.restart_words(&id, &project).unwrap(),
        );
        let replaced = core.launch_args(&id).unwrap();
        let (turn_args, _, turn_codex_home) =
            prepared_full(core.launch(start(kind, replaced, None, None)));
        note(format!("{kind:?} turnover"), kind, false, &turn_args);
        if kind == AgentKind::Codex {
            let cfg = fs::read_to_string(
                turn_codex_home
                    .expect("Codex turnover keeps isolated CODEX_HOME")
                    .join("config.toml"),
            )
            .unwrap_or_default();
            assert!(!cfg.contains("mcp_servers"), "Codex turnover: {cfg}");
        }
        if kind == AgentKind::Codex {
            let Err(reason) = core
                .launch(start(kind, vec![], Some(&conversation), None))
                .prepare()
            else {
                panic!("Codex allowed a resume while the seat was running");
            };
            assert!(
                reason.contains("conversation is already running"),
                "{reason}"
            );
        }
        core.close(&id, true, true).unwrap();

        let resume = core.launch(start(kind, vec![], Some(&conversation), None));
        let (resume_args, _, resume_codex_home) = prepared_full(resume.owner_start());
        note(format!("{kind:?} resume"), kind, true, &resume_args);
        if kind == AgentKind::Codex {
            let cfg = fs::read_to_string(
                resume_codex_home
                    .expect("Codex resume keeps isolated CODEX_HOME")
                    .join("config.toml"),
            )
            .unwrap_or_default();
            assert!(!cfg.contains("mcp_servers"), "Codex resume: {cfg}");
        }
        // Review finding F4: a lead's resume (not the owner's) names Claude's mode too, never Claude's own default.
        let lead = core.launch(start(kind, vec![], Some(&conversation), None));
        let (lead_args, _, lead_codex_home) = prepared_full(lead);
        note(format!("{kind:?} lead resume"), kind, false, &lead_args);
        if kind == AgentKind::Codex {
            let cfg = fs::read_to_string(
                lead_codex_home
                    .expect("Codex lead resume keeps isolated CODEX_HOME")
                    .join("config.toml"),
            )
            .unwrap_or_default();
            assert!(!cfg.contains("mcp_servers"), "Codex lead resume: {cfg}");
        }
        if kind == AgentKind::Claude {
            // A session last seen in Skip permissions comes back manual on a lead's resume.
            core.entries.get_mut(&id).unwrap().meta.ran_mode = Some("bypass permissions".into());
            let lead = prepared(core.launch(start(kind, vec![], Some(&conversation), None))).0;
            assert!(
                lead.windows(2)
                    .any(|w| w == ["--permission-mode", "manual"]),
                "{lead:?}"
            );
        }
    }
    // Continued on another account (Claude only): from account A, where the conversation's record is, to account B.
    let agent = crate::accounts::Agent::Claude;
    let folder = |label: &str| {
        let (id, folder) = crate::accounts::fresh(&home, agent, label, 0).unwrap();
        crate::accounts::enroll(&home, agent, &id, label, crate::accounts::SignedIn::Yes).unwrap();
        folder
    };
    let (a, _b) = (folder("A"), folder("B"));
    let (id, conversation) = seat(&mut core, AgentKind::Claude, Some("A"));
    fs::create_dir_all(a.join("projects/p")).unwrap();
    fs::write(a.join(format!("projects/p/{conversation}.jsonl")), "{}\n").unwrap();
    let carried = core.launch(start(
        AgentKind::Claude,
        vec![],
        Some(&conversation),
        Some("B"),
    ));
    note(
        "Claude on another account".into(),
        AgentKind::Claude,
        true,
        &prepared(carried.owner_start()).0,
    );
    core.close(&id, true, false).unwrap();
    CODEX_HOME_IN_TEST.set(None);
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A place outside the tests that builds or launches a start. What each holds is for the person who reads the list.
#[derive(Debug)]
#[allow(dead_code)]
enum Site {
    /// One of the launches above, checked by `every_internal_launch_names_its_mode_and_loads_no_mcp_server`.
    Internal(Internal),
    /// The user's own launch (or a shell, an ACP agent, a relaunch of a session that keeps `Session::no_mcp`), and why.
    Own(&'static str),
}
use Site::{Internal as In, Own};

const READ_ONLY_SEAT: Internal = StaffedSeat {
    writes: false,
    edits: false,
};
const SHELL: Site = Own("a shell tab, no agent");
const ACP: Site = Own("an ACP agent the owner added");
const HANDOFF: Site = Own("the owner's continue in another agent");

const RESTART: Site = Own("a restart: keeps Session::no_mcp");

/// Every site, by file and its code line. A new site, or a changed line, fails `every_start_site_is_listed` until it is
/// listed here again, so a person reads it.
const SITES: &[(&str, &str, Site)] = &[
    ("accounts.rs", r#"let start = StartSession {"#, SHELL),
    ("accounts.rs", r#"sessions.launch(start)"#, SHELL),
    (
        "accounts.rs",
        r#"sessions.launch_account(start, variable(agent), folder.to_path_buf())"#,
        Own("a sign-in tab on an account: a shell"),
    ),
    ("acp/add.rs", r#"let start = StartSession {"#, ACP),
    (
        "acp/add.rs",
        r#"let launch = lock()?.launch_as(None, start, false)?;"#,
        ACP,
    ),
    (
        "agent_canary/turn.rs",
        r#"let launch = lock(registry)?.launch_as(None, start, false)?;"#,
        In(CanaryTurn),
    ),
    ("agent_canary/turn.rs", r#"StartSession {"#, In(CanaryTurn)),
    (
        "codex_sandbox.rs",
        r#"Launch {"#,
        Own("codex_sandbox's own Launch: Codex arguments read, nothing starts"),
    ),
    ("git_providers.rs", r#"let start = StartSession {"#, SHELL),
    ("git_providers.rs", r#".launch(start)"#, SHELL),
    (
        "http/answer.rs",
        r#"let launch = sessions.launch(session.clone());"#,
        Own("the window's Start: the owner's own launch"),
    ),
    (
        "sessions/handoff_acp/writer.rs",
        r#"let mut launch = sessions.launch(start).managed(true);"#,
        In(StaffedSeat {
            writes: true,
            edits: false,
        }),
    ),
    (
        "sessions/launch_plan.rs",
        r#"let mut start = StartSession {"#,
        In(READ_ONLY_SEAT),
    ),
    (
        "ledger/review.rs",
        r#".launch_as_review(caller.as_ref(), start, false)?"#,
        In(READ_ONLY_SEAT),
    ),
    (
        "machines.rs",
        r#".launch_as(Some(caller), session, true)?"#,
        Own("a start forwarded from another Mac: checked there"),
    ),
    (
        "policy/act.rs",
        r#".launch_as(caller.as_ref(), start, false)?"#,
        // U6's replacement writer: the lead's own start when it runs, else the core's builder seat (as a hand seat).
        In(StaffedSeat {
            writes: true,
            edits: false,
        }),
    ),
    (
        "schedule/mod.rs",
        r#"StartSession {"#,
        Own("a scheduled run: the user's own launch"),
    ),
    (
        "schedule/mod.rs",
        r#"sessions.launch_as(None, session.clone(), false)?"#,
        Own("a scheduled run"),
    ),
    ("scrollback_edit.rs", r#"let start = StartSession {"#, SHELL),
    (
        "scrollback_edit.rs",
        r#"let launch = lock()?.launch(start).owner_terminal();"#,
        SHELL,
    ),
    (
        "server/start.rs",
        r#".launch_as(caller, request, false)?"#,
        In(SideChat),
    ),
    (
        "server/worktree_op.rs",
        r#"sessions.launch(StartSession {"#,
        SHELL,
    ),
    (
        "sessions/account_use.rs",
        r#"let mut launch = self.launch(start);"#,
        Own("launch_account itself"),
    ),
    (
        "sessions/claude_modes.rs",
        r#"let mut launch = Launch {"#,
        RESTART,
    ),
    ("sessions/claude_modes.rs", r#"StartSession {"#, RESTART),
    (
        "sessions/failover.rs",
        r#"let start = StartSession {"#,
        RESTART,
    ),
    (
        "sessions/failover.rs",
        r#"let mut launch = sessions.launch(start);"#,
        RESTART,
    ),
    ("sessions/handoff_acp.rs", r#".launch(StartSession {"#, ACP),
    (
        "sessions/handoff.rs",
        r#"let start = StartSession {"#,
        HANDOFF,
    ),
    (
        "sessions/handoff.rs",
        r#"let start = StartSession {"#,
        HANDOFF,
    ),
    ("sessions/handoff.rs", r#".launch(start)"#, HANDOFF),
    (
        "sessions/seats.rs",
        r#"self.launch_as(None, start.clone(), false)"#,
        Own("a schedule's new teammate seat: the user's own launch"),
    ),
    (
        "sessions/spawn.rs",
        r#"let restored = put_back.then(|| StartSession {"#,
        Own("a resume's read-only arguments put back: keeps Session::no_mcp"),
    ),
    (
        "sessions/start.rs",
        r#"Launch {"#,
        Own("Sessions::launch: the record every launch starts from"),
    ),
    (
        "sessions/start.rs",
        r#"let mut launch = self.launch(start);"#,
        Own("launch_as itself"),
    ),
    (
        "team.rs",
        r#"let mut start = crate::api::StartSession {"#,
        Own("a lead opened from the Team view: the user's own launch"),
    ),
    (
        "team.rs",
        r#".launch_as(None, start.clone(), false)?"#,
        Own("a lead opened by the window"),
    ),
    (
        "team.rs",
        r#"Opener::Schedule(..) => sessions.scheduled_launch(mate.project.as_deref(), &start)?,"#,
        Own("a schedule's run of a teammate: the user's own launch"),
    ),
    (
        "team.rs",
        r#"Opener::Lead(caller) => sessions.launch_as(Some(caller), start.clone(), false)?,"#,
        Own("a lead opened by a lead the user started"),
    ),
    (
        "team.rs",
        r#"let start = crate::api::StartSession {"#,
        Own("a new conversation for a teammate: the user's own"),
    ),
    (
        "team/turnover.rs",
        r#"crate::api::StartSession {"#,
        Own("a coordinator's turnover: repeats launch_args, NO_MCP_ARG included"),
    ),
    ("widgets/act.rs", r#"StartSession {"#, In(WidgetAct)),
    (
        "widgets/act.rs",
        r#"let launch = lock()?.launch(act_start(home, kind, &project.dir, &name));"#,
        In(WidgetAct),
    ),
    (
        "widgets/act.rs",
        r#"let launch = lock()?.launch(act_start(home, kind, &project.dir, &name));"#,
        In(WidgetAct),
    ),
    ("worktree_setup.rs", r#".launch(StartSession {"#, SHELL),
];

/// Review finding F2: the launch list is complete. Every `StartSession {`, `launch_as(` and `.launch(` outside the tests
/// (a signature line and a comment excepted) is in `SITES`, as `process.rs` checks `Command::new`.
#[test]
fn every_start_site_is_listed() {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                if name != "tests" {
                    walk(root, &path, found);
                }
                continue;
            }
            if !name.ends_with(".rs") || name.ends_with("tests.rs") {
                continue;
            }
            let file = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let text = fs::read_to_string(&path).unwrap();
            // A test module runs from `#[cfg(test)]` + `mod x {` to the closing brace at the same indent.
            let (mut end, mut before) = (None, "");
            for line in text.lines() {
                let code = line.trim_start();
                let indent = &line[..line.len() - code.len()];
                if end.is_none() {
                    let literal = code.contains("StartSession {")
                        && !code.contains("struct StartSession")
                        && !code.starts_with("let StartSession");
                    // `Launch {`: a launch record built by hand (a restart), past `prepare`.
                    let record = (code.starts_with("Launch {") || code.contains(" Launch {"))
                        && !code.contains("struct Launch")
                        && !code.starts_with("impl ");
                    let site = literal
                        || record
                        || [
                            "launch_as(",
                            "launch_as_review(",
                            ".launch(",
                            "scheduled_launch(",
                            "launch_account(",
                        ]
                        .iter()
                        .any(|p| code.contains(p));
                    if before == "#[cfg(test)]" && code.contains("mod ") && code.ends_with('{') {
                        end = Some(format!("{indent}}}"));
                    } else if site
                        && !code.starts_with("//")
                        && !code.contains("fn ")
                        && !code.contains("-> ")
                    {
                        found.push((file.clone(), code.to_string()));
                    }
                } else if end.as_deref() == Some(line) {
                    end = None;
                }
                before = code;
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = vec![];
    walk(&root, &root, &mut found);
    found.sort();
    let mut listed: Vec<_> = SITES
        .iter()
        .map(|(f, code, _)| (f.to_string(), code.to_string()))
        .collect();
    listed.sort();
    let new: Vec<_> = found.iter().filter(|s| !listed.contains(s)).collect();
    let gone: Vec<_> = listed.iter().filter(|s| !found.contains(s)).collect();
    assert!(
        found == listed,
        "list each site in SITES as Internal or the user's own launch; not listed: {new:#?}; listed but gone: {gone:#?}"
    );
}
