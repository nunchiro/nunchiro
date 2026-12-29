//! A session goes on in a new run. The mode in which it runs when that run starts is the limit, also when the user changed
//! it a moment before.
use super::super::super::exit_proof::DURING_CLOSE_HANDLE_STOP;
use super::*;
use crate::api::PermissionChoice::AcceptEdits;
use crate::team::turnover::{How, run};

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
        FooterMode::Unknown => assert_eq!(row.0, Some(Ask), "it was read"),
        FooterMode::Absent => {}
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
        let talk = self.core().entries[&id].meta.agent_session_id.clone();
        let own = crate::accounts::config_home(AgentKind::Claude, None).unwrap();
        assert!(own.starts_with(&self.home), "a folder of this test");
        let records = own.join("projects/p");
        fs::create_dir_all(&records).unwrap();
        fs::write(records.join(format!("{}.jsonl", talk.unwrap())), "{}\n").unwrap();
        id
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
    fn moves(&self, id: &str) -> Result<Session, String> {
        assert_eq!(self.core().entries[id].meta.account, None);
        let moved = failover::serve(&self.core, None, id, Some("plan".into()), None);
        session_in(moved)
    }
    /// The user presses New Lead. `between` runs after the first answer and before the new session is made.
    fn presses_new_lead(&self, between: impl FnOnce()) -> Result<Session, String> {
        let now = std::time::Duration::ZERO;
        assert!(run(&self.core, &self.project, How::Now, now)?.is_none());
        between();
        let new = run(&self.core, &self.project, How::Anyway, now)?;
        Ok(new.ok_or("no new Lead")?.session)
    }
    fn restarts_running(&self, id: &str) -> Result<Session, String> {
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
