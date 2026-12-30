//! Ticket 1130 S1 (owner yes 2026-11-25, owner-packet-1130 item 1): which tool calls act outside the Mac in the
//! owner's name, so they ask in every session whatever its permission mode (`nunchiro hook outward`). Fail closed
//! (lead, round 2): an MCP tool asks by its operation name whatever its server, and a Bash command asks when its text
//! holds a publisher word in any spelling the text matcher cannot rule out. One extra card is fine; a missed send is
//! not. `git push` and `gh pr create` are the normal work of a project session and stay out.
//! shortcut: a text matcher, so a command built at run time (`$'\x70ublish'`, a variable, an alias, a script that
//! publishes, or an argument assembled through a file such as `printf create >f; xargs -a f gh release`) passes;
//! upgrade to an OS-level guard if an agent is ever seen hiding one.
use serde_json::Value;

#[cfg(test)]
#[path = "outward_hand_back_tests.rs"]
mod outward_hand_back_tests;
#[cfg(test)]
#[path = "outward_home_tests.rs"]
mod outward_home_tests;
#[cfg(test)]
#[path = "outward_note_tests.rs"]
mod outward_note_tests;
#[cfg(test)]
#[path = "outward_sinks_tests.rs"]
mod outward_sinks_tests;
#[cfg(test)]
#[path = "outward_stderr_tests.rs"]
mod outward_stderr_tests;

pub use nunchiro_safety::outward::{CALENDAR, Kind, MAIL, one_plain_command, publishes_in_home};
#[allow(unused_imports)]
pub(crate) use nunchiro_safety::outward::{
    OutwardApproval, OutwardFacts, OutwardPermit, OutwardRefusal, OutwardSink, OutwardTarget,
    SHELL_RESERVED, classify_tool, classify_tool_in_home, classify_tool_in_project, decide_outward,
    is_env_assignment, publishes, publishes_apart, publishes_beside, tokenize_statements,
};

/// Is this call (the hook's `tool_name` and `tool_input`) outward, and of which kind.
/// Delegates pure classification to `nunchiro_safety::outward::classify_tool`.
pub fn kind(tool: &str, input: &Value) -> Option<Kind> {
    classify_tool(tool, input.get("command").and_then(Value::as_str))
}

/// Same as `kind`, plus macOS Home-seat desktop-launch / automation ask words
/// (`osascript`, `shortcuts run`, and `open -a`).
pub fn kind_in_home(tool: &str, input: &Value) -> Option<Kind> {
    classify_tool_in_home(tool, input.get("command").and_then(Value::as_str))
}

/// Same as `kind`, only for the hook of a Claude or Codex seat in a project (`classify_tool_in_project`).
pub fn kind_in_project(tool: &str, input: &Value) -> Option<Kind> {
    classify_tool_in_project(tool, input.get("command").and_then(Value::as_str))
}

/// What the agent reads when its stopped command goes back to it. Fixed words: nothing of the command is repeated, and
/// no other way to the same act is named.
pub const GOES_BACK: &str = "Not run; it is neither a refusal of an act nor a permission for it. To change a file, use the edit or write tool. To read, use the read tool or one short command. Put an outward act alone in its own command, written in full; the user then gets a card for it. Do not try the same act in another form.";
/// How often that happens in one turn. After it the owner's card comes.
const RETURNS: u8 = 2;

/// How many stopped commands of one session went back to its agent in the present turn.
#[derive(Default)]
pub(crate) struct Returns {
    turn: u64,
    used: u8,
}
impl Returns {
    /// Whether one more goes back. `turn` is the core's own number, never the caller's, and only a higher one starts a
    /// new count.
    pub(crate) fn one_more(&mut self, turn: u64) -> bool {
        if turn > self.turn {
            *self = Self { turn, used: 0 };
        }
        let more = self.used < RETURNS;
        self.used += u8::from(more);
        more
    }
}

/// The tools that Claude runs the hook for: `Monitor` runs a shell command too.
pub const CLAUDE_MATCHER: &str = "Bash|Monitor|mcp__.*";
/// The tools that Codex runs the hook for, a part of the hook's trust hash (probe 2026-11-26, Codex 0.161.0: a shell
/// command arrives as `Bash` with `tool_input.command`, an MCP tool as `mcp__<server>__<tool>`).
pub const MATCHER: &str = "Bash|mcp__.*";
/// Where Codex keeps a `-c` hook's trust: the session-flags layer, PreToolUse, first group, first handler.
const CODEX_KEY: &str = "/<session-flags>/config.toml:pre_tool_use:0:0";

/// Ticket 1149: the arguments that give every Codex start the outward hook `command` (`nunchiro hook outward
/// --codex`), with or without Nunchiro's other hooks; `general` is Nunchiro's own PreToolUse hook when this start
/// passes it (a second `-c hooks.PreToolUse` would replace the first, so both ride in one list, the outward hook
/// first). Codex runs an untrusted hook only under `--dangerously-bypass-hook-trust`, which would also run a
/// project's unreviewed hooks, so this one hook is trusted by its own hash instead (`hooks.state`, as Orca's
/// `computeCodexTrustedHash`); `enabled=true` and `features.hooks=true` keep a config layer from turning it off
/// (session flags outrank the user's and the project's config). All are `-c` values, which a Codex that does not know
/// a key ignores (`--enable` of an unknown feature ends the start), so the hook-less start still starts. Probe
/// 2026-11-26: Codex has no "ask", and a hook that fails or times out lets the tool run, so the hook holds for the
/// card itself and its timeout is longer than its own wait.
/// shortcut: the hash is Codex 0.161's rule (sha256 of the hook's identity as sorted JSON); a Codex that changes it
/// leaves the hook untrusted and off. Upgrade to asking `codex app-server` (`hooks/list`) when a release changes it;
/// `t1149_codex_args_trust_only_the_outward_hook` pins the value the real 0.161.0 reports.
pub fn codex_args(command: &str, general: Option<&str>) -> Vec<String> {
    codex_args_trusting(command, general, None)
}

/// Codex's trust hash of one `-c` hook handler: sha256 of its identity as sorted JSON, `matcher` only when its group
/// has one. Probe 2026-12-10, Codex 0.174.0: equal to `hooks/list`'s `currentHash` for a group with a matcher and
/// for one without.
fn codex_hash(event: &str, command: &str, timeout: u64, matcher: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let text = |s: &str| serde_json::to_string(s).unwrap();
    let matcher = matcher
        .map(|m| format!(r#","matcher":{}"#, text(m)))
        .unwrap_or_default();
    let identity = format!(
        r#"{{"event_name":{},"hooks":[{{"async":false,"command":{},"timeout":{timeout},"type":"command"}}]{matcher}}}"#,
        text(&snake(event)),
        text(command),
    );
    Sha256::digest(identity.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Codex's name of a hook event in its keys and identities: `SessionStart` is `session_start`.
fn snake(event: &str) -> String {
    let mut out = String::new();
    for c in event.chars() {
        if c.is_ascii_uppercase() && !out.is_empty() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The session-flags key of a `-c` hook: its event, group and handler.
fn codex_key(event: &str, group: usize) -> String {
    format!("/<session-flags>/config.toml:{}:{group}:0", snake(event))
}

/// Nunchiro's own hooks other than PreToolUse (`(event, command)`), one `-c hooks.<event>` each, as a Codex start
/// passes them.
pub fn codex_hook_lines(lines: &[(String, String)]) -> Vec<String> {
    lines
        .iter()
        .flat_map(|(event, command)| {
            let command = serde_json::to_string(command).unwrap();
            [
                "-c".to_string(),
                format!(
                    "hooks.{event}=[{{hooks=[{{type=\"command\",command={command},timeout=2}}]}}]"
                ),
            ]
        })
        .collect()
}

/// `codex_args`, and with `trusted` (Nunchiro's other hook lines of a start without `--dangerously-bypass-hook-trust`,
/// a confined Home seat) each of those and the general PreToolUse entry trusted by its own hash too: Codex runs no
/// untrusted `-c` hook, so the seat would never report its conversation.
pub fn codex_args_trusting(
    command: &str,
    general: Option<&str>,
    trusted: Option<&[(String, String)]>,
) -> Vec<String> {
    let text = |s: &str| serde_json::to_string(s).unwrap();
    let timeout = crate::queue::HOLD_HOOK_TIMEOUT_SECS;
    let general_group = general
        .map(|g| {
            format!(
                ",{{hooks=[{{type=\"command\",command={},timeout=2}}]}}",
                text(g)
            )
        })
        .unwrap_or_default();
    let mut state = vec![(
        CODEX_KEY.to_string(),
        codex_hash("PreToolUse", command, timeout, Some(MATCHER)),
    )];
    if let Some(lines) = trusted {
        if let Some(g) = general {
            state.push((
                codex_key("PreToolUse", 1),
                codex_hash("PreToolUse", g, 2, None),
            ));
        }
        for (event, line) in lines {
            state.push((codex_key(event, 0), codex_hash(event, line, 2, None)));
        }
    }
    let state = state
        .iter()
        .map(|(key, hash)| {
            format!(
                "{}={{trusted_hash=\"sha256:{hash}\",enabled=true}}",
                text(key)
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    vec![
        "-c".into(),
        "features.hooks=true".into(),
        "-c".into(),
        format!(
            "hooks.PreToolUse=[{{matcher={},hooks=[{{type=\"command\",command={},timeout={timeout}}}]}}{general_group}]",
            text(MATCHER),
            text(command)
        ),
        "-c".into(),
        format!("hooks.state={{{state}}}"),
    ]
}

/// Ticket 1150: `codex app-server`'s `hooks/list` answer says the outward hook will run: it is listed under the
/// session-flags key, on, and trusted (its hash is the one `codex_args` named). Probe 2026-11-26, Codex 0.161.0: under
/// a managed policy that allows managed hooks only (`allow_managed_hooks_only` in `/etc/codex/requirements.toml`, a
/// device profile or the workspace's cloud requirements) the list is empty, the hook never runs and a shell command
/// and an MCP tool run with no card; with another hash the hook is listed as "modified" and does not run either.
/// A confined seat's start asks for each of `keys` too (`CodexAsk::hooks`): every Nunchiro hook it passes.
fn codex_hook_listed(list: &Value, keys: &[String]) -> bool {
    let hooks = |cwd: &Value| cwd["hooks"].as_array().cloned().unwrap_or_default();
    let all: Vec<Value> = list["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(hooks)
        .collect();
    let on = |key: &str| {
        all.iter()
            .any(|h| h["key"] == key && h["enabled"] == true && h["trustStatus"] == "trusted")
    };
    on(CODEX_KEY) && keys.iter().all(|k| on(k))
}

/// Else Codex adds its own skills to its home when it starts, the question's run too. On the command line, since that is
/// stronger than each config file, also the one of a folder that `--cd` names.
pub(crate) const OWN_SKILLS_OFF: [&str; 2] = ["-c", "skills.bundled.enabled=false"];

/// The one absolute deadline for the start check: from starting the asked Codex to its `hooks/list` answer (and the
/// policy read that only picks the refusal's words). Measured 2026-11-26 on an Apple-silicon Mac while 2 rustc ran: live
/// Codex 0.161.0 answered both in 98 to 357 ms (20 cold starts, median 149), the tests' Python fake in at most 263 ms.
/// 10 s is about 28 times the slowest, and twice the 5 s a loaded CI runner's fake once took (the old bound per
/// question). A caller waits longer for a start's reply than the whole start may take (`server::wait::START_REPLY_WAIT`).
/// A Codex still silent at the deadline is refused, never taken as a yes. The wait is off the registry lock (`Launch::ask_codex`), so it
/// holds that one start only.
pub(crate) const CODEX_ASK_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

/// Ticket 1150: what a Codex start asks its Codex with: the session's program, folder and environment (before its own
/// identity) and the outward hook's command (`sessions::spawn::codex_ask`). Two that are equal are the same start:
/// `Sessions::spawn` starts a Codex only when the one it is about to run equals one that answered yes off the lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodexAsk {
    pub(crate) program: String,
    pub(crate) cwd: std::path::PathBuf,
    pub(crate) env: std::collections::BTreeMap<String, String>,
    pub(crate) command: String,
    /// A confined Codex seat's Seatbelt policy and the profile path the question runs under
    /// (`sandbox::daily::ask_profile`): its Codex home is the seat's own, which the seat can write.
    pub(crate) sandbox: Option<(String, std::path::PathBuf)>,
    /// A confined seat's other Nunchiro hooks `(event, command)`, PreToolUse's general one included: it starts without
    /// the bypass flag, so each must be listed trusted too.
    pub(crate) hooks: Option<Vec<(String, String)>>,
}

impl CodexAsk {
    /// Ticket 1150: a Codex that will not run the outward hook is not started (nothing silent: its outward actions
    /// would run with no card). No config file is read for this, since the policy can come from a file, a device
    /// profile or the account's workspace: the Codex about to start is asked itself, with the same hook arguments,
    /// which hooks it would run. Plugins are off for the question (as the reset reader's, `codex_reset::ARGV`): they
    /// are not what is asked, and Codex then skips their network reads. Round 2 (Codex look P1): only a yes starts
    /// it. No answer, a slow one, a program that is no app-server and any error refuse the start, as a no does;
    /// `Err` is the reason, for the person who started it. Never called under the registry lock (P2).
    /// shortcut: the answer is read once, at the start; a policy that reaches a running session later is not seen
    /// until its next start. Upgrade to asking again on Codex's own config-change notice if it ever sends one.
    pub(crate) fn runs_hook(&self) -> Result<(), String> {
        // A unit test that forgot its fake would run the installed codex on the owner's own Codex folder.
        #[cfg(test)]
        assert!(
            self.program.contains('/'),
            "a unit test asked the real codex"
        );
        // A confined seat's Codex is asked under the seat's own profile, never unconfined on the home the seat writes
        // (links planted there would be followed). No profile, no question: the start is refused.
        // Its own profile file for each question: two checks of one seat never remove each other's.
        let mut profile = None;
        if let Some((policy, base)) = &self.sandbox {
            let refused = |e: String| {
                eprintln!("Home seat not started, its start check could not be confined: {e}");
                crate::sandbox::daily::HOME_REFUSAL.to_string()
            };
            let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("ask");
            let path = base.with_file_name(format!(
                "{stem}-{}.sb",
                crate::store::new_id().map_err(refused)?
            ));
            crate::sandbox::daily::write_profile_file(&path, policy).map_err(refused)?;
            profile = Some(path);
        }
        let asked = self.ask_hooks(profile.as_deref());
        if let Some(path) = &profile {
            let _ = std::fs::remove_file(path);
        }
        asked
    }
    /// The hook arguments the asked Codex gets, as the start passes them, and the keys besides the outward hook's that
    /// must be listed trusted.
    fn hook_args(&self) -> (Vec<String>, Vec<String>) {
        let Some(hooks) = &self.hooks else {
            return (codex_args(&self.command, None), Vec::new());
        };
        let general = hooks
            .iter()
            .find(|(e, _)| e == "PreToolUse")
            .map(|(_, c)| c.as_str());
        let others: Vec<(String, String)> = hooks
            .iter()
            .filter(|(e, _)| e != "PreToolUse")
            .cloned()
            .collect();
        let mut args = codex_hook_lines(&others);
        args.extend(codex_args_trusting(&self.command, general, Some(&others)));
        let mut keys: Vec<String> = others.iter().map(|(e, _)| codex_key(e, 0)).collect();
        if general.is_some() {
            keys.push(codex_key("PreToolUse", 1));
        }
        (args, keys)
    }
    fn ask_hooks(&self, profile: Option<&std::path::Path>) -> Result<(), String> {
        let until = std::time::Instant::now() + CODEX_ASK_DEADLINE;
        let (args, keys) = self.hook_args();
        let ask = |method: &str, params: Value| {
            let mut codex = match profile {
                Some(profile) => crate::sandbox::daily::sandboxed_command(profile, &self.program),
                None => crate::process::command(&self.program),
            };
            codex
                .env_clear()
                .envs(&self.env)
                .current_dir(&self.cwd)
                .args(["app-server", "-c", "features.plugins=false"])
                .args(OWN_SKILLS_OFF)
                .args(&args);
            let (all, still) = (CODEX_ASK_DEADLINE, &|| true);
            crate::codex_reset::app_server(codex, all, method, params, all, still, Some(until))
        };
        let cwds = serde_json::json!({"cwds": [self.cwd.to_string_lossy()]});
        Err(match ask("hooks/list", cwds) {
            Ok(list) if codex_hook_listed(&list, &keys) => return Ok(()),
            Ok(_) => match ask("configRequirements/read", Value::Null)
                .is_ok_and(|r| r["requirements"]["allowManagedHooksOnly"] == true)
            {
                true => "This Codex is under a managed policy that allows managed hooks only, so it would not run Nunchiro's outward-action check and the session was not started. Its administrator sets that policy",
                false => "This Codex would not run Nunchiro's outward-action check (its hook is missing, off or not trusted), so the session was not started",
            },
            Err((crate::codex_reset::Fail::NoCodex, _)) => "Codex was not found, so it could not be asked whether it runs Nunchiro's outward-action check and the session was not started",
            Err(_) => "Codex did not say whether it runs Nunchiro's outward-action check (`codex app-server` gave no answer in time), so the session was not started. Try again; a Codex too old to answer needs an update",
        }
        .into())
    }
}

/// Ticket 1149: a Codex argument that could displace the outward hook: a later `-c` wins in Codex, so a typed or
/// approved config or feature flag that names hooks is refused (as ticket 692's `check_for_update_on_startup`), and so
/// is one with a TOML unicode escape, the only way to spell a key without its letters (`"ho\u006fks"`).
pub fn codex_arg_names_hooks(args: &[&String]) -> bool {
    let flag = |a: &str| {
        ["-c", "--config", "--enable", "--disable"]
            .iter()
            .any(|f| a.starts_with(f))
    };
    args.iter().enumerate().any(|(n, a)| {
        (a.contains("hooks") || a.contains("\\u") || a.contains("\\U"))
            && (flag(a) || n.checked_sub(1).is_some_and(|p| flag(args[p])))
    })
}

/// Ticket 1149: an ACP agent's `terminal/create` as the one command line the matcher reads.
pub fn acp_command(params: &Value) -> String {
    let args = params["args"].as_array().into_iter().flatten();
    std::iter::once(params["command"].as_str().unwrap_or_default())
        .chain(args.map(|a| a.as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether an ACP agent's `terminal/create` is outward, and whether it is one plain command. The command line is judged
/// alone, then with the variables that the agent sets in front of it, since the command can run what they hold. A hit
/// of that second text is not plain. A name that no shell takes as a variable cannot be read, so it counts as a hit.
/// Then the arguments are judged apart (`publishes_apart`). A hit of that reading is not plain: the card shows only
/// the joined line.
/// Only for "plain" the arguments are quoted: the agent sends them apart, so text in one of them joins no commands.
pub(crate) fn acp_kind(params: &Value, home: bool) -> Option<(Kind, bool)> {
    let judge = |text: &str| match home {
        true => classify_tool_in_home("Bash", Some(text)),
        false => classify_tool("Bash", Some(text)),
    };
    // Quoted as a shell needs it: a `'` in the text must not end the quote and turn the rest into commands.
    let quoted = |v: &Value| v.as_str().unwrap_or_default().replace('\'', r"'\''");
    let command = acp_command(params);
    if let Some(kind) = judge(&command) {
        let mut parts = params["command"].as_str().unwrap_or_default().to_string();
        for arg in params["args"].as_array().into_iter().flatten() {
            parts.push_str(&format!(" '{}'", quoted(arg)));
        }
        return Some((kind, one_plain_command(&parts)));
    }
    let mut line = String::new();
    for set in params["env"].as_array().into_iter().flatten() {
        let name = set["name"].as_str().unwrap_or_default();
        if name.contains('=') || !is_env_assignment(&format!("{name}=")) {
            return Some((Kind::Publish, false));
        }
        line.push_str(&format!("{name}='{}' ", quoted(&set["value"])));
    }
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let args = params["args"].as_array().into_iter().flatten().map(text);
    let start = format!("{line}{}", text(&params["command"]));
    line.push_str(&command);
    (judge(&line).is_some() || publishes_apart(&start, &args.collect::<Vec<_>>(), home))
        .then_some((Kind::Publish, false))
}

/// Ticket 1149 round 2: everything of an ACP `terminal/create` that decides what runs, as its card shows it: the
/// command line, then the folder and the variables the agent set, when it set any. Never cut: a request whose text
/// does not fit the card is refused (`Acp::pump`), so the owner never allows what the card does not show.
pub fn acp_card(params: &Value) -> String {
    let mut text = acp_command(params);
    if let Some(cwd) = params["cwd"].as_str() {
        text.push_str(&format!("\nin {cwd}"));
    }
    let text_of = |e: &Value, key: &str| e[key].as_str().unwrap_or_default().to_string();
    let env: Vec<String> = params["env"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| format!("{}={}", text_of(e, "name"), text_of(e, "value")))
        .collect();
    if !env.is_empty() {
        text.push_str(&format!("\nwith {}", env.join(" ")));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bash(c: &str) -> Option<Kind> {
        kind("Bash", &json!({ "command": c }))
    }
    fn mcp(t: &str) -> Option<Kind> {
        kind(t, &json!({}))
    }

    #[test]
    fn t1130_outward_kinds() {
        assert_eq!(mcp("mcp__claude_ai_Gmail__send_message"), Some(Kind::Mail));
        assert_eq!(mcp("mcp__claude_ai_Gmail__reply"), Some(Kind::Mail));
        assert_eq!(mcp("mcp__claude_ai_Gmail__forward"), Some(Kind::Mail));
        assert_eq!(
            mcp("mcp__claude_ai_Google_Calendar__create_event"),
            Some(Kind::Calendar)
        );
        for t in [
            "mcp__slack__slack_post_message",
            "mcp__notes__publishPage",
            "mcp__x__chat_postMessage",
            "mcp__mailer__send",
        ] {
            assert_eq!(mcp(t), Some(Kind::Post), "{t}");
        }
        // Reads and drafts stay out.
        for t in [
            "mcp__claude_ai_Gmail__search_threads",
            "mcp__claude_ai_Gmail__create_draft",
            "mcp__claude_ai_Google_Calendar__list_events",
            "mcp__claude_ai_Gmail",
            "Read",
            "Write",
        ] {
            assert_eq!(mcp(t), None, "{t}");
        }
        for c in [
            "npm publish",
            "cd pkg && pnpm publish --access public",
            "/usr/local/bin/cargo publish -p nunchiro-core",
            "yarn npm publish",
            "bash -c 'npm publish'",
            "gh release create v1.0 dist/*",
            "gh repo create me/x --public",
            "gh repo edit --visibility public",
            "gh repo edit --visibility=public",
            "gh gist create -p notes.md",
            "gh gist create --public notes.md",
            "true; npm publish",
            "grep x | npm publish",
            "yarn publish --dry-run",
        ] {
            assert_eq!(bash(c), Some(Kind::Publish), "{c}");
        }
        for c in [
            "git push origin main",
            "git push --force-with-lease origin lead/x",
            "gh pr create --fill",
            "gh pr create --base main --head lead/x",
            "npm publish --dry-run",
            "cargo publish --dry-run -p nunchiro-core",
            "yarn npm publish --dry-run",
            "npm run build",
            "cargo test",
            "gh repo view",
            "gh repo create me/x --private",
            "gh release view v1",
        ] {
            assert_eq!(bash(c), None, "{c}");
        }
        assert_eq!(kind("Bash", &json!({})), None);
        assert_eq!(kind("Edit", &json!({"command": "npm publish"})), None);
    }

    /// Round 2, Codex 1: a dry-run flag that is not the publisher's own argument does not let a publish through.
    #[test]
    fn t1130_dry_run_only_as_the_publishers_argument() {
        for c in [
            "npm publish # --dry-run",
            "sh -c 'npm publish' --dry-run",
            "sh -c \"npm publish\" --dry-run",
            "npm publish --dry-run --no-dry-run",
            "npm publish --dry-run=false --dry-run",
            "npm run publish --dry-run",
            "npm publish -- --dry-run",
            "npm publish --dry-run; npm publish",
            "npm publish --dry-run && npm publish",
            "npm publish \\\n--dry-run",
            "env npm publish --dry-run",
            "npm_config_dry_run=false npm publish --dry-run",
            "npm publish $DRY --dry-run",
        ] {
            assert_eq!(bash(c), Some(Kind::Publish), "{c}");
        }
    }

    /// Round 2, Codex 2: wrappers, boolean option spellings, quote concatenation and escaped line breaks ask.
    #[test]
    fn t1130_publish_spellings_ask() {
        for c in [
            "npx --yes npm@10 publish",
            "npx npm@latest publish --access public",
            "pnpm -r publish",
            "gh repo create demo --public=true",
            "gh gist create --public=true note.md",
            "gh gist create -p=true note.md",
            "gh gist create -wp note.md",
            "gh gist create note.md",
            "np\"\"m pub''lish",
            "\"n\"pm publish",
            "n\\pm pu\\blish",
            "npm \\\npublish",
            "npm pub\\\nlish",
            "NPM PUBLISH",
            "g\"\"h release create v1",
            "gh release \\\n create v1",
            "gh repo edit me/x --visibility private",
            "gh api -X PATCH repos/me/x -f private=false",
            "gh api repos/me/x -F 'private=false'",
            "gh api repos/me/x/releases -f tag_name=v1",
            "gh api gists -f public=true -f files[a]=b",
            "vsce publish",
            "poetry publish --build",
        ] {
            assert_eq!(bash(c), Some(Kind::Publish), "{c}");
        }
    }

    /// Codex round-3 look: a comment or here-document hides a publisher from the tokenizer, so the whole text is scanned.
    #[test]
    fn t1130_comments_and_heredocs_are_scanned_whole() {
        for c in [
            "grep x /dev/null # \\\nnpm publish",
            "grep x /dev/null # '\ngh repo edit --visibility public\n# '",
            "grep x <<EOF\nEOF\nnpm publish",
            "git commit -m 'note' # \\\ncargo publish",
        ] {
            assert!(bash(c).is_some(), "{c:?}");
        }
    }
    /// Round 3: read-only searches and message text do not ask; anything chained after them is still scanned.
    #[test]
    fn t1130_searches_and_messages_do_not_ask() {
        for c in [
            "grep -rn publish src",
            "rg visibility web/src",
            "git commit -m \"fix artifact publish card\"",
            "git log --grep publish",
            "gh pr create --title \"release: create notes\"",
            "gh pr create --title=\"release: create notes\" --body 'gh repo edit --visibility public'",
            "git commit -am 'publish' && git log --oneline --grep=publish | head",
            "git log --pretty=oneline --grep visibility",
        ] {
            assert_eq!(bash(c), None, "{c}");
        }
        for c in [
            "grep x | npm publish",
            "grep x; npm publish",
            "grep x\nnpm publish",
            "grep x && (npm publish)",
            "grep -l x | xargs npm publish",
            "grep x $(npm publish)",
            "git commit -m \"$(npm publish)\"",
            "rg --pre 'npm publish' x",
            "git grep -O'npm publish' x",
            "git commit -m 'fix' && gh release create v1",
            "gh pr create --title x && gh repo edit --visibility public",
            "grep 'x; npm publish",
            "yarn publish --dry-run",
        ] {
            assert_eq!(bash(c), Some(Kind::Publish), "{c}");
        }
    }

    /// Round 2, Codex 4: a reply, a forward or a new event asks under any server name.
    #[test]
    fn t1130_operation_names_ask_under_any_server() {
        assert_eq!(mcp("mcp__gmail__reply"), Some(Kind::Mail));
        assert_eq!(mcp("mcp__gmail__forward"), Some(Kind::Mail));
        assert_eq!(mcp("mcp__mail2__replyAll"), Some(Kind::Mail));
        assert_eq!(mcp("mcp__calendar__create_event"), Some(Kind::Calendar));
        assert_eq!(mcp("mcp__gcal__createCalendarEvent"), Some(Kind::Calendar));
        assert_eq!(mcp("mcp__gmail__send_message"), Some(Kind::Post));
        assert_eq!(mcp("mcp__x__sendgrid_stats"), Some(Kind::Post));
        assert_eq!(mcp("mcp__x__list_posts"), Some(Kind::Post));
        assert_eq!(mcp("mcp__gmail__get_thread"), None);
        assert_eq!(mcp("mcp__calendar__list_events"), None);
    }

    /// Ticket 1149 / HOLD-CAP-01: the Codex arguments trust the outward hook alone, by the hash real codex-cli 0.174.0
    /// reports for `timeout=43210` (`codex app-server` `hooks/list`, probe 2026-12-12), and keep it on.
    #[test]
    fn t1149_codex_args_trust_only_the_outward_hook() {
        let args = codex_args("/opt/n/nunchiro hook outward --codex", None);
        assert_eq!(args[..3], ["-c", "features.hooks=true", "-c"]);
        assert_eq!(
            args[3],
            r#"hooks.PreToolUse=[{matcher="Bash|mcp__.*",hooks=[{type="command",command="/opt/n/nunchiro hook outward --codex",timeout=43210}]}]"#
        );
        assert_eq!(
            args[4..],
            [
                "-c",
                r#"hooks.state={"/<session-flags>/config.toml:pre_tool_use:0:0"={trusted_hash="sha256:cb24ea124e0bc36cd068893dc0f95cbabd8538103015785031be55b9b2e8b8fe",enabled=true}}"#
            ]
        );
        assert!(!args.iter().any(|a| a.contains("bypass")));
        // Nunchiro's own PreToolUse hook rides in the same list, after it: the trusted key stays group 0.
        let both = codex_args(
            "/opt/n/nunchiro hook outward --codex",
            Some("n hook PreToolUse"),
        );
        assert!(
            both[3].ends_with(r#"timeout=43210}]},{hooks=[{type="command",command="n hook PreToolUse",timeout=2}]}]"#),
            "{}",
            both[3]
        );
        assert_eq!(both[5], args[5]);
    }

    /// Ticket 1150: the hook runs only when Codex lists it under the session-flags key, on and trusted. The answers
    /// are the real codex-cli 0.161.0's (`hooks/list`, probe 2026-11-26): as Nunchiro starts it, under a managed
    /// policy that allows managed hooks only (an empty list), and with another trust hash ("modified").
    #[test]
    fn t1150_codex_hook_runs_only_when_listed_on_and_trusted() {
        let listed = |hooks: Value| json!({"data": [{"cwd": "/p", "hooks": hooks, "warnings": [], "errors": []}]});
        let hook = |key: &str, enabled: bool, trust: &str| {
            json!({"key": key, "eventName": "preToolUse", "handlerType": "command",
                "command": "'/opt/n/nunchiro' hook outward --codex || exit 2", "async": false,
                "matcher": "Bash|mcp__.*", "timeoutSec": 43210, "statusMessage": null,
                "additionalContextLimit": null, "sourcePath": "/<session-flags>/config.toml",
                "source": "sessionFlags", "pluginId": null, "displayOrder": 0, "enabled": enabled,
                "isManaged": false, "currentHash": "sha256:5ab8", "trustStatus": trust})
        };
        assert!(codex_hook_listed(
            &listed(json!([hook(CODEX_KEY, true, "trusted")])),
            &[]
        ));
        // A confined seat's start needs each of its other hooks trusted as well.
        let start = codex_key("SessionStart", 0);
        let both = listed(json!([
            hook(CODEX_KEY, true, "trusted"),
            hook(&start, true, "trusted")
        ]));
        assert!(codex_hook_listed(&both, std::slice::from_ref(&start)));
        let untrusted = listed(json!([
            hook(CODEX_KEY, true, "trusted"),
            hook(&start, true, "untrusted")
        ]));
        assert!(!codex_hook_listed(&untrusted, std::slice::from_ref(&start)));
        let missing = listed(json!([hook(CODEX_KEY, true, "trusted")]));
        assert!(!codex_hook_listed(&missing, &[start]));
        let user = "/Users/u/.codex/config.toml:pre_tool_use:0:0";
        for not_running in [
            listed(json!([])),
            listed(json!([hook(CODEX_KEY, true, "modified")])),
            listed(json!([hook(CODEX_KEY, true, "untrusted")])),
            listed(json!([hook(CODEX_KEY, false, "trusted")])),
            // The person's own trusted hook is not Nunchiro's.
            listed(json!([hook(user, true, "trusted")])),
            json!({"data": []}),
            json!({}),
            Value::Null,
        ] {
            assert!(!codex_hook_listed(&not_running, &[]), "{not_running}");
        }
    }

    /// The trust hashes Codex 0.174.0 itself reported (`hooks/list` `currentHash`, probes 2026-12-10 and 2026-12-12 for
    /// `timeout=43210`) for these hooks: a group with a matcher, the second PreToolUse group and two events with none.
    #[test]
    fn codex_trust_hashes_match_the_ones_codex_reports() {
        let cases = [
            (
                "PreToolUse",
                "/x/nunchiro hook outward --codex",
                43210,
                Some("Bash|mcp__.*"),
                "6831ae3a22716fb730fb9077547c9eb6b483402bc0a1612602c2a3208d5ff66c",
            ),
            (
                "PreToolUse",
                "/x/nunchiro hook PreToolUse",
                2,
                None,
                "0b91dad151990265865c2c3d0fecc8499657fe95b063b546a2599497a8656fac",
            ),
            (
                "SessionStart",
                "/x/nunchiro hook SessionStart",
                2,
                None,
                "6009f1a20956a3a33c77b6c22c78f4f14879c530d4dde4aa0e28d82f7b57f138",
            ),
            (
                "Stop",
                "/x/nunchiro hook Stop",
                2,
                None,
                "02d69436dc8217949ec0415c3055c07aaecbb6f6179c88563f1f7e388d09b433",
            ),
        ];
        for (event, command, timeout, matcher, hash) in cases {
            assert_eq!(
                codex_hash(event, command, timeout, matcher),
                hash,
                "{event}"
            );
        }
        assert_eq!(
            codex_key("UserPromptSubmit", 0),
            "/<session-flags>/config.toml:user_prompt_submit:0:0"
        );
        // Every hook the start passes is named in the one `hooks.state` (a second one would replace the first).
        let lines = [(
            "SessionStart".to_string(),
            "/x/nunchiro hook SessionStart".to_string(),
        )];
        let args = codex_args_trusting("/x/o", Some("/x/nunchiro hook PreToolUse"), Some(&lines));
        let state = args
            .iter()
            .filter(|a| a.starts_with("hooks.state="))
            .collect::<Vec<_>>();
        assert_eq!(state.len(), 1, "{args:?}");
        for key in [
            CODEX_KEY.to_string(),
            codex_key("PreToolUse", 1),
            codex_key("SessionStart", 0),
        ] {
            assert!(
                state[0].contains(&format!("{key:?}=")),
                "{key} in {}",
                state[0]
            );
        }
    }

    /// Ticket 1149: a config or feature argument that names hooks could displace the hook; other arguments pass.
    #[test]
    fn t1149_codex_arguments_naming_hooks_are_found() {
        let named = |args: &[&str]| {
            let owned: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            codex_arg_names_hooks(&owned.iter().collect::<Vec<_>>())
        };
        for args in [
            &["-c", "hooks.PreToolUse=[]"][..],
            &["-c", "hooks.state={}"],
            &["-c", "hooks={}"],
            &["-c", "features.hooks=false"],
            &["-c", "features={hooks=false}"],
            &["-chooks.state={}"],
            &["--config=hooks.state={}"],
            &["--config", "\"hooks\".state={}"],
            &["--disable", "hooks"],
            &["--disable=hooks"],
            &["-m", "x", "--disable", "hooks"],
            &["-c", r#""ho\u006fks".state={}"#],
            &["-c", r#"features={"ho\U0000006fks"=false}"#],
        ] {
            assert!(named(args), "{args:?}");
        }
        for args in [
            &["-c", "plugins.fixture.enabled=true"][..],
            &["-m", "gpt-5"],
            &["fix the git hooks"],
            &["-c", r#"developer_instructions="one\ntwo""#],
            &[r"say \u0041"],
            &["--cd", "hooks"],
            &[],
        ] {
            assert!(!named(args), "{args:?}");
        }
    }

    #[test]
    fn t1149_acp_terminal_command_is_read_as_one_line() {
        let publish = json!({"command": "/bin/sh", "args": ["-c", "npm publish"]});
        assert_eq!(acp_command(&publish), "/bin/sh -c npm publish");
        // Round 2: the card's text is the line itself, plus the folder and the variables the agent set.
        assert_eq!(acp_card(&publish), "/bin/sh -c npm publish");
        let set = json!({"command": "npm", "args": ["publish"], "cwd": "/p/pkg",
            "env": [{"name": "A", "value": "1"}, {"name": "B", "value": "x y"}]});
        assert_eq!(acp_card(&set), "npm publish\nin /p/pkg\nwith A=1 B=x y");
        assert_eq!(bash(&acp_command(&publish)), Some(Kind::Publish));
        assert_eq!(
            bash(&acp_command(
                &json!({"command": "npm", "args": ["publish"]})
            )),
            Some(Kind::Publish)
        );
        assert_eq!(
            bash(&acp_command(
                &json!({"command": "/bin/echo", "args": ["hi"]})
            )),
            None
        );
    }

    /// A fake `codex` in its own folder that waits `wait` seconds before it answers the start check, answering
    /// `listed` to `hooks/list`; its pid goes to `pid` in that folder.
    fn late_codex(wait: u32, listed: bool) -> (CodexAsk, std::path::PathBuf) {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("cxlate-{}", crate::store::new_id().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let trust = if listed { "trusted" } else { "modified" };
        let script = format!(
            "#!/bin/sh\necho $$ > \"$(dirname \"$0\")/pid\"\n/bin/sleep {wait}\nprintf '%s\\n' '{{\"id\":1,\"result\":{{}}}}' '{{\"id\":2,\"result\":{{\"data\":[{{\"hooks\":[{{\"key\":\"{CODEX_KEY}\",\"enabled\":true,\"trustStatus\":\"{trust}\"}}]}}]}}}}'\nexec /bin/cat >/dev/null\n"
        );
        let program = dir.join("codex");
        std::fs::write(&program, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ask = CodexAsk {
            program: program.to_string_lossy().into(),
            cwd: dir.clone(),
            env: Default::default(),
            command: "/opt/n/nunchiro hook outward --codex".into(),
            sandbox: None,
            hooks: None,
        };
        (ask, dir)
    }

    /// A Codex that answers yes late, on a busy Mac (CI saw the fake take over 5 s), still starts: the check waits up
    /// to one absolute deadline, not 5 s per question.
    #[test]
    fn codex_that_answers_yes_late_is_started() {
        let (ask, dir) = late_codex(6, true);
        assert_eq!(ask.runs_hook(), Ok(()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A late no is a no.
    #[test]
    fn codex_that_answers_no_late_is_refused() {
        let (ask, dir) = late_codex(6, false);
        let refused = ask.runs_hook().unwrap_err();
        assert!(refused.contains("would not run"), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Silence is never a yes: a Codex that never answers is refused once the deadline passes, not later, and is gone.
    #[test]
    fn codex_that_never_answers_is_refused_by_the_deadline() {
        let (ask, dir) = late_codex(3600, true);
        let started = std::time::Instant::now();
        let refused = ask.runs_hook().unwrap_err();
        let took = started.elapsed();
        assert!(refused.contains("did not say"), "{refused}");
        assert!(
            took >= CODEX_ASK_DEADLINE,
            "refused before the deadline: {took:?}"
        );
        // The kill and its bounded reap (`codex_reset::end`) come after the deadline.
        assert!(
            took < CODEX_ASK_DEADLINE + std::time::Duration::from_secs(3),
            "refused late: {took:?}"
        );
        let pid: i32 = std::fs::read_to_string(dir.join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while unsafe { libc::kill(pid, 0) } == 0 && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            unsafe { libc::kill(pid, 0) } != 0,
            "the asked Codex still runs"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quote_aware_quiet_and_per_statement_matching() {
        // Non-outward PR creation with `#` in quotes, backticks in single quotes, and check script in a prior statement.
        for ok in [
            r#"gh pr create --title "feat(updater): release notes" --body "Fixes #12""#,
            "gh pr create --title 'feat(updater): release notes' --body 'Run `cargo test` for #12'",
            "git commit -m \"docs: update release notes (#12)\"",
            "git push -u github feat/x\nsh scripts/check-messages.sh --title \"feat(updater): release notes\" body.md\ngh pr create --title \"feat(updater): release notes\" --body-file body.md",
            "git push -u github feat/x && sh scripts/check-messages.sh --title 'release notes' && gh pr create --title 'release notes' --body 'Fixes #12'",
        ] {
            assert_eq!(bash(ok), None, "false positive on safe command: {ok}");
        }

        // Adversarial bypass shapes MUST still be flagged as Kind::Publish.
        for bad in [
            "echo create | xargs gh release",
            "rg foo; echo create | xargs gh release",
            "echo create |\nxargs gh release",
            "echo public |\nxargs gh repo create me/x --",
            "echo create | if true; then xargs gh release; fi",
            "if true; then echo create; fi | xargs gh release",
            "if true; then echo repo; echo create owner/x --public; fi | xargs gh",
            "while true; do echo create; break; done | xargs gh release",
            "echo create | for i in 1; do xargs gh release; done",
            "{ echo create; } | xargs gh release",
            "echo create |& xargs gh release",
            "echo create & gh release",
            "sh -c 'gh release create v1'",
            "bash -c 'npm publish'",
            "echo ok; gh release create v1",
            "grep x /dev/null \\\r\nnpm publish",
            "rg foo \\\r\ngh release create v1",
            "sed 1d <<EOF | xargs gh\nx\\\r\nrelease create v1\nEOF",
            "a=(gh #x\\\nrelease create v1); \"${a[@]}\"",
            "cat <\\\n<EOF >/dev/null\n; git commit -m '\nEOF\nnpm publish\n# '",
            "npm >rg publish",
            "gh >rg release create v1",
            "gh >grep repo edit owner/repo --visibility public",
            "git grep -iO\"npm publish; true\" workspace Cargo.toml",
            "git grep --op='npm publish' x",
            "echo x | rg -r 'npm publish' x | sh",
            "echo x | rg -r 'npm publish' x | sort -S 1K --compress-program=sh",
            "alias g='gh release'; g create v1",
            "gh alias set r release; gh r create v1",
            "git config alias.r '!gh release'; git r create v1",
            "echo x | rg -r create x | xargs gh release",
            "git log -1 --format='create v1' | xargs gh release",
            "gh pr create --dry-run --title x --body 'npm publish' | sh",
            "git commit -m\u{00a0} npm publish",
            "gh pr create --title \"ok\" --body \"Run `npm publish`\"",
            "gh pr create --title \"ok\" --body \"$(npm publish)\"",
            "gh pr create --title \"ok\" # npm publish",
            "gh pr create --title \"ok\" # gh release create v1",
            "cat <<'EOF'\nnpm publish\nEOF",
            "echo $'\\x70ublish' && gh release create v1",
            "python3 -c 'import os,sys; os.system(sys.argv[2])' --title 'npm publish'",
            "sh scripts/check-messages.sh --title 'gh release create v1'",
            "gh pr create --title \"ok\" --body \"#12\" && gh release create v1",
        ] {
            assert_eq!(
                bash(bad),
                Some(Kind::Publish),
                "must remain blocked as Publish: {bad}"
            );
        }
    }

    #[test]
    fn home_ask_words_catch_osascript_shortcuts_run_and_open_app() {
        for cmd in [
            "osascript -e 'display dialog \"hi\"'",
            "/usr/bin/osascript -e 'tell app \"Mail\" to quit'",
            "env osascript script.scpt",
            "osa\"\"script -e '1'",
            "echo ok && shortcuts run \"Send Report\"",
            "/usr/bin/shortcuts run Daily",
            "open -a Mail",
            "open -g -a Notes",
            "open -ga Safari https://example.com",
            "/usr/bin/open -a \"Calendar\"",
            "FOO=1 env open --application Finder",
        ] {
            assert!(publishes_in_home(cmd), "expected Home ask for: {cmd}");
            assert_eq!(
                kind_in_home("Bash", &serde_json::json!({"command": cmd})),
                Some(Kind::Publish),
                "expected Kind::Publish in Home for: {cmd}"
            );
            assert!(
                !publishes(cmd),
                "project-seat publishes should stay quiet for: {cmd}"
            );
        }
        for safe in [
            "open notes.txt",
            "open -- -a",
            "shortcuts list",
            "ls -la",
            "echo osascript_not_a_word",
        ] {
            assert!(!publishes_in_home(safe), "unexpected Home ask for: {safe}");
        }
    }

    #[test]
    fn standalone_echo_pr_body_and_single_quoted_cat_heredoc_file_writes() {
        for ok in [
            "echo 'check publish status'",
            "echo \"visibility test\" | head -n 5",
            "printf '%s\\n' 'release create summary'",
            "echo '=== check ===' && git status",
            "gh pr comment 42 --body 'Verified publish guard and visibility check'",
            "gh pr edit 42 --title 'fix: visibility check' --body 'No npm publish here'",
            "cat <<'EOF' > /tmp/pr-body.md\nFixes publish and visibility checks\nEOF",
            "cat <<'EOF' >> docs/notes.md\nMention release create and private=false\nEOF\n",
            "cat > /tmp/pr-body.md <<'END_BODY'\nnpm publish note\nEND_BODY",
            "cat >> crates/foo/notes.txt <<'EOF'\nvisibility\nEOF",
        ] {
            assert_eq!(bash(ok), None, "false positive on safe command: {ok}");
        }

        for bad in [
            "echo 'npm publish' | sh",
            "echo 'npm publish' > /tmp/run.sh",
            "echo \"$(npm publish)\"",
            "printf '%s\\n' 'gh release create v1' | xargs sh -c",
            "cat <<EOF > /tmp/out.txt\n$(npm publish)\nEOF",
            "cat <<'EOF' > /tmp/out.sh\nnpm publish\nEOF\nsh /tmp/out.sh",
            "cat <<'EOF' > /dev/stdout\nnpm publish\nEOF",
            "cat <<'EOF' > .git/hooks/pre-commit\nnpm publish\nEOF",
            "cat <<'EOF' > /tmp/a; npm publish\nhello\nEOF",
            "cat <<'EOF' > /tmp/a | sh\nnpm publish\nEOF",
            "cat <<'EOF' > -flag\nnpm publish\nEOF",
            "python3 - <<'PY'\nimport subprocess; subprocess.run(['npm', 'publish'])\nPY",
            "gh pr comment 42 --body 'ok' && gh release create v1",
            "gh pr edit 42 --body 'npm publish' | sh",
        ] {
            assert_eq!(
                bash(bad),
                Some(Kind::Publish),
                "must remain blocked as Publish: {bad}"
            );
        }
    }
}
