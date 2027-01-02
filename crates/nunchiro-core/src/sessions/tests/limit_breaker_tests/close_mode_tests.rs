//! A session goes on in a new run. The mode in which it runs when that run starts is the limit, also when the user changed
//! it a moment before.
use super::super::super::exit_proof::DURING_CLOSE_HANDLE_STOP;
use super::*;
use crate::api::PermissionChoice::AcceptEdits;
use crate::team::turnover::{How, run};
mod way_back_tests;

/// What the footer of Claude shows, and the most that the next run may have then.
const FOOTERS: [(&str, PermissionChoice); 3] = [
    ("⏵⏵ auto mode on", Auto),
    ("⏵⏵ accept edits on", AcceptEdits),
    ("⏸ manual mode on", Ask),
];

thread_local! {
    /// The mode that the core read last from a footer, for the text of a failure.
    static READ: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The agent of `id` draws `footer`, and the core reads it.
fn draws(core: &Mutex<Sessions>, id: &str, footer: &str) {
    draws_screen(core, id, &footer_bytes(footer));
}
fn draws_screen(core: &Mutex<Sessions>, id: &str, screen: &[u8]) {
    use crate::sessions::screen::{FooterMode, footer_mode};
    let mut core = core.lock().unwrap();
    core.observe().unwrap();
    let observer = &mut core.entries.get_mut(id).unwrap().observer;
    observer.screen.feed(screen);
    (observer.behind, observer.unlisted, observer.before_box) = (false, false, false);
    // These bytes did not come from the terminal, so the core is told to read the screen again.
    observer.recheck = true;
    let shown = footer_mode(&observer.screen.text(), AgentKind::Claude);
    core.observe().unwrap();
    let meta = &core.entries[id].meta;
    let row = (meta.start_mode, meta.ran_mode.clone());
    match &shown {
        FooterMode::Known(mode) => assert_eq!(row, (None, Some(mode.clone())), "it was read"),
        FooterMode::Absent => {}
        _ => assert_eq!(row.0, Some(Ask), "it was read"),
    }
    READ.set(format!("{shown:?}"));
}

impl Tree {
    /// A session of the user in `mode`, on the user's own account and not on the one picked for new sessions.
    fn on_own_account(&self, mode: &str) -> String {
        let start = StartSession {
            account: Some(String::new()),
            ..claude_start(&self.project, &["--permission-mode", mode])
        };
        self.start(None, start, |_| ()).unwrap().id
    }
    /// A session of the user in Auto. Its account has the record of the conversation.
    fn runs_in_auto(&self) -> String {
        self.runs_in("auto", FOOTERS[0].0, Auto)
    }
    fn runs_in(&self, word: &str, footer: &str, mode: PermissionChoice) -> String {
        let id = self.on_own_account(word);
        draws(&self.core, &id, footer);
        assert_eq!(self.stored(&id), Some(mode));
        self.has_a_record(&id);
        id
    }
    /// The account of `id` has the record of its conversation.
    pub(super) fn has_a_record(&self, id: &str) {
        let talk = self.core().entries[id].meta.agent_session_id.clone();
        let own = crate::accounts::config_home(AgentKind::Claude, None).unwrap();
        assert!(own.starts_with(&self.home), "a folder of this test");
        let records = own.join("projects/p");
        fs::create_dir_all(&records).unwrap();
        fs::write(records.join(format!("{}.jsonl", talk.unwrap())), "{}\n").unwrap();
    }
    /// `id` shows `footer` after the next start is prepared, and before the lock that makes it.
    fn draws_meanwhile(&self, id: &str, footer: &str) {
        self.screen_meanwhile(id, footer_bytes(footer));
    }
    fn screen_meanwhile(&self, id: &str, screen: Vec<u8>) {
        let (core, id) = (self.core.clone(), id.to_string());
        IN_PREPARE.set(Some(Box::new(move || draws_screen(&core, &id, &screen))));
    }
    /// What is wrong with the new run: `most` was the mode when it started. A mode that nobody lowered stays.
    fn wrong(&self, new: Result<Session, String>, most: PermissionChoice) -> Option<String> {
        let new = match new {
            Ok(new) => new,
            Err(e) => return Some(format!("did not start: {e}")),
        };
        let ran = loudest(new.kind, &self.argv(&new.id));
        let stored = self.stored(&new.id);
        let right = |mode: PermissionChoice| match most {
            Auto | FullAccess => mode == most,
            _ => rank(mode) <= rank(most),
        };
        // Arguments that name no mode leave it to the agent, so they are no limit.
        let fits = ran.is_some_and(right) && stored.is_none_or(right);
        let read = READ.with_borrow(String::clone);
        (!fits).then(|| {
            format!(
                "the core read {read} first; it ran in {ran:?}, stored {stored:?}; the limit is {most:?}"
            )
        })
    }
    /// `wrong` for New Lead. It takes over the typed words of the session before it. A typed word above the limit is taken
    /// out and gets no other in its place, so the configuration of Claude decides: Ask here, which is not above the limit.
    fn wrong_lead(&self, new: Result<Session, String>, most: PermissionChoice) -> Option<String> {
        self.wrong(new.clone(), most).and(self.wrong(new, Ask))
    }
    pub(super) fn moves(&self, id: &str) -> Result<Session, String> {
        assert_eq!(self.core().entries[id].meta.account, None);
        let moved = failover::serve(&self.core, None, id, Some("plan".into()), None);
        session_in(moved)
    }
    /// The user presses New Lead. `between` runs after the first answer and before the new session is made.
    pub(super) fn presses_new_lead(&self, between: impl FnOnce()) -> Result<Session, String> {
        let now = std::time::Duration::ZERO;
        assert!(run(&self.core, &self.project, How::Now, now)?.is_none());
        between();
        let new = run(&self.core, &self.project, How::Anyway, now)?;
        Ok(new.ok_or("no new Lead")?.session)
    }
    pub(super) fn restarts_running(&self, id: &str) -> Result<Session, String> {
        // It goes on in a known conversation, so it has ended a turn.
        for works in [true, false] {
            self.core().queue.acp_turn(id, works).unwrap();
        }
        let fix = crate::problems::Fix::RestartRunning;
        session_in(crate::sessions::problem_fix(&self.core, None, id, fix))
    }
}

fn with_accounts() -> Tree {
    Tree::on(Some(crate::accounts::Agent::Claude))
}

/// Runs `goes_on` once for each footer, with the most that the new run may have. No case may be wrong.
fn each_footer(goes_on: impl Fn(&'static str, PermissionChoice) -> Option<String>) {
    let wrong = FOOTERS.map(|(footer, most)| goes_on(footer, most).map(|why| (footer, why)));
    let wrong: Vec<_> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The user restarts a Lead. Its footer changes while the next run is prepared.
#[test]
fn a_lead_restarts_in_the_mode_it_has_after_the_preparation() {
    each_footer(|footer, most| {
        let t = Tree::new();
        let id = t.runs_in_auto();
        t.coordinates(&id);
        t.draws_meanwhile(&id, footer);
        t.wrong(t.restarts_running(&id), most)
    });
}

/// The row of the Lead gets a lower mode while its agent stops. The core has no terminal of it then, so no footer is read.
#[test]
fn a_lead_restarts_in_the_mode_it_has_while_it_stops() {
    each_footer(|_, most| {
        let t = Tree::new();
        let id = t.runs_in_auto();
        t.coordinates(&id);
        let (core, old) = (t.core.clone(), id.clone());
        DURING_CLOSE_HANDLE_STOP.set(Some(Box::new(move || {
            let mut core = core.lock().unwrap();
            core.entries.get_mut(&old).unwrap().meta.start_mode = Some(most);
        })));
        let new = t.restarts_running(&id);
        let stopped = DURING_CLOSE_HANDLE_STOP.take().is_none();
        assert!(stopped, "it did not stop: {:?}", new.map(|new| new.id));
        t.wrong(new, most)
    });
}

/// The user moves a session that runs to another account.
#[test]
fn a_session_moves_to_another_account_in_the_mode_it_has_then() {
    each_footer(|footer, most| {
        let t = with_accounts();
        let id = t.runs_in_auto();
        t.draws_meanwhile(&id, footer);
        t.wrong(t.moves(&id), most)
    });
}

/// The same for a Lead.
#[test]
fn a_lead_moves_to_another_account_in_the_mode_it_has_then() {
    each_footer(|footer, most| {
        let t = with_accounts();
        let id = t.runs_in_auto();
        t.coordinates(&id);
        t.draws_meanwhile(&id, footer);
        t.wrong(t.moves(&id), most)
    });
}

/// The user presses New Lead. The session before it goes on beside the new one.
#[test]
fn a_new_lead_starts_in_the_mode_of_the_lead_before_it() {
    each_footer(|footer, most| {
        let t = Tree::new();
        let id = t.runs_in_auto();
        t.coordinates(&id);
        t.wrong(t.presses_new_lead(|| t.draws_meanwhile(&id, footer)), most)
    });
}

/// A menu, or a hint in the place of the mode, hides the footer of a Lead in Full access. The mode stays.
#[test]
fn a_menu_over_the_footer_keeps_the_mode_of_a_lead() {
    let picker = include_str!("../../../../tests/fixtures/claude-2.1.318-model-picker.txt");
    let picker = format!("\x1b[2J\x1b[H{}", picker.replace('\n', "\r\n")).into_bytes();
    let mut wrong = vec![];
    for name in ["New Lead", "another account", "the restart of a Lead"] {
        let t = with_accounts();
        let footer = "⏵⏵ bypass permissions on";
        let id = t.runs_in("bypassPermissions", footer, FullAccess);
        t.coordinates(&id);
        let hides = |screen: &[u8]| t.screen_meanwhile(&id, screen.to_vec());
        let new = match name {
            "New Lead" => t.presses_new_lead(|| hides(&picker)),
            "another account" => {
                hides(&picker);
                t.moves(&id)
            }
            // It is refused while a menu waits for the user.
            _ => {
                hides(&footer_bytes("? for shortcuts"));
                t.restarts_running(&id)
            }
        };
        assert_eq!(READ.with_borrow(String::clone), "Absent", "{name}");
        wrong.extend(t.wrong(new, FullAccess).map(|why| (name, why)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Lines that Claude 2.1.358 really draws under its input box, and what the core reads. A cut line comes from a narrow
/// terminal: Claude leaves out the words that do not fit.
#[test]
fn the_lines_under_the_input_box_and_what_the_core_reads() {
    use crate::sessions::screen::{FooterMode, footer_mode};
    let known = |mode: &str| FooterMode::Known(mode.into());
    let cases = [
        ("⏵⏵ auto mode on · ← 2…", known("auto")),
        ("⏵⏵ auto", known("auto")),
        ("⏸ manual mode on · ? for shortcuts", known("manual")),
        ("⏸ manual", known("manual")),
        ("⏵⏵ accept edits", known("accept edits")),
        ("⏵⏵ bypass permissions", known("bypass permissions")),
        ("⏵⏵ accept  · …", FooterMode::Unknown),
        ("⏵⏵ accept", FooterMode::Unknown),
        ("⏵⏵ bypass", FooterMode::Unknown),
        ("⏵⏵", FooterMode::Absent),
        ("? for shortcuts", FooterMode::Absent),
        ("ctrl+c again to exit", FooterMode::Absent),
        ("! for shell mode", FooterMode::Absent),
        ("• No computer use: exit and run …", FooterMode::Absent),
        ("esc to interrupt", FooterMode::Absent),
    ];
    let rule = "─".repeat(24);
    for (line, reads) in cases {
        let screen = format!("{rule}\n❯ \n{rule}\n  {line}\n");
        let read = footer_mode(&screen, AgentKind::Claude);
        assert_eq!(read, reads, "{line}");
        assert_eq!(footer_mode(&screen, AgentKind::Codex), FooterMode::Absent);
    }
    // A menu or a question in the place of the input box names no mode.
    let picker = include_str!("../../../../tests/fixtures/claude-2.1.318-model-picker.txt");
    let question = "Do you want to proceed?\n❯ 1. Yes\n  2. No\n\n  ⏵⏵ accept\n";
    for screen in [picker, question] {
        let read = footer_mode(screen, AgentKind::Claude);
        assert_eq!(read, FooterMode::Absent, "{screen}");
    }
}

/// How long the core keeps a mode that it does not know: until the footer names one again, also behind a menu.
#[test]
fn an_unknown_mode_stays_until_the_footer_names_one() {
    let t = Tree::new();
    let id = t.runs_in_auto();
    draws(&t.core, &id, "? for shortcuts");
    assert_eq!(t.stored(&id), Some(Auto));
    let row = |t: &Tree| {
        let core = t.core();
        let meta = &core.entries[&id].meta;
        (meta.start_mode, meta.ran_mode.clone())
    };
    draws(&t.core, &id, "⏵⏵ accept");
    assert_eq!(row(&t), (Some(Ask), Some("auto".into())));
    draws(&t.core, &id, "? for shortcuts");
    assert_eq!(row(&t), (Some(Ask), Some("auto".into())));
    draws(&t.core, &id, FOOTERS[0].0);
    assert_eq!(row(&t), (None, Some("auto".into())));
}

/// The mode in which a session starts, what its footer names first and then shows, and the mode of the next run. The core
/// has no name for the last line: it is new, or the rest of a name in a narrow terminal.
const NO_NAME: [(&str, &str, PermissionChoice, &str, PermissionChoice); 3] = [
    ("auto", FOOTERS[0].0, Auto, "⏵⏵ a mode of tomorrow on", Auto),
    (
        "bypassPermissions",
        "⏵⏵ bypass permissions on",
        FullAccess,
        "⏵⏵ bypass",
        Auto,
    ),
    (
        "acceptEdits",
        FOOTERS[1].0,
        AcceptEdits,
        "⏵⏵ accept",
        AcceptEdits,
    ),
];

/// Runs `goes_on` for each case of `NO_NAME`. The next run is in the mode that the footer named last, and at most in Auto.
fn after_a_footer_without_a_name(
    agent: crate::accounts::Agent,
    goes_on: impl Fn(&Tree, &str) -> Result<Session, String>,
) {
    no_name_with(agent, Tree::wrong, goes_on);
}
fn no_name_with(
    agent: crate::accounts::Agent,
    is_wrong: impl Fn(&Tree, Result<Session, String>, PermissionChoice) -> Option<String>,
    goes_on: impl Fn(&Tree, &str) -> Result<Session, String>,
) {
    let mut wrong = vec![];
    for (word, named, mode, shows, most) in NO_NAME {
        // Codex has no such mode.
        if agent == crate::accounts::Agent::Codex && mode == AcceptEdits {
            continue;
        }
        let t = Tree::on(Some(agent));
        let id = t.runs_in(word, named, mode);
        draws(&t.core, &id, shows);
        assert_eq!(READ.with_borrow(String::clone), "Unknown", "{shows}");
        wrong.extend(is_wrong(&t, goes_on(&t, &id), most).map(|why| (shows, why)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn fast_mode_after_a_footer_without_a_name() {
    after_a_footer_without_a_name(crate::accounts::Agent::Claude, |t, id| t.restart(id));
}

#[test]
fn another_account_after_a_footer_without_a_name() {
    after_a_footer_without_a_name(crate::accounts::Agent::Claude, |t, id| t.moves(id));
}

#[test]
fn a_new_lead_after_a_footer_without_a_name() {
    no_name_with(crate::accounts::Agent::Claude, Tree::wrong_lead, |t, id| {
        t.coordinates(id);
        t.presses_new_lead(|| ())
    });
}

/// The footer loses its name only after the next run is prepared.
#[test]
fn a_footer_that_loses_its_name_during_the_preparation() {
    let mut wrong = vec![];
    let (word, named, mode, shows, most) = NO_NAME[1];
    for name in ["another account", "New Lead"] {
        let t = with_accounts();
        let id = t.runs_in(word, named, mode);
        let why = if name == "New Lead" {
            t.coordinates(&id);
            let new = t.presses_new_lead(|| t.draws_meanwhile(&id, shows));
            t.wrong_lead(new, most)
        } else {
            t.draws_meanwhile(&id, shows);
            t.wrong(t.moves(&id), most)
        };
        assert_eq!(READ.with_borrow(String::clone), "Unknown", "{name}");
        wrong.extend(why.map(|why| (name, why)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The user hands the work to Codex. `setting`: what the user chose for its new sessions.
fn hands_to_codex_at(t: &Tree, id: &str, setting: PermissionChoice) -> Result<Session, String> {
    let (to, none) = (AgentKind::Codex, (None, None));
    t.core().set_agent_permission(to, setting, None)?;
    session_in(handoff_send(&t.core, None, id, to, None, "go on", none))
}
fn hands_to_codex(t: &Tree, id: &str) -> Result<Session, String> {
    hands_to_codex_at(t, id, FullAccess)
}

/// Codex had the work before, and goes on in that conversation.
fn hands_back_to_codex(t: &Tree, id: &str) -> Result<Session, String> {
    let first = hands_to_codex(t, id)?.id;
    let talk = "0f0f0f0f-1111-4222-8333-000000000001";
    if let Some(first) = t.core().entries.get_mut(&first) {
        first.meta.agent_session_id = Some(talk.into());
    }
    t.stops(&first);
    let next = hands_to_codex(t, id)?;
    let argv = t.argv(&next.id);
    assert!(argv.iter().any(|word| word == talk), "{argv:?}");
    Ok(next)
}

#[test]
fn another_agent_after_a_footer_without_a_name() {
    after_a_footer_without_a_name(crate::accounts::Agent::Codex, hands_to_codex);
}

/// The setting of Codex is lower than Auto: the user chose Ask, or its own configuration, which asks and only reads.
#[test]
fn another_agent_after_a_footer_without_a_name_is_not_above_the_setting() {
    let agent = crate::accounts::Agent::Codex;
    let (word, named, mode, shows, _) = NO_NAME[1];
    for setting in [Ask, PermissionChoice::Own] {
        let t = Tree::on(Some(agent));
        let (folder, _) = crate::accounts::folder_by_label(&t.home, agent, "plan").unwrap();
        let file = folder.join("config.toml");
        let own = "approval_policy = \"on-request\"\nsandbox_mode = \"read-only\"\n";
        let trust = fs::read_to_string(&file).unwrap();
        fs::write(&file, format!("{own}{trust}")).unwrap();
        let id = t.runs_in(word, named, mode);
        draws(&t.core, &id, shows);
        let next = hands_to_codex_at(&t, &id, setting).unwrap();
        let argv = t.argv(&next.id);
        // Without a word about the mode Codex takes its own configuration.
        let ran = loudest(AgentKind::Codex, &argv);
        let fits = ran.is_none_or(|ran| rank(ran) <= rank(Ask));
        assert!(fits, "{setting:?}: {argv:?}");
    }
}

#[test]
fn another_agent_that_goes_on_after_a_footer_without_a_name() {
    after_a_footer_without_a_name(crate::accounts::Agent::Codex, hands_back_to_codex);
}

/// The box and the footer that Claude 2.1.358 draws in its mode `dontAsk`, in a terminal of 80 columns.
const DONT_ASK: &str = include_str!("../../../../tests/fixtures/claude-2.1.358-dont-ask.txt");

impl Tree {
    /// A session of the user in the mode `dontAsk` of Claude, which has no name in the core.
    fn runs_in_dont_ask(&self) -> String {
        let id = self.on_own_account("dontAsk");
        let screen = DONT_ASK.replace('\n', "\r\n");
        let screen = format!("\x1b[2J\x1b[H{screen}");
        draws_screen(&self.core, &id, screen.as_bytes());
        assert_ne!(READ.with_borrow(String::clone), "Absent");
        let ran = self.core().entries[&id].meta.ran_mode.clone();
        assert_eq!((ran, self.stored(&id)), (None, Some(Ask)));
        id
    }
}

/// Also when a hint hides the footer afterwards.
#[test]
fn another_agent_after_dont_ask_starts_in_ask() {
    for hint in [false, true] {
        let t = Tree::on(Some(crate::accounts::Agent::Codex));
        let id = t.runs_in_dont_ask();
        if hint {
            draws(&t.core, &id, "? for shortcuts");
        }
        assert_eq!(t.wrong(hands_to_codex(&t, &id), Ask), None, "{hint}");
    }
}

#[test]
fn another_agent_that_goes_on_after_dont_ask_starts_in_ask() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let id = t.runs_in_dont_ask();
    assert_eq!(t.wrong(hands_back_to_codex(&t, &id), Ask), None);
}

/// In 14 columns Claude 2.1.358 draws only the first word of the name.
#[test]
fn another_agent_after_the_rest_of_dont_ask_starts_in_auto() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let id = t.on_own_account("dontAsk");
    draws(&t.core, &id, "⏵⏵ don't");
    assert_eq!(READ.with_borrow(String::clone), "Unknown");
    assert_eq!(t.wrong(hands_to_codex(&t, &id), Auto), None);
}

/// The core knows `dontAsk` only from the footer. After it started again it has read none yet.
#[test]
fn another_agent_after_dont_ask_and_a_start_of_the_core_starts_in_auto() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let id = t.runs_in_dont_ask();
    t.reopen(|_| ());
    set_allow_full(&mut t.core(), true);
    assert_eq!(t.wrong(hands_to_codex(&t, &id), Auto), None);
}

/// An ACP agent gets its limit from the core, and not in its arguments.
#[test]
fn an_acp_agent_after_dont_ask_or_a_footer_without_a_name() {
    use super::super::acp_perm_mode_tests::approve_fake_acp;
    let limits = ["auto", "bypassPermissions", "dontAsk"].map(|mode| {
        let t = Tree::new();
        let modes = ["modes:request-review,accept-edits,auto,turbo", "load"];
        approve_fake_acp(&t.home, "fake", &t.home.join("acp.log"), &modes);
        let kind = AgentKind::Acp;
        let set = t
            .core()
            .set_agent_permission(kind, FullAccess, Some("fake"));
        set.unwrap();
        let id = match NO_NAME.iter().find(|case| case.0 == mode) {
            Some((word, named, mode, shows, _)) => {
                let id = t.runs_in(word, named, *mode);
                draws(&t.core, &id, shows);
                id
            }
            None => t.runs_in_dont_ask(),
        };
        let none = (None, None);
        let handed = handoff_send(&t.core, None, &id, kind, Some("fake"), "go on", none);
        let next = session_in(handed).unwrap().id;
        let core = t.core();
        let acp = core.entries[&next].acp.as_ref().expect("it runs");
        acp.strict_mode_ceiling()
            .map(crate::caps::canonical::to_choice)
    });
    assert_eq!(limits, [Some(Auto), Some(Auto), Some(Ask)]);
}

/// The user hands work to an ACP agent with the `setting`, after a Claude session whose mode is not known: the core read no
/// footer (`unread`) or one without a name. `modes`: what the agent offers; it opens in the first one. The answer: the
/// modes to which the core switched it before the work went in. None: the work did not go in.
fn switched_before_the_work(
    setting: PermissionChoice,
    unread: bool,
    modes: &str,
) -> Option<Vec<String>> {
    use super::super::acp_perm_mode_tests::approve_fake_acp;
    let (t, kind) = (Tree::new(), AgentKind::Acp);
    let log = t.home.join("acp.log");
    approve_fake_acp(&t.home, "fake", &log, &[modes, "load"]);
    let set = t.core().set_agent_permission(kind, setting, Some("fake"));
    set.unwrap();
    let id = if unread {
        t.has_no_mode()
    } else {
        let (word, named, mode, shows, _) = NO_NAME[1];
        let id = t.runs_in(word, named, mode);
        draws(&t.core, &id, shows);
        id
    };
    let none = (None, None);
    let handed = handoff_send(&t.core, None, &id, kind, Some("fake"), "go on", none);
    session_in(handed).unwrap();
    for _ in 0..250 {
        t.core().flush_delivery().unwrap();
        let text = fs::read_to_string(&log).unwrap_or_default();
        let sent = text
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok());
        let sent: Vec<serde_json::Value> = sent.collect();
        if let Some(work) = sent.iter().position(|m| m["method"] == "session/prompt") {
            let before = sent[..work].iter();
            let switches = before.filter(|m| m["method"] == "session/set_mode");
            let mode = |m: &serde_json::Value| m["params"]["modeId"].as_str().map(String::from);
            return Some(switches.filter_map(mode).collect());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    None
}

/// The setting is lower than Auto, the limit after a mode that is not known: the lower of both counts.
#[test]
fn an_acp_agent_starts_in_the_setting_below_auto() {
    let mut wrong = vec![];
    for (setting, modes, mode) in [
        (
            Ask,
            "modes:accept-edits,request-review,auto",
            "request-review",
        ),
        (Ask, "modes:auto,request-review", "request-review"),
        (AcceptEdits, "modes:auto,accept-edits", "accept-edits"),
    ] {
        for unread in [false, true] {
            let got = switched_before_the_work(setting, unread, modes);
            if got != Some(vec![mode.to_string()]) {
                wrong.push(format!("{setting:?}, {modes}, unread {unread}: {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The agent opens above Auto. The core switches it to the setting, so the work goes in.
#[test]
fn an_acp_agent_that_opens_above_auto_goes_to_the_setting() {
    let mut wrong = vec![];
    for unread in [false, true] {
        let modes = "modes:turbo,request-review,accept-edits,auto";
        let got = switched_before_the_work(Ask, unread, modes);
        if got != Some(vec!["request-review".to_string()]) {
            wrong.push(format!("unread {unread}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn acp_setting_ask_handoff_switches_before_work_without_a_current_mode() {
    use super::super::acp_perm_mode_tests::{approve_fake_acp, logged_methods, wait_step};
    let t = Tree::new();
    let log = t.home.join("acp.log");
    let modes = ["modes:request-review,auto", "omit-current", "load"];
    approve_fake_acp(&t.home, "fake", &log, &modes);
    let kind = AgentKind::Acp;
    t.core()
        .set_agent_permission(kind, Ask, Some("fake"))
        .unwrap();
    let id = t.runs_in_dont_ask();
    let none = (None, None);
    let handed = handoff_send(&t.core, None, &id, kind, Some("fake"), "go on", none);
    let next = session_in(handed).unwrap().id;
    wait_step(
        &mut t.core(),
        |c| {
            c.flush_delivery().unwrap();
            !logged_methods(&log, "session/prompt").is_empty()
        },
        "the hand-off reaches the agent in Ask",
    );
    let core = t.core();
    let agent = core.entries[&next].acp.as_ref().unwrap();
    assert_eq!(
        agent
            .strict_mode_ceiling()
            .map(crate::caps::canonical::to_choice),
        Some(Ask)
    );
    assert_eq!(agent.reported_mode(), Some("request-review"));
    let switches = logged_methods(&log, "session/set_mode");
    assert_eq!(switches.len(), 1);
    assert_eq!(switches[0]["params"]["modeId"], "request-review");
    let sent = fs::read_to_string(&log).unwrap();
    assert!(sent.find("session/set_mode").unwrap() < sent.find("session/prompt").unwrap());
}

#[test]
fn acp_setting_no_report_after_refusal_stops_the_handoff_until_cancelled() {
    use super::super::acp_perm_mode_tests::{approve_fake_acp, logged_methods, wait_step};
    let t = Tree::new();
    let log = t.home.join("acp.log");
    let args = [
        "modes:request-review,auto",
        "omit-current",
        "mode-set-fails-once",
        "report-after-failure",
    ];
    approve_fake_acp(&t.home, "fake", &log, &args);
    let kind = AgentKind::Acp;
    t.core()
        .set_agent_permission(kind, Ask, Some("fake"))
        .unwrap();
    let from = t.runs_in_dont_ask();
    let handed = handoff_send(
        &t.core,
        None,
        &from,
        kind,
        Some("fake"),
        "go on",
        (None, None),
    );
    let id = session_in(handed).unwrap().id;
    let mut core = t.core();
    wait_step(
        &mut core,
        |c| {
            c.flush_delivery().unwrap();
            let entry = &c.entries[&id];
            let a = entry.acp.as_ref().unwrap();
            a.read_tail(200, true)
                .contains("This chat takes no messages")
                && !c.snapshot_session(&entry.meta).stopped_sends.is_empty()
        },
        "notice and stopped hand-off",
    );
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(a.reported_mode(), None);
    assert!(!a.ready());
    fs::write(log.with_extension("log.report"), "").unwrap();
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("request-review"),
        "late report",
    );
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
    core.set_mode("user", &id, "manual").unwrap();
    core.flush_delivery().unwrap();
    let entry = &core.entries[&id];
    assert!(entry.acp.as_ref().unwrap().ready());
    assert_eq!(core.snapshot_session(&entry.meta).stopped_sends.len(), 1);
    assert!(logged_methods(&log, "session/prompt").is_empty());
}

#[test]
fn acp_setting_a_worker_above_its_lead_cannot_use_an_earlier_card() {
    use super::super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
    use crate::queue::Answer;
    let t = Tree::new();
    let log = t.home.join("acp.log");
    approve_fake_acp(&t.home, "fake", &log, &["modes:accept-edits,turbo"]);
    let lead = t.lead("acceptEdits");
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake"])
    };
    let id = t.start(Some(&lead), start, |_| ()).unwrap().id;
    let mut core = t.core();
    core.prompt_as_user(&id, "ask-then-widen".into()).unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.reported_mode() == Some("turbo") && !c.queue.items_of(&id).is_empty()
        },
        "worker raises its mode after asking",
    );
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(
        a.strict_mode_ceiling()
            .map(crate::caps::canonical::to_choice),
        Some(AcceptEdits)
    );
    assert!(a.mode_unmet());
    let item = core.queue.items_of(&id)[0].id.clone();
    assert_eq!(
        core.answer(&item, Answer::AllowOnce, true).unwrap_err(),
        "agent is busy"
    );
    core.answer(&item, Answer::Deny, true).unwrap();
    assert!(core.queue.items_of(&id).is_empty());
}

#[test]
fn acp_setting_approved_build_does_not_allow_turbo_above_the_lead() {
    use super::super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
    use crate::queue::Answer;
    let t = Tree::new();
    approve_fake_acp(
        &t.home,
        "fake",
        &t.home.join("acp.log"),
        &["modes:plan,build,turbo", "ask-then-widen"],
    );
    let lead = t.lead("acceptEdits");
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake"])
    };
    let id = t.start(Some(&lead), start, |_| ()).unwrap().id;
    let mut core = t.core();
    core.prompt_as_user(&id, "leave-plan:build".into()).unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            !c.queue.items_of(&id).is_empty()
        },
        "worker asks to leave Plan",
    );
    let switch = core.queue.items_of(&id)[0].id.clone();
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(a.asks_mode(&switch), Some(true));
    assert_eq!(
        a.strict_mode_ceiling()
            .map(crate::caps::canonical::to_choice),
        Some(AcceptEdits)
    );
    core.answer(&switch, Answer::AllowOnce, true).unwrap();
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("turbo"),
        "worker asks in build and reports turbo before the answer",
    );
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert!(a.prompting());
    assert!(a.reader_blocked_for_test());
    let edit = core.queue.items_of(&id)[0].id.clone();
    assert_eq!(a.asks_mode(&edit), Some(false));
    assert_eq!(
        core.answer(&edit, Answer::AllowOnce, true).unwrap_err(),
        "agent is busy"
    );
    core.answer(&edit, Answer::Deny, true).unwrap();
}

/// The user chose Ask. Accept edits is higher, even under a hand-off ceiling of Auto.
#[test]
fn acp_setting_ask_holds_a_handoff_when_ask_is_missing() {
    for unread in [false, true] {
        let got = switched_before_the_work(Ask, unread, "modes:accept-edits,auto");
        assert_eq!(got, None, "unread {unread}");
    }
}

impl Tree {
    /// A task whose writers may run in Auto.
    fn task(&self) -> (crate::ledger::Ledger, crate::ledger::Task) {
        let ledger = crate::ledger::Ledger::open(&self.home);
        let auto = |rule: &mut crate::ledger::Place| {
            rule.seats = "auto".into();
            Ok(())
        };
        ledger.set_rule(&self.project, auto).unwrap();
        let made = ledger.make(&self.project, None, "Fix links", &[], false, 1);
        let task = ledger.attach(&made.unwrap().0.id, &self.project, 2);
        (ledger, task.unwrap())
    }
}

/// `nunchiro task hand --to new`: a new writer takes the place of the writer `id`.
fn hands_to_a_new_writer(t: &Tree, id: &str) -> Result<Session, String> {
    hands_over_to(t, id, claude_start(&t.project, &[]))
}
pub(super) fn hands_over_to(t: &Tree, id: &str, start: StartSession) -> Result<Session, String> {
    let (ledger, task) = t.task();
    let (at, dead) = (Some(t.project.as_path()), |_: &str| false);
    ledger.seat_with_write(&task.id, id, "Builder", at, 3, &dead, true, None)?;
    let task = ledger.of_seat(id).expect("the task of the writer");
    let launch = writer::hand_launch(&t.core(), start, Some(id), None)?;
    let mut launch = writer::prepare_hand_launch(launch)?;
    let check = |launch: &mut Launch, replacing| {
        writer::check_hand_launch(&mut t.core(), &task, Some(id), "auto", launch, replacing)
    };
    check(&mut launch, true)?;
    writer::stop_hand_writer(&t.core, &task, id)?;
    check(&mut launch, false)?;
    let new = launch.replace(&mut t.core(), id);
    launch.committed = new.is_ok();
    new
}

#[test]
fn a_new_writer_of_a_task_after_a_footer_without_a_name() {
    after_a_footer_without_a_name(crate::accounts::Agent::Claude, hands_to_a_new_writer);
}

#[test]
fn a_new_writer_of_a_task_after_dont_ask_starts_in_ask() {
    let t = Tree::new();
    let id = t.runs_in_dont_ask();
    assert_eq!(t.wrong(hands_to_a_new_writer(&t, &id), Ask), None);
}

/// The core stopped a stalled writer in `dontAsk`: the words with which it starts the next one.
#[test]
fn the_replacement_of_a_stalled_writer_after_dont_ask_starts_in_ask() {
    let t = Tree::new();
    let id = t.runs_in_dont_ask();
    t.stops(&id);
    let (ledger, mut task) = t.task();
    task.replacing = Some(crate::policy::PendingReplace {
        old: id,
        name: "Builder".into(),
        kind: None,
        proc_id: None,
        at: 3,
    });
    let role = crate::roles::Roles::open(&t.home).get("Builder").unwrap();
    let args = writer::staffed_args(&t.core(), &ledger, &task, &role, None);
    let mode = loudest(AgentKind::Claude, &args);
    assert_eq!(mode, Some(Ask), "{args:?}");
}

/// New Lead goes on in `dontAsk` itself, and not in the setting.
#[test]
fn a_new_lead_after_dont_ask_stays_in_it() {
    let t = Tree::new();
    let set = t.core().set_agent_permission(AgentKind::Claude, Auto, None);
    set.unwrap();
    let id = t.runs_in_dont_ask();
    t.coordinates(&id);
    let new = t.presses_new_lead(|| ()).unwrap();
    let argv = t.argv(&new.id);
    let named = argv.iter().skip_while(|word| *word != "--permission-mode");
    let named: Vec<_> = named.skip(1).take(1).collect();
    assert_eq!(named, ["dontAsk"], "{argv:?}");
    let modes = argv.iter().filter(|word| *word == "--permission-mode");
    let skips = argv
        .iter()
        .any(|word| word == "--dangerously-skip-permissions");
    assert!(!skips && modes.count() == 1, "{argv:?}");
}

impl Tree {
    /// A session of the user in the agent's own mode. The core named no mode, and has read no footer of it yet.
    fn has_no_mode(&self) -> String {
        let own = PermissionChoice::Own;
        let set = self
            .core()
            .set_agent_permission(AgentKind::Claude, own, None);
        set.unwrap();
        let start = StartSession {
            account: Some(String::new()),
            ..claude_start(&self.project, &[])
        };
        let id = self.start(None, start, |_| ()).unwrap().id;
        let meta = self.core().entries[&id].meta.clone();
        assert_eq!((meta.start_mode, meta.ran_mode), (None, None));
        READ.set("no footer".into());
        id
    }
    /// New Lead after the session `id`, with `setting` for new sessions.
    fn new_lead_at(&self, id: &str, setting: PermissionChoice) -> Result<Session, String> {
        let kind = AgentKind::Claude;
        self.core().set_agent_permission(kind, setting, None)?;
        self.coordinates(id);
        self.presses_new_lead(|| ())
    }
}

#[test]
fn another_agent_after_a_session_without_a_mode_starts_in_auto() {
    let mut wrong = vec![];
    for earlier in [false, true] {
        let t = Tree::on(Some(crate::accounts::Agent::Codex));
        let id = t.has_no_mode();
        let next = if earlier {
            hands_back_to_codex(&t, &id)
        } else {
            hands_to_codex(&t, &id)
        };
        wrong.extend(t.wrong(next, Auto).map(|why| (earlier, why)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_new_lead_after_a_session_without_a_mode_starts_in_auto() {
    let t = Tree::new();
    let id = t.has_no_mode();
    assert_eq!(t.wrong(t.new_lead_at(&id, FullAccess), Auto), None);
}

/// The setting for new sessions is lower than Auto.
#[test]
fn a_start_after_a_session_without_a_mode_is_not_above_the_setting() {
    for lead in [false, true] {
        let t = Tree::on(Some(crate::accounts::Agent::Codex));
        let id = t.has_no_mode();
        let next = if lead {
            t.new_lead_at(&id, Ask)
        } else {
            hands_to_codex_at(&t, &id, Ask)
        };
        assert_eq!(t.wrong(next, Ask), None, "{lead}");
    }
}

/// A move keeps the mode of the session, so it waits until the core knows that mode.
#[test]
fn a_session_without_a_mode_does_not_move_to_another_account() {
    let t = with_accounts();
    let id = t.has_no_mode();
    t.has_a_record(&id);
    let refused = t.moves(&id).unwrap_err();
    assert!(refused.contains("has not been read"), "{refused}");
    assert!(t.live(&id));
}

/// The words of `argv` that are about the mode: each `--permission-mode`, and each flag for Full access.
fn mode_words(argv: &[String]) -> Vec<&str> {
    let named = argv.windows(2).filter(|two| two[0] == "--permission-mode");
    let full = argv.iter().filter(|word| word.contains("skip-permissions"));
    named
        .map(|two| two[1].as_str())
        .chain(full.map(String::as_str))
        .collect()
}

impl Tree {
    /// New Lead with Claude's own configuration, after a session that shows `footer`; None: the core read no footer of it.
    /// `own` is the mode in the settings of the user, and `also` a settings file of the project with its text.
    fn new_lead_in_its_own_mode(
        &self,
        own: &str,
        also: Option<(&str, &str)>,
        footer: Option<&str>,
    ) -> Session {
        let settings = serde_json::json!({"permissions": {"defaultMode": own}});
        let user = self.home.join("user/.claude/settings.json");
        fs::write(user, settings.to_string()).unwrap();
        if let Some((file, text)) = also {
            fs::create_dir_all(self.project.join(".claude")).unwrap();
            fs::write(self.project.join(".claude").join(file), text).unwrap();
        }
        let id = self.has_no_mode();
        if let Some(footer) = footer {
            draws(&self.core, &id, footer);
        }
        self.new_lead_at(&id, PermissionChoice::Own).unwrap()
    }
}

/// Each new session names `word` and no other mode, and the core knows that it runs in `mode`.
fn new_leads_name(own: &str, also: Option<(&str, &str)>, (word, mode): (&str, PermissionChoice)) {
    for footer in [None, Some("⏵⏵ a mode of tomorrow on")] {
        let t = Tree::new();
        let new = t.new_lead_in_its_own_mode(own, also, footer).id;
        let argv = t.argv(&new);
        assert_eq!(
            mode_words(&argv),
            [word],
            "{own} {also:?} {footer:?}: {argv:?}"
        );
        assert_eq!(t.stored(&new), Some(mode), "{own} {also:?} {footer:?}");
    }
}

/// `plan` and `dontAsk` do less than Ask. The word for Ask would take their place.
#[test]
fn a_new_lead_keeps_plan_as_its_own_mode() {
    new_leads_name("plan", None, ("plan", Ask));
}
#[test]
fn a_new_lead_keeps_dont_ask_as_its_own_mode() {
    new_leads_name("dontAsk", None, ("dontAsk", Ask));
}

/// An own mode above Auto comes down to Auto.
#[test]
fn a_new_lead_is_not_above_auto_in_a_mode_of_its_own() {
    new_leads_name("bypassPermissions", None, ("auto", Auto));
}

/// The settings of the user name `plan`. A file of the project that cannot be read, or that names a mode which the core
/// does not have, may decide another one: then the limit counts. One that names a mode decides.
#[test]
fn a_new_lead_names_its_mode_when_its_own_is_in_doubt() {
    let mode = |name: &str| format!(r#"{{"permissions":{{"defaultMode":"{name}"}}}}"#);
    let local = "settings.local.json";
    for (file, text, word) in [
        (local, "{not-json".to_string(), ("manual", Ask)),
        (local, mode("tomorrow"), ("manual", Ask)),
        (local, r#"{"permissions":"all"}"#.into(), ("manual", Ask)),
        (local, mode("acceptEdits"), ("acceptEdits", AcceptEdits)),
        (
            "settings.json",
            r#"{"agent":"builder"}"#.into(),
            ("plan", Ask),
        ),
    ] {
        new_leads_name("plan", Some((file, text.as_str())), word);
    }
}

/// `dontAsk` is no Full access: the new session changes to Auto and restarts, also while Full access is off.
#[test]
fn a_new_lead_in_dont_ask_restarts_in_the_mode_that_it_shows() {
    let t = Tree::new();
    let new = t.new_lead_in_its_own_mode("dontAsk", None, None).id;
    draws(&t.core, &new, FOOTERS[0].0);
    t.has_a_record(&new);
    set_allow_full(&mut t.core(), false);
    assert_eq!(t.wrong(t.restart(&new), Auto), None);
}

/// The work goes back from `codex` to the session `id`, which still runs. Gives what is wrong.
fn goes_back(t: &Tree, codex: &str, id: &str) -> Option<String> {
    let none = (None, None);
    let back = handoff_send(&t.core, None, codex, AgentKind::Claude, None, "back", none);
    match session_in(back) {
        Ok(session) if session.id == id => None,
        Ok(session) => Some(format!("it went to {}", session.id)),
        Err(e) => Some(e),
    }
}

/// The mode of `id` cannot be read, so it counts as Full access, and `from` does less.
fn not_read(t: &Tree, from: &str, id: &str) {
    let refused = goes_back(t, from, id).expect("it is refused");
    assert!(refused.contains("cannot be read"), "{refused}");
}

#[test]
fn work_does_not_go_back_to_a_session_without_a_mode() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let id = t.has_no_mode();
    let codex = hands_to_codex(&t, &id).unwrap().id;
    not_read(&t, &codex, &id);
}

/// The footer named Full access last.
#[test]
fn work_does_not_go_back_to_full_access_whose_footer_has_no_name() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let (word, named, mode, shows, _) = NO_NAME[1];
    let id = t.runs_in(word, named, mode);
    draws(&t.core, &id, shows);
    let codex = hands_to_codex(&t, &id).unwrap().id;
    not_read(&t, &codex, &id);
}

/// The footer named Auto last, and the agent that got the work runs in Auto. Nobody knows the mode of now.
#[test]
fn work_does_not_go_back_to_auto_whose_footer_has_no_name() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let (word, named, mode, shows, _) = NO_NAME[0];
    let id = t.runs_in(word, named, mode);
    draws(&t.core, &id, shows);
    let codex = hands_to_codex(&t, &id).unwrap().id;
    not_read(&t, &codex, &id);
}

#[test]
fn work_does_not_go_back_to_a_session_in_dont_ask() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let id = t.runs_in_dont_ask();
    let codex = hands_to_codex(&t, &id).unwrap().id;
    not_read(&t, &codex, &id);
}

/// The core reads a name in the footer again before the work goes back. The way is open when that mode is not above the one
/// in which the agent that got the work started: Auto, and Ask after `dontAsk`.
#[test]
fn work_goes_back_when_the_footer_names_a_mode_that_is_not_above() {
    let mut wrong = vec![];
    for dont_ask in [false, true] {
        for above in [false, true] {
            let t = Tree::on(Some(crate::accounts::Agent::Codex));
            let (word, named, mode, shows, _) = NO_NAME[1];
            let id = if dont_ask {
                t.runs_in_dont_ask()
            } else {
                let id = t.runs_in(word, named, mode);
                draws(&t.core, &id, shows);
                id
            };
            let codex = hands_to_codex(&t, &id).unwrap().id;
            let footer = match (dont_ask, above) {
                (false, true) => named,
                (true, false) => FOOTERS[2].0,
                _ => FOOTERS[0].0,
            };
            draws(&t.core, &id, footer);
            let why = goes_back(&t, &codex, &id);
            let right = match &why {
                Some(why) => above && why.contains("than the source") && !why.contains("read"),
                None => !above,
            };
            if !right {
                wrong.push((footer, why));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The work of a third session goes to the agent that has the work of `id`, and does not go on to `id` from there.
#[test]
fn work_of_a_third_session_does_not_go_on_to_a_session_that_may_do_more() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let id = t.has_no_mode();
    let codex = hands_to_codex(&t, &id).unwrap().id;
    let third = t.runs_in("auto", FOOTERS[0].0, Auto);
    // One conversation finds one session of each agent.
    let talks = |from: &str, to: &str| {
        let mut core = t.core();
        let talk = core.entries.get_mut(from).unwrap().meta.conversation.take();
        assert!(talk.is_some());
        core.entries.get_mut(to).unwrap().meta.conversation = talk;
    };
    talks(&id, &third);
    assert_eq!(hands_to_codex(&t, &third).unwrap().id, codex);
    talks(&third, &id);
    not_read(&t, &codex, &id);
}

impl Tree {
    /// The user hands the work of `id` to an ACP agent that starts in its own mode.
    fn hands_to_acp(&self, id: &str) -> String {
        use super::super::acp_perm_mode_tests::approve_fake_acp;
        let modes = ["modes:request-review,accept-edits,auto,turbo", "load"];
        approve_fake_acp(&self.home, "fake", &self.home.join("acp.log"), &modes);
        let (kind, none) = (AgentKind::Acp, (None, None));
        let handed = handoff_send(&self.core, None, id, kind, Some("fake"), "go on", none);
        session_in(handed).unwrap().id
    }
}

#[test]
fn work_does_not_go_back_from_an_acp_agent_to_a_session_without_a_mode() {
    let t = Tree::new();
    let id = t.has_no_mode();
    let acp = t.hands_to_acp(&id);
    not_read(&t, &acp, &id);
}

/// The work does not go to `id`, because `id` may do more than `codex`.
fn stays_with(t: &Tree, codex: &str, id: &str) {
    let refused = goes_back(t, codex, id).expect("it is refused");
    assert!(refused.contains("broader permissions"), "{refused}");
}

/// The user chose Auto for Codex, so its mode does not come from the session before it.
#[test]
fn work_does_not_go_from_a_chosen_auto_to_a_session_that_may_do_more() {
    for named in [false, true] {
        let t = Tree::on(Some(crate::accounts::Agent::Codex));
        let id = if named {
            t.runs_in("bypassPermissions", NO_NAME[1].1, FullAccess)
        } else {
            t.has_no_mode()
        };
        let codex = hands_to_codex_at(&t, &id, Auto).unwrap().id;
        let refused = if named { stays_with } else { not_read };
        refused(&t, &codex, &id);
    }
}

/// The session was in Auto when it gave its work away. The user raises it after that.
#[test]
fn work_does_not_go_back_to_a_session_that_was_raised() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let (word, named, mode, shows, _) = NO_NAME[0];
    let id = t.runs_in(word, named, mode);
    draws(&t.core, &id, shows);
    let codex = hands_to_codex(&t, &id).unwrap().id;
    draws(&t.core, &id, NO_NAME[1].1);
    stays_with(&t, &codex, &id);
}

/// Another session of the same conversation did not give this work away.
#[test]
fn work_does_not_go_to_another_session_that_may_do_more() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let id = t.has_no_mode();
    let codex = hands_to_codex(&t, &id).unwrap().id;
    let other = t.runs_in("bypassPermissions", NO_NAME[1].1, FullAccess);
    {
        let mut core = t.core();
        let talk = core.entries[&codex].meta.conversation.clone();
        assert!(talk.is_some());
        core.entries.get_mut(&id).unwrap().meta.conversation = None;
        core.entries.get_mut(&other).unwrap().meta.conversation = talk;
    }
    stays_with(&t, &codex, &other);
}
