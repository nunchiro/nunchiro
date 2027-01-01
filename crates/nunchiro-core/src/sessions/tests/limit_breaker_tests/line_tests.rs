//! The runs of one session, and of its lead, stay one line: what limits a start when a run ends, goes away or gives its
//! role to another session.
use super::super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
use super::*;
use crate::api::PermissionChoice::AcceptEdits;
use crate::team::{Opener, Team, open_seat};
mod new_lead_tests;

const EDITS: [&str; 2] = ["--permission-mode", "acceptEdits"];

impl Tree {
    /// A running ACP session of the user in accept edits; it can load its conversation again.
    fn acp_lead(&self) -> String {
        let modes = ["modes:request-review,accept-edits,auto,turbo,build", "load"];
        approve_fake_acp(&self.home, "fake", &self.home.join("acp.log"), &modes);
        let start = StartSession {
            kind: AgentKind::Acp,
            ..claude_start(&self.project, &["fake"])
        };
        let id = self.start(None, start, |_| ()).unwrap().id;
        let meta = |c: &mut Sessions| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready());
        wait_step(&mut self.core(), meta, "the ACP lead");
        self.core().entries.get_mut(&id).unwrap().meta.ran_mode = Some("accept-edits".into());
        self.reports(&id, "accept-edits");
        id
    }
    /// The ACP agent changes its own mode. Its report waits until the core reads it.
    fn tells(&self, id: &str, mode: &str) {
        let mut core = self.core();
        let text = format!("spoof-mode:{mode}");
        core.send("user", id, text, vec![], true).unwrap();
        core.deliver().unwrap();
    }
    fn reports(&self, id: &str, mode: &str) {
        self.tells(id, mode);
        let read = |c: &mut Sessions| {
            let acp = c.entries[id].acp.as_ref().unwrap();
            acp.ready() && acp.reported_mode() == Some(mode)
        };
        wait_step(&mut self.core(), read, mode);
    }
    pub(super) fn mate(&self, name: &str) -> String {
        let mate = serde_json::json!({
            "id": "", "name": name, "job": "Helps.", "kind": "claude", "project": self.project,
        });
        let mate = serde_json::from_value(mate).unwrap();
        let all = Team::open(&self.home).save(None, mate).unwrap();
        all.into_iter().find(|m| m.name == name).unwrap().id
    }
    fn opens(&self, by: &str, mate: &str) -> Session {
        self.coordinates(by);
        let caller = self.caller(by);
        let opened = open_seat(&self.core, mate, None, None, Opener::Lead(&caller));
        opened.unwrap().session
    }
    fn fresh(&self, mate: &str, parent: Option<String>) -> String {
        let opened = open_seat(&self.core, mate, None, None, Opener::Fresh(parent, None));
        opened.unwrap().session.id
    }
    fn claude_runs_in_auto(&self) {
        self.core()
            .set_agent_permission(AgentKind::Claude, Auto, None)
            .unwrap();
    }
    /// The user closes the ended run `id`; Undo can still bring it back. How its conversation is continued then.
    fn closes(&self, id: &str) -> StartSession {
        let again = self.again(id, &AUTO);
        self.end(id);
        self.core().close(id, true, true).unwrap();
        let core = self.core();
        let held = core.close_hold.closing.as_ref().unwrap();
        assert_eq!(held.entry.meta.id, id);
        again
    }
}

/// The lead goes down itself, and its report is still unread when the user starts its worker again.
#[test]
fn an_unread_report_of_the_lead_counts_for_a_restart() {
    let t = Tree::new();
    let lead = t.acp_lead();
    let worker = t.child(&lead, &EDITS).unwrap().id;
    t.shows(&worker, Some("accept edits"));
    t.tells(&lead, "request-review");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    t.limited(t.restart(&worker), Some(&worker), Ask);
}

/// The user resumes the conversation of a worker while its close can still be undone.
#[test]
fn a_worker_that_is_closing_stays_under_its_lead() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&lead, Some("manual"));
    let again = t.closes(&worker);
    let next = t.start(None, again, |_| ()).unwrap();
    t.at_most(&next.id, Ask);
    assert_eq!(next.parent, Some(lead));
}

/// The time for Undo ends and the lead goes down while the next run is prepared.
#[test]
fn a_worker_whose_row_goes_during_the_preparation_stays_under_its_lead() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let again = t.closes(&worker);
    let between = |t: &Tree| {
        t.core().finish_close(u64::MAX);
        assert!(!t.core().entries.contains_key(&worker));
        t.shows(&lead, Some("manual"));
    };
    let next = t.start(None, again, between).unwrap();
    t.at_most(&next.id, Ask);
    assert_eq!(next.parent, Some(lead));
}

/// A teammate's seat ends, and its next conversation goes down. A worker that the old seat started has ended before.
#[test]
fn an_ended_worker_is_under_the_next_seat_of_its_lead() {
    let t = Tree::new();
    t.claude_runs_in_auto();
    let mate = t.mate("Helper");
    let seat = t.fresh(&mate, None);
    let worker = t.worker(&seat, "auto");
    t.end(&worker);
    t.end(&seat);
    let next = t.fresh(&mate, None);
    t.exactly(&t.resume(&worker, &AUTO).unwrap().id, Auto);
    let worker = t
        .core()
        .entries
        .values()
        .map(|e| &e.meta)
        .find(|m| m.resumed_from == [worker.clone()])
        .unwrap()
        .id
        .clone();
    t.shows(&next, Some("manual"));
    t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
}

/// A role that went through many sessions: the first of them is found as well as the last.
#[test]
fn a_lead_is_found_after_any_number_of_runs() {
    let t = Tree::new();
    let first = t.lead("auto");
    let worker = t.worker(&first, "auto");
    t.end(&worker);
    t.end(&first);
    let mut last = first;
    for n in 0..70 {
        let id = format!("run-{n}");
        let row = AgentKind::Claude;
        let mut row = crate::sessions::tests_seed_meta(&id, row, &t.project, false, false, None);
        row.start_mode = Some(if n == 69 { Ask } else { Auto });
        t.core().insert_test_entry(row);
        t.takes_over(&last, &id);
        last = id;
    }
    t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
}

/// A name that the core does not know is no proof of a mode, also while the last known one is still stored.
#[test]
fn an_acp_lead_in_an_unknown_mode_counts_as_ask() {
    let t = Tree::new();
    let lead = t.acp_lead();
    let worker = t.child(&lead, &EDITS).unwrap().id;
    t.at_most(&worker, AcceptEdits);
    t.reports(&lead, "build");
    t.limited(t.child(&lead, &EDITS), None, Ask);
    t.at_most(&t.resume(&worker, &EDITS).unwrap().id, Ask);
}

/// The last mode of an ACP lead still counts when the lead has ended, also after the core started again.
#[test]
fn the_last_mode_of_an_ended_acp_lead_counts() {
    let t = Tree::new();
    let lead = t.acp_lead();
    let worker = t.child(&lead, &EDITS).unwrap().id;
    t.reports(&lead, "request-review");
    t.end(&lead);
    let next = t.resume(&worker, &EDITS).unwrap().id;
    t.at_most(&next, Ask);
    t.reopen(|_| ());
    let again = t.start(None, t.again(&next, &EDITS), |_| ()).unwrap();
    t.at_most(&again.id, Ask);
}

/// Two ACP agents use the same id for a conversation: a resume continues the run of its own agent.
#[test]
fn an_acp_resume_takes_nothing_from_another_agent() {
    let t = Tree::new();
    let own = t.acp_lead();
    let known = |c: &mut Sessions| c.entries[&own].meta.agent_session_id.is_some();
    wait_step(&mut t.core(), known, "the conversation");
    t.end(&own);
    let lead = t.lead("manual");
    {
        let mut core = t.core();
        let mut other = core.entries[&own].meta.clone();
        (other.id, other.parent) = ("a-first-row".into(), Some(lead.clone()));
        other.acp_agent = Some("other".into());
        other.lineage = Default::default();
        core.insert_test_entry(other);
    }
    let next = t.start(None, t.again(&own, &[]), |_| ()).unwrap();
    assert_eq!(next.parent, None);
    let core = t.core();
    assert!(!core.started_by(&core.entries[&next.id].meta, &lead));
    let held = core.entries[&next.id].acp.as_ref().unwrap();
    assert_eq!(held.strict_mode_ceiling(), None);
}

/// The user's own Shell tab coordinates and is gone when the teammate that it opened gets a new conversation.
#[test]
fn a_teammate_that_the_users_shell_opened_stays_free() {
    let t = Tree::new();
    t.claude_runs_in_auto();
    let mate = t.mate("Helper");
    let shell = cat_as(&mut t.core(), &t.project, AgentKind::Shell);
    let first = t.opens(&shell, &mate);
    assert_eq!(first.parent.as_ref(), Some(&shell));
    t.end(&shell);
    t.core().entries.remove(&shell);
    t.end(&first.id);
    let next = t.fresh(&mate, first.parent.clone());
    t.exactly(&next, Auto);
    assert_eq!(t.core().entries[&next].meta.parent, Some(shell));
}

/// The user continues a worker's conversation with another folder as its project.
#[test]
fn a_worker_resumed_in_another_folder_stays_under_its_lead() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.end(&worker);
    t.shows(&lead, Some("manual"));
    let project = t.home.join("other");
    fs::create_dir_all(&project).unwrap();
    let again = StartSession {
        project,
        ..t.again(&worker, &AUTO)
    };
    t.at_most(&t.start(None, again, |_| ()).unwrap().id, Ask);
}

/// A session takes the role of a running lead. The workers of that lead have ended, one can still be brought back.
#[test]
fn ended_workers_follow_the_role_of_their_lead() {
    let t = Tree::new();
    let [old, new] = [(); 2].map(|()| t.lead("auto"));
    let ended = t.worker(&old, "auto");
    t.end(&ended);
    let closing = t.worker(&old, "auto");
    let closing = t.closes(&closing);
    t.takes_over(&old, &new);
    t.end(&old);
    t.core().entries.remove(&old);
    let ended = t.resume(&ended, &AUTO).unwrap().id;
    t.exactly(&ended, Auto);
    t.exactly(&t.start(None, closing, |_| ()).unwrap().id, Auto);
    t.shows(&new, Some("manual"));
    t.at_most(&t.resume(&ended, &AUTO).unwrap().id, Ask);
}

/// A lead gets its own worker as its parent: the lead above both still counts.
#[test]
fn the_lead_above_two_that_lead_each_other_counts() {
    let t = Tree::new();
    let top = t.lead("auto");
    let first = t.worker(&top, "auto");
    let second = t.worker(&first, "auto");
    t.core().set_core_parent(&first, &second);
    t.end(&second);
    let second = t.resume(&second, &AUTO).unwrap().id;
    t.exactly(&second, Auto);
    t.shows(&second, Some("auto"));
    t.shows(&top, Some("manual"));
    for id in [&first, &second] {
        t.at_most(&t.resume(id, &AUTO).unwrap().id, Ask);
    }
}

/// The user resumes a lead, so its first row is gone, and hands its worker to another agent: nothing was lowered.
#[test]
fn a_hand_off_reads_the_mode_of_a_resumed_lead() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let auto = |rule: &mut crate::ledger::Place| {
        rule.seats = "auto".into();
        Ok(())
    };
    let ledger = crate::ledger::Ledger::open(&t.home);
    ledger.set_rule(&t.project, auto).unwrap();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let next = t.resume(&lead, &AUTO).unwrap().id;
    assert!(!t.core().entries.contains_key(&lead));
    for id in [&next, &worker] {
        t.shows(id, Some("auto"));
    }
    t.core().entries.get_mut(&worker).unwrap().observer.mode = Some(Auto);
    let hand = |from: &str| {
        let none = (None, None);
        let handed = handoff_send(&t.core, None, from, AgentKind::Codex, None, "go on", none);
        session_in(handed).unwrap().id
    };
    t.exactly(&hand(&worker), Auto);
}

// What the gate is told.

/// A Home worker of a lead with every right is resumed from the window while Home runs with shell; the lead goes down.
#[test]
fn the_hook_of_a_home_seat_goes_down_with_its_lead() {
    let t = Tree::new();
    let home = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&home).unwrap();
    let key = crate::home_lock::MODE_KEY.to_string();
    let shell = serde_json::json!("full-access-shell");
    t.core().settings.features.insert(key, shell);
    let lead = t.lead("bypassPermissions");
    let start = claude_start(&home, &[]);
    let worker = t.start(Some(&lead), start, |_| ()).unwrap().id;
    t.end(&worker);
    let again = StartSession {
        project: home,
        ..t.again(&worker, &[])
    };
    let down = |t: &Tree| t.shows(&lead, Some("accept edits"));
    let next = t.start(None, again, down).unwrap();
    assert_eq!(next.home_mode.as_deref(), Some("accept-edits"));
    t.exactly(&next.id, AcceptEdits);
}

/// The words of a Home seat, its recorded arguments too, for both agents.
#[test]
fn a_home_seat_keeps_no_word_above_the_limit() {
    let t = Tree::new();
    let full = [
        (AgentKind::Claude, vec!["--dangerously-skip-permissions"]),
        (
            AgentKind::Codex,
            vec!["-a", "never", "-s", "danger-full-access"],
        ),
    ];
    for (kind, words) in full {
        let words: Vec<String> = words.into_iter().map(String::from).collect();
        let mut launch = t.core().launch(claude_start(&t.project, &[]));
        (launch.start.kind, launch.home_lock) = (kind, true);
        (launch.permission, launch.approved_args) = (words.clone(), words.clone());
        let to = launch.words(&words, Ask);
        let all = [to.permission, to.approved_args, to.args].concat();
        assert_eq!(loudest(kind, &all), Some(Ask), "{all:?}");
    }
}

/// A row from before the update has no mode that its agent reported, only the last one that was written down.
#[test]
fn an_old_row_of_an_acp_lead_counts_as_ask() {
    let t = Tree::new();
    let lead = t.acp_lead();
    let worker = t.child(&lead, &EDITS).unwrap().id;
    t.end(&lead);
    t.shows(&lead, Some("auto"));
    t.at_most(&t.resume(&worker, &EDITS).unwrap().id, Ask);
}

/// The lead was resumed, so its first row is gone. A start that still names the first id is under the lead of today.
#[test]
fn a_start_by_an_older_id_of_the_lead_is_under_that_lead() {
    let t = Tree::new();
    let first = t.lead("auto");
    let lead = t.resume(&first, &AUTO).unwrap().id;
    assert!(!t.core().entries.contains_key(&first));
    let launch = |id: &str| {
        let start = claude_start(&t.project, &AUTO);
        let launch = t.core().launch_as(Some(&t.caller(id)), start, false);
        launch.unwrap().prepare().unwrap()
    };
    let worker = launch(&first);
    let nobody = launch("gone");
    t.shows(&lead, Some("manual"));
    for launch in [worker, nobody] {
        let (words, cap, _) = launch.settled(&t.core(), &launch.start.args);
        assert_eq!(cap, Ask);
        let all = [words.permission, words.args].concat();
        assert_eq!(loudest(AgentKind::Claude, &all), Some(Ask), "{all:?}");
    }
}

/// Two leads ran one conversation, each in its own folder, and both rows are here: the lower lead counts.
#[test]
fn a_conversation_of_two_leads_is_under_the_lower_one() {
    for id in ["0-second", "zz-second"] {
        let t = Tree::new();
        let [high, low] = ["auto", "manual"].map(|mode| t.lead(mode));
        let worker = t.worker(&high, "auto");
        t.end(&worker);
        {
            let mut core = t.core();
            let mut row = core.entries[&worker].meta.clone();
            (row.id, row.parent) = (id.into(), Some(low.clone()));
            (row.project, row.lineage) = (t.home.join("other"), Default::default());
            core.insert_test_entry(row);
        }
        let next = t.start(None, t.again(&worker, &AUTO), |_| ()).unwrap();
        t.at_most(&next.id, Ask);
        let core = t.core();
        assert_eq!(core.entries[&next.id].meta.lineage.under, Some(low), "{id}");
    }
}

/// Another lead resumes the conversation of a worker, and the lead of that worker goes down meanwhile.
#[test]
fn a_worker_that_another_lead_resumes_stays_under_its_first_lead() {
    let t = Tree::new();
    let [first, other] = [(); 2].map(|()| t.lead("auto"));
    let worker = t.worker(&first, "auto");
    t.end(&worker);
    let down = |t: &Tree| t.shows(&first, Some("manual"));
    let next = t.start(Some(&other), t.again(&worker, &AUTO), down);
    t.at_most(&next.unwrap().id, Ask);
}

/// The first lead is lower already. What takes the place of the resumed worker later is still under it.
#[test]
fn a_worker_follows_the_lowest_of_its_leads() {
    let t = Tree::new();
    let [first, other] = ["auto", "bypassPermissions"].map(|mode| t.lead(mode));
    let worker = t.worker(&first, "auto");
    t.end(&worker);
    t.shows(&first, Some("manual"));
    let next = t
        .start(Some(&other), t.again(&worker, &[]), |_| ())
        .unwrap();
    t.at_most(&next.id, Ask);
    assert_eq!(next.parent.as_ref(), Some(&other));
    assert_eq!(next.lineage.under.as_ref(), Some(&first));
    let mut later = t.core().launch(claude_start(&t.project, &AUTO));
    later.follow(&t.core(), &next.id);
    let (words, cap, links) = later.settled(&t.core(), &later.start.args);
    assert_eq!((cap, links.1.under), (Ask, Some(first)));
    let all = [words.permission, words.args].concat();
    assert_eq!(loudest(AgentKind::Claude, &all), Some(Ask), "{all:?}");
    t.at_most(&t.resume(&next.id, &AUTO).unwrap().id, Ask);
}

/// A writer asks for a review of its task, and the review reports to the coordinator. Both are in Auto: the row follows
/// the writer that asked.
#[test]
fn a_review_follows_the_writer_that_asked_when_the_modes_are_equal() {
    let t = Tree::new();
    let coordinator = t.lead("auto");
    let writer = t.worker(&coordinator, "auto");
    let launch = {
        let (caller, start) = (t.caller(&writer), claude_start(&t.project, &AUTO));
        t.core().launch_as_review(Some(&caller), start, false)
    };
    let mut launch = launch.unwrap().prepare().unwrap();
    let review = {
        let mut core = t.core();
        launch.name(&core, Some(&coordinator));
        core.start_with_parent(&launch, Some(&coordinator)).unwrap()
    };
    launch.committed = true;
    t.at_most(&review.id, Auto);
    assert_eq!(review.parent.as_ref(), Some(&coordinator));
    assert_eq!(review.lineage.under.as_ref(), Some(&writer));
    t.shows(&writer, Some("manual"));
    t.at_most(&t.resume(&review.id, &AUTO).unwrap().id, Ask);
}

/// What the gate needs from files is read before it: files that change or hang later do not count there.
#[test]
fn the_gate_reads_no_file() {
    let t = Tree::new();
    let own = PermissionChoice::Own;
    let config = t.home.join("user/.claude/settings.json");
    let says = |mode: &str| {
        let text = serde_json::json!({"permissions": {"defaultMode": mode}});
        fs::write(&config, text.to_string()).unwrap();
    };
    for kind in [AgentKind::Claude, AgentKind::Codex] {
        t.core().set_agent_permission(kind, own, None).unwrap();
        let lead = t.lead("bypassPermissions");
        says("acceptEdits");
        let start = StartSession {
            kind,
            ..claude_start(&t.project, &[])
        };
        let between = |t: &Tree| {
            t.shows(&lead, Some("auto"));
            says("auto");
            let read = || panic!("the gate read Codex's configuration");
            crate::codex_sandbox::IN_READ.set(Some(Box::new(read)));
        };
        let started = t.start(Some(&lead), start, between).unwrap();
        crate::codex_sandbox::IN_READ.set(None);
        t.at_most(&started.id, AcceptEdits);
    }
}

// What stays as it is.

/// Mode words beside an ACP agent's name are refused, and a Home seat takes none.
#[test]
fn an_acp_agent_and_a_home_seat_take_no_mode_words() {
    let t = Tree::new();
    let lead = t.lead("manual");
    approve_fake_acp(&t.home, "fake", &t.home.join("acp.log"), &["load"]);
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake", "--mode", "turbo"])
    };
    assert!(t.start(Some(&lead), start.clone(), |_| ()).is_err());
    let refused = t.start(None, start, |_| ()).unwrap_err();
    assert!(refused.contains("takes its agent name only"), "{refused}");
    let home = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&home).unwrap();
    let refused = t
        .start(None, claude_start(&home, &AUTO), |_| ())
        .unwrap_err();
    assert!(
        refused.contains("a Home seat runs with the mode"),
        "{refused}"
    );
}

/// A Shell tab that an agent opened passes the limit of its lead on, also when that lead has no row any more.
#[test]
fn the_shell_of_an_agent_is_not_the_users_shell() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let shell = cat_as(&mut t.core(), &t.project, AgentKind::Shell);
    t.core().set_core_parent(&shell, &lead);
    t.exactly(&t.worker(&shell, "auto"), Auto);
    t.end(&lead);
    t.core().entries.remove(&lead);
    t.limited(t.child(&shell, &AUTO), None, Ask);
}
