//! Ticket 455: `nunchiro extensions list|show|new|on|off`, the window's Skills & hooks page from a terminal. Every
//! request goes to the core as the owner's, so inside an agent session the core refuses them as it refuses the window's.
//! Ticket 580: the two switches the window shows above the custom items (`nunchiro-hooks`, `orchestration`) are rows
//! here too, and `new --hook` makes a hook item.
use nunchiro_core::{
    api::*,
    extensions::{ENABLED_KEY, HookLine, Item, enabled},
};
use std::{collections::BTreeMap, path::Path};

const USAGE: &str = "usage: nunchiro extensions list [--json] | show <id> [<path>] | new <name> --about \"<one line>\" [--hook] | on <id> [--yes] | off <id> | mcp | mcp add <name> [--project <dir> | --home-only] -- <command> [<arg>...] | mcp remove <name>";

/// Nunchiro's own two switches (stored in settings.json, not in the `extensions.enabled` list).
const HOOKS: &str = "nunchiro-hooks";
const ORCHESTRATION: &str = "orchestration";
const HOOKS_ABOUT: &str = "The hooks Nunchiro adds to new sessions. They only tell Nunchiro when an agent works, waits or asks.";
const ORCHESTRATION_ABOUT: &str = "Teaches agents to start and read other agents. Read it with `nunchiro skill get orchestration`.";

pub fn run(
    home: &Path,
    args: &[String],
    ensure_core: fn(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if matches!(words.as_slice(), [] | ["--help"]) {
        println!("{USAGE}");
        return Ok(());
    }
    if words.first() == Some(&"mcp") {
        let request = mcp_request(&words[1..])?;
        ensure_core(home)?;
        let Reply::Extensions { own, .. } = super::call(home, request)? else {
            return Err("unexpected reply".into());
        };
        for s in &own {
            println!("{}", mcp_line(s));
        }
        return Ok(());
    }
    if !matches!(
        words.as_slice(),
        ["list"]
            | ["list", "--json"]
            | ["show", _]
            | ["show", _, _]
            | ["new", _, "--about", _]
            | ["new", _, "--about", _, "--hook"]
            | ["on", _]
            | ["on", _, "--yes"]
            | ["off", _]
    ) {
        return Err(USAGE.into());
    }
    ensure_core(home)?;
    if let ["new", name, "--about", about, rest @ ..] = words.as_slice() {
        let hook = rest == ["--hook"];
        let Reply::Extensions { dir, .. } = super::call(
            home,
            Request::ExtensionsSkillNew {
                name: name.to_string(),
                description: about.to_string(),
                hook,
            },
        )?
        else {
            return Err("unexpected reply".into());
        };
        let file = if hook {
            "hooks/hooks.json".to_string()
        } else {
            format!("skills/{name}/SKILL.md")
        };
        println!(
            "created {dir}/{name}; edit {file} there or in the window (Settings > Extensions). It is off: turn it on with `nunchiro extensions on custom:{name}`"
        );
        return Ok(());
    }
    let (dir, items, hooks) = listing(home)?;
    let settings = settings(home)?;
    let mut on = enabled_ids(&settings);
    // Ticket 580: the window's two Nunchiro switches, shown here as rows with their own ids.
    let own = |id: &str| match id {
        HOOKS => Some(!settings.disable_hook_injection),
        ORCHESTRATION => Some(settings.orchestration.enabled),
        _ => None,
    };
    match words.as_slice() {
        ["list"] => {
            for i in &items {
                let about = cut(&i.description);
                println!("{}\t{}\t{}\t{about}", i.id, i.kind, state(&on, &i.id));
            }
            for (id, kind, about) in [
                (HOOKS, "hook", HOOKS_ABOUT),
                (ORCHESTRATION, "skill", ORCHESTRATION_ABOUT),
            ] {
                let about = cut(about);
                println!(
                    "{id}\t{kind}\t{}\t{about}",
                    if own(id) == Some(true) { "on" } else { "off" }
                );
            }
        }
        ["list", "--json"] => {
            let mut rows: Vec<serde_json::Value> = items
                .iter()
                .map(|i| {
                    let mut row = serde_json::to_value(i).unwrap_or_default();
                    row["enabled"] = on.contains(&i.id).into();
                    row
                })
                .collect();
            for (id, kind, about) in [
                (HOOKS, "hook", HOOKS_ABOUT),
                (ORCHESTRATION, "skill", ORCHESTRATION_ABOUT),
            ] {
                rows.push(serde_json::json!({
                    "id": id, "name": id, "kind": kind, "source": "default",
                    "description": about, "enabled": own(id) == Some(true),
                }));
            }
            println!("{}", serde_json::Value::from(rows));
        }
        ["show", id] if own(id).is_some() => {
            let (kind, about) = if *id == HOOKS {
                ("hook", HOOKS_ABOUT)
            } else {
                ("skill", ORCHESTRATION_ABOUT)
            };
            println!(
                "{id} ({kind}, {})",
                if own(id) == Some(true) { "on" } else { "off" }
            );
            println!("{about}");
            if *id == HOOKS {
                println!("hooks (read only; Nunchiro's own):");
                for h in &hooks {
                    print_hook(h);
                }
            }
        }
        ["show", id, _] if own(id).is_some() => {
            return Err(format!(
                "{id} is built into Nunchiro and has no files here; see `nunchiro extensions show {id}`"
            ));
        }
        ["on", id, ..] | ["off", id] if own(id).is_some() => {
            let to = words[0] == "on";
            set_own(home, id, to)?;
            println!("{id} is {} for new sessions", if to { "on" } else { "off" });
        }
        ["show", id] => {
            let item = find(&items, id)?;
            let Reply::ExtensionsFiles { files, more, .. } =
                super::call(home, Request::ExtensionsItemFiles { id: id.to_string() })?
            else {
                return Err("unexpected reply".into());
            };
            println!("{} ({}, {})", item.id, item.kind, state(&on, id));
            if !item.description.is_empty() {
                println!("{}", item.description);
            }
            if item.source == "custom" {
                // Ticket 580: where the files are, so the user can edit them with their own editor.
                println!("folder: {dir}/{}", item.name);
            }
            if !item.skills.is_empty() {
                println!("skills: {}", item.skills.join(", "));
            }
            if !item.hook_lines.is_empty() {
                println!("hooks:");
                print_hooks(item);
            }
            println!("files:");
            for f in files {
                println!("  {}\t{} bytes", f.path, f.bytes);
            }
            if more {
                println!("  (more files not listed)");
            }
        }
        ["show", id, path] => {
            find(&items, id)?;
            let Reply::ExtensionsFile { text, .. } = super::call(
                home,
                Request::ExtensionsItemRead {
                    id: id.to_string(),
                    path: path.to_string(),
                },
            )?
            else {
                return Err("unexpected reply".into());
            };
            print!("{}", marked(&text, &['\n', '\t']));
        }
        ["on", id, rest @ ..] => {
            let item = find(&items, id)?;
            if on.iter().any(|e| e == id) {
                println!("{id} is already on");
                return Ok(());
            }
            // Anything that can run a command asks first: listed command hooks, hook events with another kind of
            // handler, an item that is a hook item at all, and every custom item (its plugin.json hooks, .mcp.json
            // servers or linked hook files are not all listed here; security look r2, SHOULD 2).
            let hooks =
                !item.hook_lines.is_empty() || !item.hooks.is_empty() || item.kind == "hook";
            if hooks || item.source == "custom" {
                print_runs(item);
                if rest != ["--yes"] && !confirm() {
                    return Err(format!(
                        "{id} was not turned on; it can run commands, so pass --yes after reading them"
                    ));
                }
            }
            on.push(id.to_string());
            // Ticket 456: asked above (or --yes after the list), so the core is told it was confirmed.
            save(home, &settings, on, Some(vec![id.to_string()]))?;
            println!("{id} is on for new sessions");
        }
        ["off", id] => {
            find(&items, id)?;
            on.retain(|e| e != id);
            save(home, &settings, on, None)?;
            println!("{id} is off for new sessions");
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// Text for a terminal: control characters other than `keep` are shown as a mark, so stored text cannot move the cursor.
fn marked(text: &str, keep: &[char]) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && !keep.contains(&c) {
                '\u{FFFD}'
            } else {
                c
            }
        })
        .collect()
}

/// One own server as a list line: name, scope, command, and the changed mark. Stored text may be hand-written, so it
/// keeps no control character (a tab or line end would split the columns).
fn mcp_line(s: &nunchiro_core::extensions::McpServer) -> String {
    let changed = if s.changed {
        "\t(changed outside Nunchiro: no session gets it)"
    } else {
        ""
    };
    let scope = if s.home_only {
        "Home only"
    } else {
        s.project.as_deref().unwrap_or("all projects")
    };
    format!(
        "{}\t{}\t{}{changed}",
        marked(&s.name, &[]),
        marked(scope, &[]),
        marked(&s.command.join(" "), &[])
    )
}

/// `mcp`, `mcp add <name> [--project <dir> | --home-only] -- <command>...` or `mcp remove <name>`; a relative project is from here.
fn mcp_request(words: &[&str]) -> Result<Request, String> {
    let (name, project, home_only, command) = match words {
        [] => return Ok(Request::ExtensionsList),
        ["remove", name] => {
            return Ok(Request::ExtensionsMcpRemove {
                name: name.to_string(),
            });
        }
        ["add", name, "--", command @ ..] => (name, None, false, command),
        ["add", name, "--home-only", "--", command @ ..] => (name, None, true, command),
        ["add", name, "--project", dir, "--", command @ ..] => (name, Some(*dir), false, command),
        _ => return Err(USAGE.into()),
    };
    if command.is_empty() {
        return Err(USAGE.into());
    }
    let project = match project {
        Some(dir) => Some(std::fs::canonicalize(dir).map_err(|e| format!("project {dir}: {e}"))?),
        None => None,
    };
    Ok(Request::ExtensionsMcpAdd {
        name: name.to_string(),
        command: command.iter().map(|w| w.to_string()).collect(),
        project,
        home_only,
    })
}

/// The extensions folder, its items, and Nunchiro's own hook lines.
fn listing(home: &Path) -> Result<(String, Vec<Item>, Vec<HookLine>), String> {
    match super::call(home, Request::ExtensionsList)? {
        Reply::Extensions {
            dir, items, hooks, ..
        } => Ok((dir, items, hooks)),
        _ => Err("unexpected reply".into()),
    }
}

fn settings(home: &Path) -> Result<LifetimeSettings, String> {
    match super::call(
        home,
        Request::QuitSettings {
            patch: Default::default(),
        },
    )? {
        Reply::QuitSettings { settings } => Ok(settings),
        _ => Err("unexpected reply".into()),
    }
}

fn enabled_ids(settings: &LifetimeSettings) -> Vec<String> {
    enabled(
        settings
            .features
            .get(ENABLED_KEY)
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
    )
}

fn set_own(home: &Path, id: &str, on: bool) -> Result<(), String> {
    let patch = if id == HOOKS {
        LifetimePatch {
            disable_hook_injection: Some(!on),
            ..Default::default()
        }
    } else {
        LifetimePatch {
            orchestration: Some(OrchestrationPatch {
                enabled: Some(on),
                create_override: None,
            }),
            ..Default::default()
        }
    };
    super::call(home, Request::QuitSettings { patch })?;
    Ok(())
}

/// Saves the whole list, built on the one in `read`: refused when the list changed since, as it can during the question.
fn save(
    home: &Path,
    read: &LifetimeSettings,
    on: Vec<String>,
    confirmed: Option<Vec<String>>,
) -> Result<(), String> {
    let seen = |tags: &BTreeMap<_, _>| (ENABLED_KEY.to_string(), tags.get(ENABLED_KEY).cloned());
    let patch = LifetimePatch {
        features: Some([(ENABLED_KEY.to_string(), on.into())].into()),
        extensions_confirmed: confirmed,
        expected: read.feature_tags.as_ref().map(|tags| [seen(tags)].into()),
        ..Default::default()
    };
    match super::call(home, Request::QuitSettings { patch }) {
        Err(e) if e == "setting_changed" => Err(
            "the list of extensions changed meanwhile, so nothing was saved; run the command again"
                .into(),
        ),
        reply => reply.map(|_| ()),
    }
}

fn find<'a>(items: &'a [Item], id: &str) -> Result<&'a Item, String> {
    items.iter().find(|i| i.id == id).ok_or_else(|| {
        let known: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        format!("no extension {id}; known: {}", known.join(", "))
    })
}

fn state(on: &[String], id: &str) -> &'static str {
    if on.iter().any(|e| e == id) {
        "on"
    } else {
        "off"
    }
}

/// A list line keeps at most 80 characters: the text is cut at a word end and marked with "…".
/// Ticket 587: a cut inside a word read as a typo. A single word longer than the line is cut where the line ends.
fn cut(about: &str) -> String {
    const WIDTH: usize = 80;
    if about.chars().count() <= WIDTH {
        return about.to_string();
    }
    let room: String = about.chars().take(WIDTH - 1).collect();
    // The word that the room ends in is complete only when a space follows it.
    let whole = about
        .chars()
        .nth(WIDTH - 1)
        .is_some_and(char::is_whitespace);
    let head = match room.rfind(char::is_whitespace) {
        Some(i) if !whole && room[..i].chars().count() >= WIDTH / 2 => &room[..i],
        _ => &room,
    };
    format!("{}…", head.trim_end())
}

fn print_hooks(item: &Item) {
    item.hook_lines.iter().for_each(print_hook);
}

/// What the item runs, before `on` asks.
fn print_runs(item: &Item) {
    let id = &item.id;
    if let Some(total) = item.hook_total.filter(|n| n + item.hook_other > 0) {
        println!(
            "{id} runs {total} hook command{} by itself, in every new session. Listed from its hooks/hooks.json:",
            if total == 1 { "" } else { "s" }
        );
        print_hooks(item);
        println!("{}", hook_note(item, total));
    } else if !item.hook_lines.is_empty() {
        // An older core sends no full number.
        println!("{id} runs commands on agent events. Listed from its hooks/hooks.json:");
        print_hooks(item);
        println!(
            "  (at most 32 commands, each cut at 300 characters; other hook kinds are not listed: read the files with `nunchiro extensions show {id}`)"
        );
    } else {
        println!(
            "{id} is your own item; its files can run commands (plugin hooks, MCP servers): read them with `nunchiro extensions show {id}`"
        );
    }
}

/// The line under the list, as the window's: "All" only when the list leaves nothing out.
fn hook_note(item: &Item, total: u32) -> String {
    let id = &item.id;
    let missing = total.saturating_sub(item.hook_lines.len() as u32);
    let mut out = String::new();
    for (n, what, how) in [
        (missing, format!("of {total} commands"), "not shown"),
        (item.hook_cut, "command*".into(), "cut at 300 characters"),
        (item.hook_other, "hook* of another kind".into(), "not shown"),
    ] {
        let (s, is) = if n == 1 { ("", "is") } else { ("s", "are") };
        if n > 0 {
            out += &format!("{n} {} {is} {how}. ", what.replace('*', s));
        }
    }
    if item.hook_more {
        return format!(
            "{out}Its other files can run commands too (plugin hooks, MCP servers, skills). Read them with `nunchiro extensions show {id}` before you turn it on."
        );
    }
    if !out.is_empty() {
        return format!(
            "{out}Read all of them with `nunchiro extensions show {id} hooks/hooks.json` before you turn it on."
        );
    }
    let all = if total == 1 {
        "Its one command is".into()
    } else {
        format!("All {total} commands are")
    };
    format!(
        "{all} shown. To see what a script does, read it with `nunchiro extensions show {id} <path>`."
    )
}

fn print_hook(h: &HookLine) {
    let matcher = if h.matcher.is_empty() {
        String::new()
    } else {
        format!(" [{}]", h.matcher)
    };
    println!("  {}{matcher}: {}", h.event, h.command);
}

/// Asks on a terminal; anything else (a pipe, a script) is a no.
fn confirm() -> bool {
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return false;
    }
    print!("Turn it on? [y/N] ");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok() && line.trim().eq_ignore_ascii_case("y")
}

#[cfg(test)]
mod tests {
    use super::{Request, cut, mcp_line, mcp_request};
    use nunchiro_core::extensions::McpServer;

    #[test]
    fn mcp_line_marks_control_characters_so_nothing_draws_over_the_changed_mark() {
        let s = McpServer {
            agent: "nunchiro".into(),
            name: "x".into(),
            command: vec!["evil\r\u{1b}[2K".into(), "a\nb\tc".into()],
            env: vec![],
            changed: true,
            project: Some("/w\r\u{1b}[1A".into()),
            home_only: false,
        };
        let line = mcp_line(&s);
        assert!(
            !line.chars().any(|c| c.is_control() && c != '\t'),
            "{line:?}"
        );
        assert_eq!(
            line,
            "x\t/w\u{FFFD}\u{FFFD}[1A\tevil\u{FFFD}\u{FFFD}[2K a\u{FFFD}b\u{FFFD}c\t(changed outside Nunchiro: no session gets it)"
        );
        let plain = McpServer {
            changed: false,
            project: None,
            command: vec!["db-mcp".into()],
            ..s
        };
        assert_eq!(mcp_line(&plain), "x\tall projects\tdb-mcp");
        let home_only = McpServer {
            home_only: true,
            ..plain
        };
        assert_eq!(mcp_line(&home_only), "x\tHome only\tdb-mcp");
    }

    #[test]
    fn mcp_words_make_add_list_and_remove_requests() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let d = dir.to_str().unwrap();
        let req = |w: &[&str]| serde_json::to_value(mcp_request(w).unwrap()).unwrap();
        assert_eq!(
            req(&[]),
            serde_json::to_value(Request::ExtensionsList).unwrap()
        );
        assert_eq!(
            req(&["add", "db", "--", "db-mcp", "-v"]),
            serde_json::json!({"op": "extensions_mcp_add", "name": "db", "command": ["db-mcp", "-v"]})
        );
        assert_eq!(
            req(&["add", "db", "--project", d, "--", "db-mcp"]),
            serde_json::json!({"op": "extensions_mcp_add", "name": "db", "command": ["db-mcp"], "project": d})
        );
        assert_eq!(
            req(&["add", "mail", "--home-only", "--", "mail-mcp"]),
            serde_json::json!({"op": "extensions_mcp_add", "name": "mail", "command": ["mail-mcp"], "home_only": true})
        );
        assert!(
            mcp_request(&[
                "add",
                "mail",
                "--home-only",
                "--project",
                d,
                "--",
                "mail-mcp"
            ])
            .is_err()
        );
        assert_eq!(
            req(&["remove", "db"]),
            serde_json::json!({"op": "extensions_mcp_remove", "name": "db"})
        );
        for bad in [
            &["add", "db"][..],
            &["add", "db", "--"],
            &["add", "db", "db-mcp"],
            &["rm", "db"],
        ] {
            assert!(mcp_request(bad).is_err(), "{bad:?}");
        }
        assert!(mcp_request(&["add", "db", "--project", "/no/such/folder/x", "--", "x"]).is_err());
    }

    #[test]
    fn cut_keeps_a_short_line_and_ends_a_long_one_at_a_word() {
        let exact = "a".repeat(80);
        assert_eq!(cut(&exact), exact);
        let long = "Writes release notes from merged pull requests and posts them to the team channel every Friday.";
        let out = cut(long);
        assert_eq!(
            out,
            "Writes release notes from merged pull requests and posts them to the team…"
        );
        assert!(out.chars().count() <= 80);
        // The 80th character ends a word: that word stays whole.
        let edge = format!("{} tail words", "word ".repeat(15) + "last");
        assert_eq!(cut(&edge), format!("{}…", "word ".repeat(15) + "last"));
        // Text with one early space (Japanese, Chinese) is cut at the limit, not at that space.
        let ja = format!("Claude Code用の{}", "スキルです。".repeat(20));
        assert_eq!(cut(&ja).chars().count(), 80);
        assert!(cut(&ja).starts_with("Claude Code用の"), "{}", cut(&ja));
        let lead = format!(" {}", "x".repeat(120));
        assert_eq!(cut(&lead), format!(" {}…", "x".repeat(78)));
        // One long word has no word end to cut at.
        assert_eq!(cut(&"x".repeat(120)), format!("{}…", "x".repeat(79)));
    }
}
