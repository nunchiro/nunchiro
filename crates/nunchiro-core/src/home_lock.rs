//! Ticket 1002 lane 1 (owner decisions E1 and E2, 2026-11-20): the Home seat lock. A Claude seat in the Home folder, or
//! a session such a seat started (in any folder), keeps the owner's claude.ai mail connector but locks it in two layers:
//! the launch flags deny the connector's known write tools and every other MCP server by wildcard, and a PreToolUse hook
//! (`decide`, run by `nunchiro hook home-lock` without the core) refuses at call time every MCP tool outside the read
//! allow list, so a tool a server adds later is refused too, and makes shell commands ask in every mode.
//! Owner decisions A and B (2026-11-20, later the same day): a yes on an Outbox card really sends, so the send tools stay
//! visible and the hook lets one through only when the core spends that yes for the call's exact content (`spend`);
//! a fourth mode, "Full access, shell included", lets shell commands run without asking.
//! Probe 2026-11-20 (Claude Code 2.1.328, ticket 1002 "Connector probe"): the hook's deny and ask hold under manual,
//! acceptEdits and `--dangerously-skip-permissions`; the Google Calendar connector does not load in the CLI, so v1 has
//! mail only.
use serde_json::Value;
use std::path::Path;

/// Settings > Permissions & Approvals: the Home seat's mode (`Mode`'s names; absent or unreadable = Ask).
pub(crate) const MODE_KEY: &str = "home.chief_mode";
/// Settings > Permissions & Approvals: `true` starts the seat with no MCP server at all, so the claude.ai account
/// connectors (mail, calendar) never load (probe 2026-11-28: `--strict-mcp-config` with an empty `--mcp-config` lists no
/// `mcp__` tool). Absent, null or false = the connectors load as before.
pub(crate) const CONNECTORS_OFF_KEY: &str = "home.connectors_off";
/// A command card's tool and how the hook binds its line (`outbox::bound`).
pub use crate::outbox::{COMMAND, bound};
/// The two connectors (the Google Calendar one did not load in the CLI on 2026-11-20); one list with the outward hook's.
pub use crate::outward::{CALENDAR, MAIL};
#[cfg(test)]
use nunchiro_safety::home_lock::GATED;
pub use nunchiro_safety::home_lock::{
    ALLOW_HOME_CONNECTORS_FLAG, ASK_SHELL, Decision, Mode, NO_CARD, NO_HOME_CONNECTORS_FLAG,
    NO_MCP_FLAG, hands_args, hands_line, name, named, nunchiro_line, skill_get_line, stage_line,
};
#[allow(unused_imports)]
pub(crate) use nunchiro_safety::home_lock::{
    HomeLockFacts, HomeLockPermit, HomeLockRefusal, MODE_NAMES, args, decide_facts, decide_verdict,
    deny_arg, deny_servers, effective, locked, reads,
};

pub(crate) fn mode(stored: Option<&Value>) -> Mode {
    named(stored.and_then(Value::as_str).unwrap_or_default())
}

/// Settings save: null (back to Ask) or one of the four names.
pub(crate) fn check(value: &Value) -> Result<(), String> {
    match value {
        Value::Null => Ok(()),
        Value::String(s) if MODE_NAMES.iter().any(|(n, _)| n == s) => Ok(()),
        _ => Err(format!(
            "{MODE_KEY}: expected \"ask\", \"accept-edits\", \"full-access\" or \"full-access-shell\""
        )),
    }
}

/// Resolves `path` by canonicalizing its nearest existing ancestor and re-joining remaining normal components.
/// Refuses relative paths, `..` in the non-existent tail, and broken or unreadable tail entries.
/// On macOS, folds a leading `/System/Volumes/Data` APFS firmlink prefix so firmlink spellings match `/Users/...`.
pub(crate) fn canonical_ancestor(path: &Path) -> Option<std::path::PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    for ancestor in path.ancestors() {
        if let Ok(mut canon) = std::fs::canonicalize(ancestor) {
            #[cfg(target_os = "macos")]
            if let Ok(rest) = canon.strip_prefix("/System/Volumes/Data") {
                canon = Path::new("/").join(rest);
            }
            let tail = path.strip_prefix(ancestor).ok()?;
            for comp in tail.components() {
                match comp {
                    std::path::Component::Normal(part) => {
                        canon.push(part);
                        match std::fs::symlink_metadata(&canon) {
                            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                            _ => return None,
                        }
                    }
                    std::path::Component::CurDir => {}
                    _ => return None,
                }
            }
            return Some(canon);
        }
    }
    None
}

/// The seat is in the Home folder or below it.
pub(crate) fn in_home(home: &Path, cwd: &Path) -> bool {
    let Some(home_dir) = canonical_ancestor(&crate::team::Team::open(home).home()) else {
        return false;
    };
    let Some(cwd_dir) = canonical_ancestor(cwd) else {
        return false;
    };
    cwd_dir.starts_with(&home_dir)
}

/// Settings save for `CONNECTORS_OFF_KEY`: null or a boolean.
pub(crate) fn check_connectors_off(value: &Value) -> Result<(), String> {
    match value {
        Value::Null | Value::Bool(_) => Ok(()),
        _ => Err(format!("{CONNECTORS_OFF_KEY}: expected true or false")),
    }
}

/// A start argument that would widen or replace the lock.
pub(crate) fn widening(args: &[String]) -> Option<&str> {
    const FLAGS: &[&str] = &[
        crate::agent_permission::ALLOW_SKIP,
        crate::agent_permission::START_IN_SKIP,
        "--permission-mode",
        "--settings",
        "--setting-sources",
        "--mcp-config",
        "--strict-mcp-config",
        "--allowedTools",
        "--allowed-tools",
        "--disallowedTools",
        "--disallowed-tools",
        "--tools",
        "--permission-prompt-tool",
        "--plugin-dir",
        "--restricted",
        "--safe-mode",
        "--bare",
        "--agents",
        "--add-dir",
    ];
    args.iter().map(String::as_str).find(|a| {
        FLAGS
            .iter()
            .any(|f| a == f || a.strip_prefix(f).is_some_and(|r| r.starts_with('=')))
    })
}

/// Only ASCII letters, digits, marks and the plain space: used by `setup_line` for local `cat` checks.
fn plain(command: &str) -> bool {
    command.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

/// The bare `nunchiro` that `command` starts with is the CLI the core ships (`exe`, the hook's own binary): the first
/// `nunchiro` on `path` (the PATH the seat's shell gets) is that file, and no folder the seat can write (`folders`: its
/// start, artifact and granted folders) is on that PATH, where it could put a `nunchiro` of its own first.
/// shortcut: the shell may add to PATH from the user's own startup files, which the hook does not read; upgrade to
/// the absolute path in every brief line if a seat is seen changing them.
pub fn own_cli(
    command: &str,
    path: Option<&std::ffi::OsStr>,
    exe: &Path,
    folders: &[std::path::PathBuf],
) -> bool {
    if command.trim_start().split(' ').next() != Some("nunchiro") {
        return false;
    }
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let dirs: Vec<_> = path
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    // A relative or empty entry is read from the shell's folder at the time, which the seat can move into: writable.
    let writable = |d: &Path| {
        if !d.is_absolute() {
            return true;
        }
        let d = real(d).unwrap_or_else(|| d.to_path_buf());
        folders
            .iter()
            .any(|f| d.starts_with(real(f).as_deref().unwrap_or(f)))
    };
    !dirs.iter().any(|d| writable(d))
        && dirs
            .iter()
            .map(|d| d.join("nunchiro"))
            .find(|f| {
                use std::os::unix::fs::PermissionsExt;
                std::fs::metadata(f)
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
            .is_some_and(|f| real(&f).is_some() && real(&f) == real(exe))
}

/// A Home seat's plain `nunchiro hands` line (`hands_line`) that reaches the shipped CLI (`own_cli`): it runs unasked
/// under every agent's lock, because the core asks the owner on its own card. `path`, `exe` and `folders` as `own_cli`.
pub fn hands_unasked(
    command: &str,
    path: Option<&std::ffi::OsStr>,
    exe: &Path,
    folders: &[std::path::PathBuf],
) -> bool {
    hands_line(command) && own_cli(command, path, exe, folders)
}

/// `hands_unasked` for a call that names `nunchiro` and its `args` apart (`hands_args`).
pub(crate) fn hands_args_unasked(
    args: &[&str],
    path: Option<&std::ffi::OsStr>,
    exe: &Path,
    folders: &[std::path::PathBuf],
) -> bool {
    hands_args(args) && own_cli("nunchiro", path, exe, folders)
}

/// `command`, a `nunchiro` line (`nunchiro_line`, `hands_line`), with its first word replaced by the CLI the core ships (`exe`, by
/// its full path, shell-quoted): whatever PATH the seat's shell has, the shipped CLI runs. The hook hands it back to
/// Claude as the call's input (`updatedInput`). None for any other line.
pub fn pin_cli(command: &str, exe: &Path) -> Option<String> {
    let rest = command.trim_start().strip_prefix("nunchiro")?;
    let exe = std::fs::canonicalize(exe).ok()?;
    let quoted = format!("'{}'", exe.to_string_lossy().replace('\'', r"'\''"));
    (nunchiro_line(command) || hands_line(command)).then(|| format!("{quoted}{rest}"))
}

/// The setup steps a seat's brief names, unasked in every mode (they asked before the seat was ready):
/// `nunchiro task list`, reading a built-in guide the brief or the `nunchiro` skill sends it to (`skill get team`,
/// `skill get nunchiro --file run.md`; neither is ever replaced by a user's file), and `cat` of a bot's SOUL file in
/// this core's `team/<bot>/` folder. Exactly that line, plain
/// ASCII, the path absolute and of `[A-Za-z0-9._/-]` only (no glob, quote or shell mark); the file resolves to
/// `<team>/<bot>/SOUL.md` (a linked bot folder or file resolves elsewhere: another session could plant one) and has one link (a hard link
/// shows another file's content). Anything else asks as before.
pub fn setup_line(home: &Path, command: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    if !plain(command) {
        return false;
    }
    let words: Vec<&str> = command.split(' ').filter(|w| !w.is_empty()).collect();
    match words[..] {
        ["nunchiro", "task", "list"]
        | ["nunchiro", "skill", "get", "team"]
        | [
            "nunchiro",
            "skill",
            "get",
            "team",
            "--file",
            "member.md" | "lead.md" | "home.md",
        ]
        | ["nunchiro", "skill", "get", "nunchiro", "--file", "run.md"] => true,
        ["cat", path]
            if path.starts_with('/')
                && path.split('/').all(|c| c != ".." && c != ".")
                && path
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b)) =>
        {
            let (Ok(team), Ok(real)) = (
                std::fs::canonicalize(home.join("team")),
                std::fs::canonicalize(path),
            ) else {
                return false;
            };
            real.file_name() == Some("SOUL.md".as_ref())
                && real.parent().and_then(Path::parent) == Some(team.as_path())
                && std::fs::symlink_metadata(&real)
                    .is_ok_and(|m| m.file_type().is_file() && m.nlink() == 1)
        }
        _ => false,
    }
}

/// Gathers OS/disk facts for a Home-locked tool call and delegates the pure decision to
/// `nunchiro_safety::home_lock::decide_facts`.
pub fn decide(tool: &str, input: &Value, mode: Mode, home: &Path) -> Decision {
    decide_locked(tool, input, mode, home, false)
}

/// Layer 2 of connectors off: gathers closed OS/disk facts (setup-line `SOUL.md` check, outbox
/// command parse, and verified Home-only server lookup) and calls the pure decision kernel.
pub fn decide_locked(tool: &str, input: &Value, mode: Mode, home: &Path, no_mcp: bool) -> Decision {
    decide_locked_for_seat(tool, input, mode, home, no_mcp, !no_mcp, None)
}

/// Seat-aware Layer 2 Home-lock decision: enforces opt-in `allow_home_connectors`, per-bot
/// `grants.json` filtering on `home_only` servers, and seat-scoped `nunchiro skill get <name>`.
pub fn decide_locked_for_seat(
    tool: &str,
    input: &Value,
    mode: Mode,
    home: &Path,
    no_mcp: bool,
    allow_home_connectors: bool,
    bot_id: Option<&str>,
) -> Decision {
    let command = input.get("command").and_then(Value::as_str);
    let dangerously_disable_sandbox = input
        .get("dangerouslyDisableSandbox")
        .is_some_and(|v| v != &Value::Bool(false));
    let is_setup_line = tool == "Bash" && command.is_some_and(|c| setup_line(home, c));
    let is_seat_skill_get = tool == "Bash"
        && bot_id.is_some_and(|bid| {
            command.and_then(skill_get_line).is_some_and(|skill| {
                crate::team::bot_skills::has_bot_skill(&home.join("team"), bid, skill)
            })
        });
    let is_outbox_command =
        tool == "Bash" && command.is_some_and(|c| crate::outbox::command_words(c).is_ok());
    let is_verified_home_only_server = !no_mcp
        && tool
            .strip_prefix("mcp__")
            .and_then(|rest| rest.split_once("__"))
            .is_some_and(|(server, name)| {
                !name.is_empty()
                    && server != MAIL
                    && server != CALENDAR
                    && crate::extensions::is_verified_home_only_server(home, server)
                    && bot_id.is_none_or(|bid| bot_grants_home_server(home, bid, server))
            });
    decide_facts(&HomeLockFacts {
        tool,
        command,
        dangerously_disable_sandbox,
        mode,
        no_mcp,
        allow_home_connectors,
        is_setup_line,
        is_seat_skill_get,
        is_outbox_command,
        is_verified_home_only_server,
    })
}

fn bot_grants_home_server(home: &Path, bot_id: &str, server: &str) -> bool {
    match crate::team::reach::load(home, bot_id) {
        Ok(Some(r)) if !r.private => return false,
        Err(_) => return false,
        Ok(Some(_)) | Ok(None) => {}
    }
    crate::team::grants::load(home, bot_id)
        .ok()
        .flatten()
        .is_some_and(|g| g.mcp.iter().any(|m| m == server))
}

/// Asks the core over `sock` to spend the owner's yes for this exact call (`Request::OutboxSpend`, lane 2: the card's
/// id once as `Reply::Text`, else an error), hashed as the card was (`approval::outward_call_hash`). Ok only on that
/// reply; a core that is down, slow, older or refusing, or any other reply, is an Err (fail closed).
pub fn spend(sock: &Path, token: &str, tool: &str, input: &Value) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Read, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(sock).map_err(|e| e.to_string())?;
    let wait = Some(std::time::Duration::from_secs(5));
    stream.set_read_timeout(wait).map_err(|e| e.to_string())?;
    stream.set_write_timeout(wait).map_err(|e| e.to_string())?;
    let envelope = crate::api::Envelope {
        token: token.into(),
        request: crate::api::Request::Approval(crate::api::ApprovalReq::OutboxSpend {
            tool: tool.into(),
            args_hash: crate::approval::outward_call_hash(tool, input),
        }),
    };
    let mut bytes = serde_json::to_vec(&envelope).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    stream.write_all(&bytes).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(stream.take(65536))
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    match serde_json::from_str::<crate::api::Response>(&line).map_err(|e| e.to_string())? {
        Ok(crate::api::Reply::Text { text }) => Ok(text),
        Ok(_) => Err("unexpected core reply".into()),
        Err(e) => Err(e),
    }
}

/// The hook's stdout for a decision (none for `Mode`).
pub fn hook_output(decision: &str, reason: &str) -> Value {
    serde_json::json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": decision,
        "permissionDecisionReason": reason,
    }})
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn absent_or_unreadable_mode_is_ask() {
        assert_eq!(mode(None), Mode::Ask);
        assert_eq!(mode(Some(&json!(3))), Mode::Ask);
        assert_eq!(mode(Some(&json!("full-access-shell"))), Mode::FullShell);
        assert!(check(&json!("auto")).is_err() && check(&json!("full-access-shell")).is_ok());
    }

    #[test]
    fn connectors_off_adds_the_strict_empty_mcp_config_only_when_set() {
        let strict = |a: &[String]| a.iter().any(|w| w == "--strict-mcp-config");
        for m in [Mode::Ask, Mode::FullShell] {
            assert!(!strict(&args(m, &[], false)));
            let on = args(m, &[], true);
            assert!(strict(&on) && locked(&on), "{on:?}");
            assert!(on.ends_with(&s(&[
                "--strict-mcp-config",
                r#"--mcp-config={"mcpServers":{}}"#
            ])));
        }
        assert!(
            check_connectors_off(&json!(true)).is_ok()
                && check_connectors_off(&json!(null)).is_ok()
        );
        assert!(check_connectors_off(&json!("yes")).is_err());
        // Layer 2: with the flag every MCP tool is refused, a read and a gated send too; built-ins are unchanged.
        let home = Path::new("/nonexistent-home");
        let (read, send) = (
            format!("mcp__{MAIL}__get_thread"),
            format!("mcp__{MAIL}__send_message"),
        );
        for tool in [read.as_str(), send.as_str(), "mcp__fake__list"] {
            assert!(
                matches!(
                    decide_locked(tool, &json!({}), Mode::Full, home, true),
                    Decision::Deny(_)
                ),
                "{tool}"
            );
        }
        assert_eq!(
            decide_locked(&read, &json!({}), Mode::Full, home, false),
            decide(&read, &json!({}), Mode::Full, home)
        );
        assert_eq!(
            decide_locked("Read", &json!({}), Mode::Ask, home, true),
            Decision::Mode
        );
    }

    #[test]
    fn argv_per_mode_and_rule_six() {
        let servers = s(&["memo", "claude_ai_Claude_Docs"]);
        assert_eq!(
            args(Mode::Ask, &servers, false)[..2],
            s(&["--permission-mode", "manual"])
        );
        for m in [Mode::AcceptEdits, Mode::Full, Mode::FullShell] {
            assert_eq!(
                args(m, &servers, false)[..2],
                s(&["--permission-mode", "acceptEdits"])
            );
        }
        // A schedule, a lead's open or a child never runs above Accept edits (rule 6, M8).
        assert_eq!(effective(Mode::FullShell, false), Mode::AcceptEdits);
        assert_eq!(effective(Mode::Full, false), Mode::AcceptEdits);
        assert_eq!(effective(Mode::Ask, false), Mode::Ask);
        assert_eq!(effective(Mode::FullShell, true), Mode::FullShell);
        for m in [Mode::Ask, Mode::AcceptEdits, Mode::Full, Mode::FullShell] {
            let a = args(m, &servers, false);
            assert!(locked(&a) && a.contains(&"--restricted".to_string()));
            assert!(a.contains(&"--tools=Read,Grep,Glob,Edit,Write,Bash".to_string()));
            // No mode is Skip permissions (M3).
            assert!(!a.iter().any(|x| x.contains("dangerously")), "{a:?}");
            let deny = a.last().unwrap();
            assert!(deny.starts_with("--disallowedTools=") && !deny.contains(' '));
            for t in [
                "mcp__claude_ai_Gmail__forward",
                "mcp__claude_ai_Gmail__reply",
                "mcp__claude_ai_Google_Calendar__delete_event",
                "mcp__memo__*",
            ] {
                assert!(deny.split(',').any(|x| x == t), "{t}");
            }
            // Decision A: the gated send tools stay visible (the hook gates them); reads stay too.
            for t in ["send_message", "create_event", "search_threads"] {
                assert!(
                    !deny.split(',').any(|x| x.ends_with(&format!("__{t}"))),
                    "{t}"
                );
            }
        }
        assert!(!locked(&s(&["--permission-mode", "manual"])));
        assert_eq!(widening(&s(&["--restricted"])), Some("--restricted"));
        assert_eq!(widening(&s(&["--add-dir=/"])), Some("--add-dir=/"));
    }

    #[test]
    fn hook_fails_closed_and_shell_follows_the_mode() {
        let none = json!({});
        let bash = |c: &str| json!({"command": c});
        let home = Path::new("/nonexistent-home");
        let d = |tool: &str, m| decide(tool, &none, m, home);
        for tool in [
            "mcp__claude_ai_Gmail__search_threads",
            "mcp__claude_ai_Google_Calendar__list_events",
        ] {
            assert_eq!(d(tool, Mode::AcceptEdits), Decision::Mode, "{tool}");
            assert!(matches!(d(tool, Mode::Full), Decision::Allow(_)), "{tool}");
        }
        // Fable review R3: the file tools are never a hook yes, in any mode.
        for tool in ["Read", "Edit", "Write", "Grep", "Glob"] {
            for m in [Mode::Ask, Mode::Full, Mode::FullShell] {
                assert_eq!(d(tool, m), Decision::Mode, "{tool}");
            }
        }
        for tool in [
            "mcp__claude_ai_Gmail__send_message",
            "mcp__claude_ai_Google_Calendar__create_event",
        ] {
            for m in [Mode::Ask, Mode::FullShell] {
                assert_eq!(d(tool, m), Decision::Spend, "{tool}");
            }
        }
        // A write tool, a tool a later connector version adds, another server (Nunchiro's own sealed ones too: owner R2),
        // a malformed name, a built-in that is not on the list (one a later Claude adds too): refused in every mode.
        for tool in [
            "mcp__claude_ai_Gmail__reply",
            "mcp__claude_ai_Gmail__create_draft",
            "mcp__claude_ai_Gmail__schedule_send",
            "mcp__claude_ai_Claude_Docs__guide",
            "mcp__browser__open",
            "mcp__plugin_x_mail__send",
            "mcp__claude_ai_Gmail",
            "WebFetch",
            "RemoteTrigger",
            "SendMessage",
            "Agent",
            "Monitor",
            "NewToolFromLater",
        ] {
            assert!(
                matches!(d(tool, Mode::FullShell), Decision::Deny(_)),
                "{tool}"
            );
        }
        // Decision B: Bash asks in Full access (one plain `nunchiro` line on the verb list excepted) and not in "Full
        // access, shell included".
        let b = |c: &str, m| decide("Bash", &bash(c), m, home);
        assert!(matches!(b("echo hi", Mode::Full), Decision::Ask(_)));
        for line in [
            "nunchiro task list",
            "nunchiro outbox stage --tool t --args '{}'",
            "nunchiro memory add x",
            "nunchiro agent list",
        ] {
            assert!(matches!(b(line, Mode::Full), Decision::Allow(_)), "{line}");
        }
        assert!(matches!(
            b("nunchiro agent list", Mode::AcceptEdits),
            Decision::Ask(_)
        ));
        for line in [
            "nunchiro x; osascript",
            "nunchiro task $(id)",
            "X=1 nunchiro task list",
            "nunchiro task list\nosascript",
            "nunchiro task list | sh",
            "nunchirox task",
            "nunchiro serve restart",
            "nunchiro worktree open --path /x",
            "nunchiro widget run x",
            "nunchiro machine add x",
            "nunchiro --machine m task list",
            "nunchiro task list --machine=m",
            "nunchiro\u{a0}task\u{a0}x/y",
            "nunchiro task\u{2028}list",
            "nunchiro",
        ] {
            assert!(matches!(b(line, Mode::Full), Decision::Ask(_)), "{line}");
        }
        assert!(matches!(b("ls -la", Mode::FullShell), Decision::Allow(_)));
        assert!(matches!(
            b("osascript -e x", Mode::FullShell),
            Decision::Ask(_)
        ));
        assert_eq!(
            (named("full-access-shell"), named("bogus")),
            (Mode::FullShell, Mode::Ask)
        );
    }

    // A bot-task trial: the chief of staff's first turn asked twice before it was ready, for the two setup steps its
    // brief names. Those two run unasked in every mode; any other line, file or form still asks.
    // The room's check only reads the seat's own messages (the core tells the seat to run it): exactly that line
    // runs unasked in every mode, and nothing beside it.
    #[test]
    fn the_rooms_check_runs_unasked_and_nothing_beside_it() {
        let home = std::env::temp_dir().join(format!("home-lock-check-{}", std::process::id()));
        let b = |c: &str, m| decide("Bash", &json!({ "command": c }), m, &home);
        for m in [Mode::Ask, Mode::AcceptEdits, Mode::Full] {
            assert!(
                matches!(b("nunchiro agent check", m), Decision::Allow(_)),
                "{m:?}"
            );
        }
        for line in [
            "nunchiro agent check; rm -rf x",
            "nunchiro agent check && rm -rf x",
            "nunchiro agent check > x",
            "nunchiro agent check $(x)",
            "nunchiro agent check --machine x",
            "nunchiro agent check x",
            "nunchiro\tagent check",
            "nunchiro agent\ncheck",
            "X=1 nunchiro agent check",
            "nunchiro agent send Lead hello",
            "nunchiro agent list",
        ] {
            for m in [Mode::Ask, Mode::AcceptEdits] {
                assert!(!matches!(b(line, m), Decision::Allow(_)), "{line:?} {m:?}");
            }
        }
    }

    #[test]
    fn the_seats_own_setup_steps_run_unasked() {
        let home = std::env::temp_dir().join(format!("home-lock-setup-{}", std::process::id()));
        let bot = home.join("team/593a1861");
        std::fs::create_dir_all(&bot).unwrap();
        std::fs::write(bot.join("SOUL.md"), "who I am").unwrap();
        std::fs::write(bot.join("MEMORY.md"), "notes").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", bot.join("LINK.md")).unwrap();
        let other = home.join("team/other");
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", other.join("SOUL.md")).unwrap();
        let away = home.join("away");
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(away.join("SOUL.md"), "not a bot").unwrap();
        std::os::unix::fs::symlink(&away, home.join("team/linked")).unwrap();
        std::fs::create_dir_all(home.join("team/hard")).unwrap();
        std::fs::hard_link(away.join("SOUL.md"), home.join("team/hard/SOUL.md")).unwrap();
        let b = |c: &str, m| decide("Bash", &json!({ "command": c }), m, &home);
        let soul = format!("cat {}", bot.join("SOUL.md").display());
        for m in [Mode::Ask, Mode::AcceptEdits, Mode::Full] {
            assert!(
                matches!(b("nunchiro task list", m), Decision::Allow(_)),
                "{m:?}"
            );
            assert!(matches!(b(&soul, m), Decision::Allow(_)), "{m:?}");
        }
        for line in [
            "nunchiro task list --all-places".to_string(),
            "nunchiro agent list".into(),
            "nunchiro task list; rm -rf x".into(),
            "nunchiro\ntask\nlist".into(),
            soul.replace(' ', "\n"),
            format!("{soul}; rm -rf x"),
            format!("{soul} /etc/hosts"),
            format!("cat {}", bot.join("MEMORY.md").display()),
            format!("cat {}", bot.join("LINK.md").display()),
            format!("cat {}", other.join("SOUL.md").display()),
            format!("cat {}", bot.join("../593a1861/SOUL.md").display()),
            format!("cat {}", home.join("SOUL.md").display()),
            format!("less {}", bot.join("SOUL.md").display()),
            // Acceptance review: Unicode and control spaces the shell does not split on, a glob, a relative path, a
            // linked bot folder, a hard link.
            soul.replace(' ', "\u{a0}"),
            soul.replace(' ', "\u{b}"),
            soul.replace(' ', "\u{c}"),
            soul.replace(' ', "\u{85}"),
            soul.replace(' ', "\u{2028}"),
            soul.replace(' ', "\t"),
            "nunchiro\u{a0}task\u{a0}list".into(),
            format!("cat {}", home.join("team/*/SOUL.md").display()),
            format!("cat {}", home.join("team/59?a1861/SOUL.md").display()),
            "cat team/593a1861/SOUL.md".into(),
            format!("cat {}", home.join("team/linked/SOUL.md").display()),
            format!("cat {}", home.join("team/hard/SOUL.md").display()),
        ] {
            assert!(matches!(b(&line, Mode::Ask), Decision::Ask(_)), "{line}");
        }
        let _ = std::fs::remove_dir_all(home);
    }

    // The briefs send a seat to these built-in guides: reading them runs unasked, and no other `skill get` does.
    #[test]
    fn the_briefs_built_in_guides_run_unasked() {
        let home = Path::new("/nonexistent-home");
        let b = |c: &str, m| decide("Bash", &json!({ "command": c }), m, home);
        for line in [
            "nunchiro skill get team",
            "nunchiro skill get team --file member.md",
            "nunchiro skill get team --file lead.md",
            "nunchiro skill get team --file home.md",
            "nunchiro skill get nunchiro --file run.md",
        ] {
            for m in [Mode::Ask, Mode::AcceptEdits] {
                assert!(matches!(b(line, m), Decision::Allow(_)), "{line} {m:?}");
            }
        }
        for line in [
            "nunchiro skill get orchestration",
            "nunchiro skill get orchestration --file guide.md",
            "nunchiro skill get nunchiro",
            "nunchiro skill get nunchiro --file dialogs.md",
            "nunchiro skill get nunchiro --full",
            "nunchiro skill get team --full",
            "nunchiro skill get team --file ../etc/passwd",
            "nunchiro skill get team --file run.md",
            "nunchiro skill get team --file home.md --full",
            "nunchiro skill get team --machine m",
            "nunchiro skill get team; rm -rf x",
            "nunchiro skill get team && rm -rf x",
            "nunchiro skill get team | sh",
            "nunchiro skill get team > x",
            "nunchiro skill get team\nrm -rf x",
            "nunchiro skill get nunchiro --file run.md;id",
            "X=1 nunchiro skill get team",
        ] {
            for m in [Mode::Ask, Mode::AcceptEdits] {
                assert!(matches!(b(line, m), Decision::Ask(_)), "{line:?} {m:?}");
            }
        }
    }

    /// A stand-in core for `OutboxSpend` (lane 2's rule: the card id once for the one approved hash, Err otherwise); it
    /// checks the request is the typed one and that the hook hashes as lane 2 does.
    #[test]
    fn spend_allows_an_approved_call_once_and_fails_closed() {
        use std::io::{BufRead, BufReader, Write};
        let dir = std::env::temp_dir().join(format!("home-lock-spend-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("core.sock");
        let tool = "mcp__claude_ai_Gmail__send_message";
        let input = json!({"to": "a@example.org", "subject": "Q4", "body": "Draft"});
        let approved = crate::approval::outward_call_hash(tool, &input);
        // Core down: no socket.
        assert!(spend(&sock, "t", tool, &input).is_err());
        let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        let core = std::thread::spawn(move || {
            let mut spent = false;
            for _ in 0..3 {
                let (stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let v: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(
                    (v["token"].as_str(), v["request"]["op"].as_str()),
                    (Some("t"), Some("outbox_spend"))
                );
                let ok = !spent && v["request"]["args_hash"] == approved.as_str();
                spent |= ok;
                let reply = if ok {
                    json!({"Ok": {"type": "text", "text": "c1"}})
                } else {
                    json!({"Err": "no card"})
                };
                (&stream)
                    .write_all(format!("{reply}\n").as_bytes())
                    .unwrap();
            }
        });
        let changed = json!({"to": "a@example.org", "subject": "Q4", "body": "Draft!"});
        assert!(spend(&sock, "t", tool, &changed).is_err(), "changed text");
        assert_eq!(
            spend(&sock, "t", tool, &input).as_deref(),
            Ok("c1"),
            "the approved call"
        );
        assert!(spend(&sock, "t", tool, &input).is_err(), "a second call");
        core.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Ticket 1130 S1: every tool the Outbox gates is one the outward list names, so every other session asks for it.
    #[test]
    fn t1130_gated_tools_are_outward() {
        for (server, name) in GATED {
            assert!(
                crate::outward::kind(&format!("mcp__{server}__{name}"), &serde_json::Value::Null)
                    .is_some(),
                "{name}"
            );
        }
    }

    #[test]
    fn deny_servers_names_all_others() {
        let got = deny_servers(
            s(&["memo", "rea", "own", "bad,name"]),
            s(&[
                "claude.ai Gmail",
                "claude.ai Claude Docs",
                "claude.ai Google Calendar",
            ]),
        );
        assert_eq!(got, s(&["claude_ai_Claude_Docs", "memo", "own", "rea"]));
    }

    // A bare `nunchiro` runs unasked only when it is the CLI the core ships: first on PATH, with no folder the seat can
    // write on PATH.
    #[test]
    fn a_nunchiro_line_must_reach_the_shipped_cli() {
        let root = std::env::temp_dir().join(format!("nunchiro-owncli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (ship, plant, granted) = (root.join("ship"), root.join("plant"), root.join("granted"));
        for d in [&ship, &plant, &granted] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("nunchiro"), "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(d.join("nunchiro"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        let exe = ship.join("nunchiro");
        let path = |dirs: &[&std::path::Path]| std::env::join_paths(dirs).unwrap();
        let ok = |p: &std::ffi::OsStr, folders: &[std::path::PathBuf]| {
            own_cli("nunchiro task list", Some(p), &exe, folders)
        };
        assert!(ok(&path(&[&ship]), &[]));
        assert!(!ok(&path(&[&plant, &ship]), &[]), "another nunchiro first");
        assert!(
            !ok(&path(&[&ship, &granted]), std::slice::from_ref(&granted)),
            "a writable folder on PATH"
        );
        assert!(!ok(&path(&[&root]), &[]), "no nunchiro at all");
        assert!(!own_cli(
            "/x/nunchiro task list",
            Some(&path(&[&ship])),
            &exe,
            &[]
        ));
        // A file named nunchiro that cannot run is passed over, as the shell passes it.
        let noexec = root.join("noexec");
        std::fs::create_dir_all(&noexec).unwrap();
        std::fs::write(noexec.join("nunchiro"), "x").unwrap();
        assert!(
            ok(&path(&[&noexec, &ship]), &[]),
            "a file that cannot run is skipped"
        );
        // A relative or empty entry is read from wherever the shell is: as good as writable.
        let rel = std::ffi::OsString::from(format!("bin:{}", ship.display()));
        assert!(!ok(&rel, &[]), "a relative entry");
        let empty = std::ffi::OsString::from(format!(":{}", ship.display()));
        assert!(!ok(&empty, &[]), "an empty entry");
        // The pinned line names the shipped CLI by its full path, quoted; any other line is not pinned.
        let real = std::fs::canonicalize(&exe).unwrap();
        assert_eq!(
            pin_cli("nunchiro task list", &exe).as_deref(),
            Some(format!("'{}' task list", real.display()).as_str())
        );
        assert_eq!(pin_cli("ls -la", &exe), None);
        assert_eq!(pin_cli("nunchiro task list; rm -rf x", &exe), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn home_ask_words_ask_even_in_full_shell_mode() {
        let base = std::env::temp_dir().join(format!(
            "nunchiro-hl-ask-{}",
            crate::store::new_id().unwrap()
        ));
        for cmd in [
            "osascript -e '1'",
            "shortcuts run SendMail",
            "open -a Mail",
            "open -g -a Notes",
        ] {
            let decision = decide("Bash", &json!({"command": cmd}), Mode::FullShell, &base);
            assert!(
                matches!(decision, Decision::Ask(_)),
                "expected Ask in FullShell for {cmd}, got {decision:?}"
            );
        }
    }
}
