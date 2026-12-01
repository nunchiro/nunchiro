//! Every launch the core starts on its own names its permission mode and starts with no MCP server of the owner's
//! (review findings #88, #160, #268, #272). `Internal` lists those launches and `argv` builds each one's command line
//! through the code that starts it. `argv` has no wildcard arm, so a new launch does not compile until it is added here.
use super::*;
use crate::agent_permission::{ALLOW_SKIP, CODEX_HOME_IN_TEST, START_IN_SKIP};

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
}
use Internal::*;

const ALL: [Internal; 7] = [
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
];

/// What a prepared launch runs with: its arguments in spawn's order, and whether the Home seat lock's hook goes in.
fn prepared(launch: Launch) -> (Vec<String>, bool) {
    let launch = launch.prepare().unwrap();
    let args = [
        &launch.permission[..],
        &launch.approved_args[..],
        &launch.start.args[..],
    ]
    .concat();
    (args, launch.home_mode.is_some())
}

/// The command line of `launch` on `kind`; None where that agent is not offered for it.
fn argv(
    core: &Sessions,
    home: &Path,
    launch: Internal,
    kind: AgentKind,
) -> Option<(Vec<String>, bool)> {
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
            Some(prepared(core.launch(start(&project, args)).owner_start()))
        }
        HomeSeat => (kind == AgentKind::Claude).then(|| {
            let seat = crate::team::Team::open(home).home();
            prepared(core.launch(start(&seat, vec![])).owner_start())
        }),
        CanaryTurn => {
            let turn = crate::agent_canary::turn_start(kind, &project, "check");
            Some(prepared(core.launch_as(None, turn, false).unwrap()))
        }
        StaffedSeat { writes, edits } => {
            let args = crate::ledger::seat_args(kind, writes, edits, false);
            Some(prepared(core.launch(start(&project, args))))
        }
        WriteWithAi => crate::text_gen::argv(kind)
            .map(|(_, args)| (args.iter().map(|s| s.to_string()).collect(), false)),
    }
}

#[test]
fn every_internal_launch_names_its_mode_and_loads_no_mcp_server() {
    let home = scratch("internal-launch");
    approve_fake_claude(&home, &[]);
    let codex = FAKE_AGENTS.get().unwrap().1.clone();
    let check =
        crate::approval::command_check(&home, AgentKind::Codex, codex, vec![], vec![]).unwrap();
    crate::approval::command_grant(&home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();
    fs::create_dir_all(home.join("team/home/notes")).unwrap();
    let core = Sessions::open(&home).unwrap();
    // The Codex config those starts read: two servers a `-c` key can name, one it cannot (a dot in its name).
    let codex_home = home.join("codex-home");
    fs::create_dir_all(&codex_home).unwrap();
    fs::write(
        codex_home.join("config.toml"),
        "[mcp_servers.mail]\ncommand = \"m\"\n[mcp_servers.db-2]\ncommand = \"d\"\n[mcp_servers.\"a.b\"]\ncommand = \"x\"\n",
    )
    .unwrap();
    CODEX_HOME_IN_TEST.set(Some(codex_home));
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
            let Some((args, hook)) = argv(&core, &home, launch, kind) else {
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
                    // Codex 0.161 has no switch for all MCP servers: each one in the config it reads is turned off by
                    // name. Not covered (docs/cli.md): servers from a project `.codex/config.toml`, a profile or a
                    // Codex plugin, and a name a `-c` key cannot spell, as "a.b" here.
                    for name in ["mail", "db-2"] {
                        let off = format!("mcp_servers.{name}.enabled=false");
                        check!(has(&["-c", &off]), "{at}: {args:?}");
                    }
                    check!(!args.iter().any(|a| a.contains("a.b")), "{at}: {args:?}");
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
