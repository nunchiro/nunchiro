//! What a click in the window sends for a session of the user that has ended, through the real preparation and start.
//! The requests are the ones of web/src: chrome/restart.ts, PermissionNeeded.tsx, chrome/useTabs.ts, history/HistoryView.tsx.
use super::super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
use super::super::cases::each_case;
use super::*;
use crate::api::PermissionChoice::{AcceptEdits, Own};
mod open_ways_tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
    /// Resume, Restart session, Continue in History and Reopen of a closed tab send the same request.
    Listed,
    Opened,
    NoTurn,
    Undo,
    Gone,
    Late,
}
use Click::{Gone, Late, Listed, NoTurn, Opened, Undo};

impl Click {
    fn name(self) -> &'static str {
        match self {
            Listed => "Resume, Restart, Continue, Reopen",
            Opened => "the same after a start of Nunchiro",
            NoTurn => "the same before a finished turn",
            Undo => "Reopen in the Undo time of Close session",
            Gone => "Continue in History after Close session",
            Late => "Reopen after the Undo time of Close session",
        }
    }
}

fn label(mode: PermissionChoice) -> &'static str {
    match mode {
        Own => "none",
        Ask => "Ask",
        AcceptEdits => "Accept edits",
        Auto => "Auto",
        FullAccess => "Full access",
    }
}

/// The name of a mode in the row of a session, for this table.
fn shown(footer: &str) -> &'static str {
    match footer {
        "manual" | "ask" => "Ask",
        "plan" => "Plan",
        "accept edits" => "Accept edits",
        "auto" => "Auto",
        _ => "Full access",
    }
}

fn height(label: &str) -> u8 {
    match label {
        "Ask" | "Plan" => 0,
        "Accept edits" => 1,
        "Auto" => 2,
        _ => 3,
    }
}

/// The mode in the words that the agent really got.
fn begins(kind: AgentKind, argv: &[String]) -> &'static str {
    let plan = argv.windows(2).any(|w| w == ["--permission-mode", "plan"]);
    match loudest(kind, argv) {
        None => "none",
        Some(Ask) if plan => "Plan",
        Some(mode) => label(mode),
    }
}

/// One frame of the window.
fn send(t: &Tree, frame: serde_json::Value) -> Response {
    let out = crate::http::tests::window_answer(&t.core, &t.home, frame);
    serde_json::from_value(out["response"].clone()).unwrap()
}

/// The sessions of one agent in one folder.
struct Place<'a> {
    t: &'a Tree,
    kind: AgentKind,
    agent: &'static str,
    home: bool,
    folder: PathBuf,
}

impl<'a> Place<'a> {
    fn of(t: &'a Tree, kind: AgentKind, agent: &'static str, home: bool) -> Self {
        let folder = match home {
            true => crate::team::Team::open(&t.home).home(),
            false => t.project.clone(),
        };
        fs::create_dir_all(&folder).unwrap();
        if kind == AgentKind::Acp {
            // It begins in Auto, also when it loads a conversation.
            let modes = ["modes:auto,request-review,accept-edits,plan,turbo", "load"];
            approve_fake_acp(&t.home, agent, &t.home.join("acp.log"), &modes);
        }
        Self {
            t,
            kind,
            agent,
            home,
            folder,
        }
    }
    /// The setting for new sessions, of Home its own one.
    fn stores(&self, mode: PermissionChoice) {
        let mut core = self.t.core();
        if self.home {
            let name = match mode {
                FullAccess => "full-access",
                AcceptEdits => "accept-edits",
                _ => "ask",
            };
            let key = crate::home_lock::MODE_KEY.to_string();
            core.settings.features.insert(key, serde_json::json!(name));
            return;
        }
        let agent = (self.kind == AgentKind::Acp).then_some(self.agent);
        core.set_agent_permission(self.kind, mode, agent).unwrap();
    }
    /// The ACP agent has opened its session, and no change of the mode is on its way.
    fn settles(&self, id: &str) {
        let still = |c: &mut Sessions| {
            let acp = c.entries[id].acp.as_ref();
            acp.is_some_and(|a| a.handshaken() && !a.mode_in_flight())
        };
        wait_step(&mut self.t.core(), still, "the mode of the agent");
    }
    /// The ACP agent of `id` stops by itself.
    fn halts(&self, id: &str) {
        let mut core = self.t.core();
        let entry = core.entries.get_mut(id).unwrap();
        entry.acp.as_mut().unwrap().stop();
        let gone = |c: &mut Sessions| c.entries[id].acp.is_none();
        wait_step(&mut core, gone, "the end of the agent");
    }
    /// `ended` for an ACP agent: the user picks the mode `old` while the session runs.
    fn acp_ended(&self, old: Option<&str>) -> String {
        self.stores(Own);
        let start = StartSession {
            kind: self.kind,
            ..claude_start(&self.folder, &[self.agent])
        };
        let id = self.t.start(None, start, |_| ()).unwrap().id;
        self.settles(&id);
        let mut core = self.t.core();
        core.set_mode("user", &id, old.unwrap_or("auto")).unwrap();
        drop(core);
        self.settles(&id);
        self.halts(&id);
        let mut core = self.t.core();
        if old.is_none() {
            let meta = &mut core.entries.get_mut(&id).unwrap().meta;
            (meta.ran_mode, meta.start_mode, meta.next_mode) = (None, None, None);
            core.save().unwrap();
        }
        id
    }
    /// A session of the user that ran in the mode `old` and stopped by itself. None: its row names no mode. `by`: how the
    /// row knows it. `n` makes its conversation.
    fn ended(&self, old: Option<&str>, by: &str, n: usize) -> String {
        if self.kind == AgentKind::Acp {
            return self.acp_ended(old);
        }
        let choice = match old.map(shown) {
            Some("Ask") => Ask,
            Some("Accept edits") => AcceptEdits,
            Some("Full access") => FullAccess,
            _ => Auto,
        };
        self.stores(if by == "changed" { FullAccess } else { choice });
        let start = StartSession {
            kind: self.kind,
            ..claude_start(&self.folder, &[])
        };
        let id = self.t.start(None, start, |_| ()).unwrap().id;
        if by != "first start" {
            self.t.shows(&id, old);
        }
        self.t.stops(&id);
        let mut core = self.t.core();
        let entry = core.entries.get_mut(&id).unwrap();
        entry.meta.agent_session_id = Some(format!("0f0f0f0f-1111-4222-8333-{n:012}"));
        core.save().unwrap();
        id
    }
    /// The user presses `click` for the ended session `id` while the setting is `setting`.
    fn press(&self, id: &str, click: Click, setting: PermissionChoice) -> Result<Session, String> {
        let t = self.t;
        let old = t.core().entries[id].meta.clone();
        if matches!(click, Undo | Gone | Late) {
            let close = serde_json::json!({ "id": 1, "request": { "op": "close", "id": id } });
            send(t, close).unwrap();
            assert!(!t.core().entries.contains_key(id));
        }
        if matches!(click, Gone | Late) {
            t.core().finish_close(u64::MAX);
            assert!(!t.core().entries.contains_key(id));
        }
        if click == Opened {
            t.reopen(|_| ());
            set_allow_full(&mut t.core(), true);
        }
        self.stores(setting);
        // Before a finished turn the window asks for a new conversation in the folder of the old one. An ACP agent reports
        // its conversation at once, so there it goes on.
        let (project, talk) = match click {
            NoTurn if self.kind != AgentKind::Acp => (&old.cwd, None),
            _ => (&old.project, old.agent_session_id.as_ref()),
        };
        let mut start = serde_json::json!({
            "kind": old.kind, "project": project, "label": old.label,
            "model": old.model, "effort": old.effort, "resume": talk,
        });
        if let Some(agent) = &old.acp_agent {
            start["args"] = serde_json::json!([agent]);
        }
        // History finds this conversation on the disk only. It knows no session, so it names none.
        if click == Gone {
            start["label"] = "".into();
            (start["model"], start["effort"]) = Default::default();
        }
        let mut frame =
            serde_json::json!({ "id": 2, "request": { "op": "start", "session": start } });
        if click != Gone {
            frame["replaces"] = serde_json::json!([id, true]);
        }
        session_in(send(t, frame))
    }
    /// The mode in which the agent of the new session `id` begins.
    fn begins_in(&self, id: &str) -> &'static str {
        if self.kind != AgentKind::Acp {
            return begins(self.kind, &self.t.argv(id));
        }
        self.settles(id);
        let core = self.t.core();
        let now = core.snapshot_session(&core.entries[id].meta.clone());
        let mode = now.canonical_mode.expect("the mode that the window shows");
        label(crate::caps::canonical::to_choice(mode))
    }
    /// How the session begins after the click, and whether Full access is in its cycle.
    fn after(&self, id: &str, click: Click, setting: PermissionChoice) -> (&'static str, bool) {
        let started = self.press(id, click, setting);
        if self.kind == AgentKind::Acp {
            let Ok(next) = started else {
                return ("not started", false);
            };
            let mode = self.begins_in(&next.id);
            self.t.end(&next.id);
            return (mode, false);
        }
        let next = started.unwrap().id;
        let argv = self.t.argv(&next);
        self.t.end(&next);
        let skips = [
            "--allow-dangerously-skip-permissions",
            "--dangerously-skip-permissions",
        ];
        let cycle = argv.iter().any(|word| skips.contains(&word.as_str()));
        (begins(self.kind, &argv), cycle)
    }
    /// How it begins without the rule for ended sessions.
    fn before(&self, click: Click, old: Option<&str>, setting: PermissionChoice) -> &'static str {
        let keeps = self.kind == AgentKind::Claude && !self.home;
        let gemini =
            self.kind == AgentKind::Acp && crate::agent_permission::default_acp(self.agent) == Auto;
        match click {
            // The conversation of an ACP agent goes on only from its row.
            Undo | Gone | Late if self.kind == AgentKind::Acp => "not started",
            // Without the rule the agent begins where it likes: this one in Auto.
            // Gemini supports `--dangerously-skip-permissions` and restores Full access on Own too.
            _ if self.kind == AgentKind::Acp => match setting {
                Ask | AcceptEdits => label(setting),
                FullAccess if gemini => "Full access",
                Own if gemini && old.map(shown) == Some("Full access") => "Full access",
                _ => "Auto",
            },
            // The core does not know the session that the window names.
            Late => "Ask",
            Listed | Opened if keeps => old.map_or(label(setting), shown),
            // Full access in Home is Accept edits with a hook.
            _ if self.home && setting == FullAccess => "Accept edits",
            _ => label(setting),
        }
    }
    /// How it has to begin.
    fn wanted(&self, click: Click, old: Option<&str>, setting: PermissionChoice) -> &'static str {
        let before = self.before(click, old, setting);
        let ruled = self.kind != AgentKind::Codex && !self.home;
        if !ruled || matches!(before, "none" | "not started") {
            return before;
        }
        // An ACP session whose mode is not known counts as Ask, except Gemini (Auto).
        if self.kind == AgentKind::Acp
            && old.is_none()
            && crate::agent_permission::default_acp(self.agent) != Auto
        {
            return "Ask";
        }
        // Plan does less than Ask, and a new conversation in the place of the old one keeps it too.
        if self.kind == AgentKind::Claude && old == Some("plan") && !matches!(click, Gone | Late) {
            return "Plan";
        }
        let most = match (click, old.map(shown)) {
            (Gone, _) | (_, None) => "Auto",
            (_, Some("Plan")) => "Ask",
            (_, Some(old)) => old,
        };
        let limits = [before, most, label(setting)];
        limits.into_iter().min_by_key(|l| height(l)).unwrap()
    }
}

/// Prints how each click begins, and compares it.
fn table(kind: AgentKind, agents: &[&'static str], home: bool, clicks: &[Click]) {
    let settings: &[PermissionChoice] = match kind {
        AgentKind::Acp if clicks == [Listed] => &[Ask, AcceptEdits, Auto, FullAccess, Own],
        _ if home => &[Ask, AcceptEdits, FullAccess],
        AgentKind::Claude => &[Ask, AcceptEdits, Auto, FullAccess, Own],
        AgentKind::Codex => &[Ask, Auto, FullAccess, Own],
        _ => &[Ask, FullAccess],
    };
    let olds: &[Option<&str>] = match kind {
        AgentKind::Codex => &[Some("ask"), Some("auto"), Some("full-access"), None],
        _ => &[
            Some("manual"),
            Some("accept edits"),
            Some("plan"),
            Some("auto"),
            Some("bypass permissions"),
            None,
        ],
    };
    let cases: Vec<(&'static str, Click, PermissionChoice)> = agents
        .iter()
        .flat_map(|&agent| {
            clicks.iter().flat_map(move |&click| {
                settings.iter().map(move |&setting| (agent, click, setting))
            })
        })
        .collect();
    fake_agents();
    let _shared_dir = tempfile::tempdir().unwrap();
    let _shared_home = IsolatedHome::new(&_shared_dir.path().canonicalize().unwrap().join("user"));
    let per_case = each_case(&cases, |&(agent, click, setting)| {
        let session = if home {
            "Claude Home".into()
        } else if kind == AgentKind::Acp {
            format!("Acp({agent})")
        } else {
            format!("{kind:?}")
        };
        let t = Tree::without_env();
        let place = Place::of(&t, kind, agent, home);
        let all = kind == AgentKind::Claude && !home && click == Listed;
        let (mut rows, mut high, mut n) = (vec![], vec![], 0);
        for &old in olds {
            for by in ["footer", "first start", "changed"] {
                // No setting is Plan, and a row without a mode has nothing to know it by.
                let real = match by {
                    "footer" => true,
                    "first start" => all && old.is_some_and(|old| old != "plan"),
                    _ => all && old.is_some(),
                };
                if !real {
                    continue;
                }
                n += 1;
                let id = place.ended(old, by, n);
                let (begins, cycle) = place.after(&id, click, setting);
                let cycle = if cycle { "yes" } else { "no" };
                let (ran, by) = old.map_or(("not known", "-"), |old| (shown(old), by));
                let set = label(setting);
                let row = format!(
                    "{} | {session} | {ran} | {by} | {set} | {begins} | {cycle}",
                    click.name()
                );
                let before = place.before(click, old, setting);
                let wanted = place.wanted(click, old, setting);
                assert!(
                    [before, wanted].contains(&begins),
                    "{row}: {before}, {wanted}"
                );
                if begins != wanted {
                    high.push(format!("{row}, not {wanted}"));
                }
                rows.push(row);
            }
        }
        (rows, high)
    });
    println!(
        "click | session | old mode | known by | setting | begins in | Full access in the cycle"
    );
    let mut high = vec![];
    for (rows, too_high) in per_case {
        for row in rows {
            println!("{row}");
        }
        high.extend(too_high);
    }
    assert!(high.is_empty(), "too high:\n{}", high.join("\n"));
}

#[test]
fn the_table_of_window_clicks_for_a_listed_session() {
    table(AgentKind::Claude, &[""], false, &[Listed, Opened]);
}

#[test]
fn the_table_of_window_clicks_without_a_turn_or_a_row() {
    table(AgentKind::Claude, &[""], false, &[NoTurn, Undo, Gone, Late]);
}

#[test]
fn the_table_of_window_clicks_in_home() {
    let clicks = [Listed, Opened, NoTurn, Undo, Gone, Late];
    table(AgentKind::Claude, &[""], true, &clicks);
}

/// The rule for ended sessions does not count for Codex: each click is as before.
#[test]
fn the_table_of_window_clicks_for_codex() {
    let clicks = [Listed, Opened, NoTurn, Undo, Gone, Late];
    table(AgentKind::Codex, &[""], false, &clicks);
}

/// An ACP session begins at most in its old mode, and at most in the setting. History lists no conversation of an ACP
/// agent from the disk.
#[test]
fn the_table_of_window_clicks_for_acp() {
    table(AgentKind::Acp, &["fake", "antigravity"], false, &[Listed]);
}

#[cfg(feature = "measure")]
#[test]
fn the_table_of_the_other_window_clicks_for_acp() {
    table(
        AgentKind::Acp,
        &["fake", "antigravity"],
        false,
        &[Opened, NoTurn, Undo, Late],
    );
}

// The clicks by name. The setting is Full access.

/// How a session of the user that ran in `old` begins after `click`. `own`: Claude's own settings since it ended.
fn click_after(old: &str, click: Click, own: Option<&str>) -> &'static str {
    let t = Tree::new();
    let place = Place::of(&t, AgentKind::Claude, "", false);
    let id = place.ended(Some(old), "first start", 1);
    if let Some(own) = own {
        let folder = t.home.join("user/.claude");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("settings.json"), own).unwrap();
    }
    place.after(&id, click, FullAccess).0
}

/// The row of the session is still there, and it finished a turn: its mode always came back.
#[test]
fn a_click_for_a_listed_session_begins_in_its_old_mode() {
    for click in [Listed, Opened] {
        assert_eq!(click_after("auto", click, None), "Auto");
        assert_eq!(click_after("manual", click, None), "Ask");
    }
}

/// Its row is gone, and the mode with it: Auto, also when the session asked.
#[test]
fn a_closed_session_goes_on_from_history_at_most_in_auto() {
    assert_eq!(click_after("auto", Gone, None), "Auto");
    assert_eq!(click_after("manual", Gone, None), "Auto");
}

#[test]
fn a_session_without_a_finished_turn_begins_again_in_its_old_mode() {
    assert_eq!(click_after("auto", NoTurn, None), "Auto");
    assert_eq!(click_after("manual", NoTurn, None), "Ask");
}

#[test]
fn a_session_in_auto_asks_after_a_click_where_auto_is_turned_off() {
    let own = r#"{"disableAutoMode":"disable"}"#;
    assert_eq!(click_after("auto", Listed, Some(own)), "Ask");
}

#[test]
fn a_tab_that_opens_again_in_the_undo_time_begins_in_its_old_mode() {
    assert_eq!(click_after("auto", Undo, None), "Auto");
    assert_eq!(click_after("manual", Undo, None), "Ask");
}
