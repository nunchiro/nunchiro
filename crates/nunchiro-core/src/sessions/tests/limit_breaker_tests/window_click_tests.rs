//! What a click in the window sends for a session of the user that has ended, through the real preparation and start.
//! The requests are the ones of web/src: chrome/restart.ts, PermissionNeeded.tsx, chrome/useTabs.ts, history/HistoryView.tsx.
use super::super::acp_perm_mode_tests::approve_fake_acp;
use super::*;
use crate::api::PermissionChoice::{AcceptEdits, Own};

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
    home: bool,
    folder: PathBuf,
}

impl<'a> Place<'a> {
    fn of(t: &'a Tree, kind: AgentKind, home: bool) -> Self {
        let folder = match home {
            true => crate::team::Team::open(&t.home).home(),
            false => t.project.clone(),
        };
        fs::create_dir_all(&folder).unwrap();
        if kind == AgentKind::Acp {
            let modes = ["modes:request-review,accept-edits,auto,turbo", "load"];
            approve_fake_acp(&t.home, "fake", &t.home.join("acp.log"), &modes);
        }
        Self {
            t,
            kind,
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
        let agent = (self.kind == AgentKind::Acp).then_some("fake");
        core.set_agent_permission(self.kind, mode, agent).unwrap();
    }
    /// The setting while a session starts that then ends in the mode `old`.
    fn set_for(old: Option<&str>, by: &str) -> PermissionChoice {
        match old.map(shown) {
            _ if by == "changed" => FullAccess,
            old => Self::choice(old),
        }
    }
    fn choice(old: Option<&str>) -> PermissionChoice {
        match old {
            Some("Ask") => Ask,
            Some("Accept edits") => AcceptEdits,
            Some("Full access") => FullAccess,
            _ => Auto,
        }
    }
    /// A session of the user that ran in the mode `old` and stopped by itself. None: its row names no mode. `by`: how the
    /// row knows it. `n` makes its conversation.
    fn ended(&self, old: Option<&str>, by: &str, n: usize) -> String {
        let choice = Self::choice(old.map(shown));
        self.stores(Self::set_for(old, by));
        let args: &[&str] = match self.kind {
            AgentKind::Acp => &["fake"],
            _ => &[],
        };
        let start = StartSession {
            kind: self.kind,
            ..claude_start(&self.folder, args)
        };
        let id = self.t.start(None, start, |_| ()).unwrap().id;
        if by != "first start" {
            self.t.shows(&id, old);
        }
        if self.kind != AgentKind::Acp {
            self.t.stops(&id);
        }
        let mut core = self.t.core();
        let entry = core.entries.get_mut(&id).unwrap();
        entry.meta.agent_session_id = Some(format!("0f0f0f0f-1111-4222-8333-{n:012}"));
        if let Some(acp) = entry.acp.as_mut() {
            acp.stop();
            entry.meta.start_mode = old.map(|_| choice);
        }
        entry.acp = None;
        (entry.meta.state, entry.meta.pid) = (crate::api::SessionState::Exited, None);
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
        // Before a finished turn the window asks for a new conversation in the folder of the old one.
        let (project, talk) = match click {
            NoTurn => (&old.cwd, None),
            _ => (&old.project, old.agent_session_id.as_ref()),
        };
        let mut start = serde_json::json!({
            "kind": old.kind, "project": project, "label": old.label,
            "model": old.model, "effort": old.effort, "resume": talk,
        });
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
    /// How the session begins after the click, and whether Full access is in its cycle.
    fn after(&self, id: &str, click: Click, setting: PermissionChoice) -> (&'static str, bool) {
        let started = self.press(id, click, setting);
        if self.kind == AgentKind::Acp {
            let failed = |s: &Session| s.state == crate::api::SessionState::Failed;
            let runs = started.as_ref().is_ok_and(|s| !failed(s));
            return (if runs { "started" } else { "not started" }, false);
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
        match click {
            // The request of the window names no ACP agent.
            _ if self.kind == AgentKind::Acp => "not started",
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
        if self.kind != AgentKind::Claude || self.home || before == "none" {
            return before;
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
fn table(kind: AgentKind, home: bool, clicks: &[Click]) {
    let settings: &[PermissionChoice] = match kind {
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
    let session = if home {
        "Claude Home".into()
    } else {
        format!("{kind:?}")
    };
    println!(
        "click | session | old mode | known by | setting | begins in | Full access in the cycle"
    );
    let mut high = vec![];
    for &click in clicks {
        for &setting in settings {
            let t = Tree::new();
            let place = Place::of(&t, kind, home);
            let all = kind == AgentKind::Claude && !home && click == Listed;
            let mut cases = vec![];
            for &old in olds {
                for by in ["footer", "first start", "changed"] {
                    // No setting is Plan, and a row without a mode has nothing to know it by.
                    let real = match by {
                        "footer" => true,
                        "first start" => all && old.is_some_and(|old| old != "plan"),
                        _ => all && old.is_some(),
                    };
                    if real {
                        cases.push((cases.len() + 1, old, by));
                    }
                }
            }
            // First all sessions end, those with one setting at the same time, and then the user presses for each.
            let mut ended = vec![];
            for set in [Ask, AcceptEdits, Auto, FullAccess] {
                let same = cases
                    .iter()
                    .filter(|(_, old, by)| Place::set_for(*old, by) == set);
                let same: Vec<_> = same.copied().collect();
                ended.extend(each_row(false, &same, |&(n, old, by)| {
                    (n, old, by, place.ended(old, by, n), click, setting)
                }));
            }
            ended.sort_by_key(|case| case.0);
            // One close waits for its Undo at a time, and a start of Nunchiro changes the core for all.
            let in_turn = matches!(click, Undo | Opened);
            let after = each_row(in_turn, &ended, |(.., id, click, setting)| {
                place.after(id, *click, *setting)
            });
            for ((_, old, by, ..), (begins, cycle)) in ended.into_iter().zip(after) {
                let cycle = if cycle { "yes" } else { "no" };
                let (ran, by) = old.map_or(("not known", "-"), |old| (shown(old), by));
                let set = label(setting);
                let row = format!(
                    "{} | {session} | {ran} | {by} | {set} | {begins} | {cycle}",
                    click.name()
                );
                println!("{row}");
                let before = place.before(click, old, setting);
                let wanted = place.wanted(click, old, setting);
                assert!(
                    [before, wanted].contains(&begins),
                    "{row}: {before}, {wanted}"
                );
                if begins != wanted {
                    high.push(format!("{row}, not {wanted}"));
                }
            }
        }
    }
    assert!(high.is_empty(), "too high:\n{}", high.join("\n"));
}

#[test]
fn the_table_of_window_clicks_for_a_listed_session() {
    table(AgentKind::Claude, false, &[Listed, Opened]);
}

#[test]
fn the_table_of_window_clicks_without_a_turn_or_a_row() {
    table(AgentKind::Claude, false, &[NoTurn, Undo, Gone, Late]);
}

#[test]
fn the_table_of_window_clicks_in_home() {
    let clicks = [Listed, Opened, NoTurn, Undo, Gone, Late];
    table(AgentKind::Claude, true, &clicks);
}

/// The rule for ended sessions does not count for Codex: each click is as before.
#[test]
fn the_table_of_window_clicks_for_codex() {
    let clicks = [Listed, Opened, NoTurn, Undo, Gone, Late];
    table(AgentKind::Codex, false, &clicks);
}

/// The same for an ACP agent. History lists no conversation of one from the disk.
#[test]
fn the_table_of_window_clicks_for_acp() {
    let clicks = [Listed, Opened, NoTurn, Undo, Late];
    table(AgentKind::Acp, false, &clicks);
}

// The clicks by name. The setting is Full access.

/// How a session of the user that ran in `old` begins after `click`. `own`: Claude's own settings since it ended.
fn click_after(old: &str, click: Click, own: Option<&str>) -> &'static str {
    let t = Tree::new();
    let place = Place::of(&t, AgentKind::Claude, false);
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
