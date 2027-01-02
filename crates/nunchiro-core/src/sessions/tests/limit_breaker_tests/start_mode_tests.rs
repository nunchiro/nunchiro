//! A resume that the user of another Mac sends: at most the Access of the link, the permission stored here, and the mode
//! that the conversation ran in.
use super::super::acp_perm_mode_tests::approve_fake_acp;
use super::*;
use crate::api::PermissionChoice::{AcceptEdits, Own};
use crate::api::{CanonicalMode, MachineReq, SessionReq, SessionState, StartMode};
use crate::machines::MachineAccess;

const TALK: &str = "0f0f0f0f-1111-4222-8333-444444444444";
const LINKS: [(MachineAccess, PermissionChoice); 4] = [
    (MachineAccess::ApprovalRequired, Ask),
    (MachineAccess::AutoAcceptEdits, AcceptEdits),
    (MachineAccess::Auto, Auto),
    (MachineAccess::FullAccess, FullAccess),
];
const MODES: [Option<PermissionChoice>; 5] = [
    None,
    Some(Ask),
    Some(AcceptEdits),
    Some(Auto),
    Some(FullAccess),
];

fn lowest(modes: [PermissionChoice; 3]) -> PermissionChoice {
    modes.into_iter().min_by_key(|mode| rank(*mode)).unwrap()
}

impl Tree {
    /// An ended run `id` of the conversation `TALK`, which ran in `mode`.
    fn ran(&self, id: &str, kind: AgentKind, mode: Option<PermissionChoice>, at: Option<u64>) {
        let mut row = crate::sessions::tests_seed_meta(id, kind, &self.project, false, false, None);
        row.agent_session_id = Some(TALK.into());
        row.acp_agent = (kind == AgentKind::Acp).then(|| "fake".into());
        (row.start_mode, row.ran_mode, row.started_at) = (mode, None, at);
        let mut core = self.core();
        core.insert_test_entry(row);
        core.entries.get_mut(id).unwrap().meta.state = SessionState::Exited;
    }
    fn was(&self, id: &str, mode: Option<PermissionChoice>) {
        let mut core = self.core();
        let meta = &mut core.entries.get_mut(id).unwrap().meta;
        (meta.start_mode, meta.ran_mode) = (mode, None);
    }
    fn stores(&self, kind: AgentKind, choice: PermissionChoice) {
        let agent = (kind == AgentKind::Acp).then_some("fake");
        let stored = self.core().set_agent_permission(kind, choice, agent);
        stored.unwrap();
    }
    fn talk(&self, kind: AgentKind) -> StartSession {
        let args: &[&str] = if kind == AgentKind::Acp {
            &["fake"]
        } else {
            &[]
        };
        StartSession {
            kind,
            resume: Some(TALK.into()),
            ..claude_start(&self.project, args)
        }
    }
    /// The start of the user of another Mac, prepared.
    fn far(&self, access: MachineAccess, start: StartSession) -> Launch {
        let launch = self.core().launch(start).owner_terminal();
        launch.on_machine(Some(access)).prepare().unwrap()
    }
    /// The mode of `launch` if it started now: the one in its words, else its limit. Claude reads only the words.
    fn mode(&self, launch: &Launch) -> PermissionChoice {
        let (words, cap, _) = launch.settled(&self.core(), &launch.start.args);
        let kind = launch.start.kind;
        if kind != AgentKind::Acp {
            let all = [words.permission, words.approved_args, words.args].concat();
            let ran = loudest(kind, &all);
            assert!(
                ran.is_none_or(|ran| rank(ran) <= rank(cap)),
                "{cap:?}: {all:?}"
            );
            assert!(ran.is_some() || cap == FullAccess, "{cap:?}: no words");
            if kind == AgentKind::Claude {
                return ran.unwrap_or(cap);
            }
        }
        cap
    }
    /// The limit that stays with `launch`.
    fn cap(&self, launch: &Launch) -> PermissionChoice {
        launch.settled(&self.core(), &launch.start.args).1
    }
    /// `start` comes over the socket as another Mac wraps it for its user.
    pub(super) fn sent(&self, access: MachineAccess, start: StartSession, anyway: bool) -> Session {
        let mut request = crate::api::Request::Session(SessionReq::Start {
            session: start,
            folder: None,
            env: Default::default(),
            receipt: None,
        });
        if anyway {
            let start = Box::new(request);
            request = SessionReq::StartAnyway { start }.into();
        }
        let start = Box::new(request);
        let start = Box::new(MachineReq::MachineStart { access, start }.into());
        let request = MachineReq::Admit {
            cap: Some(9),
            start,
        }
        .into();
        let sent = crate::server::dispatch_destination_start_for_test;
        session_in(sent(&self.core, &self.home, "", request)).unwrap()
    }
}

fn with_acp() -> Tree {
    let t = Tree::new();
    let modes = ["modes:request-review,accept-edits,auto,turbo,build", "load"];
    approve_fake_acp(&t.home, "fake", &t.home.join("acp.log"), &modes);
    t
}

fn handoff_giver() -> (Tree, Vec<crate::ledger::Task>) {
    use AgentKind::{Acp, Claude, Codex};
    let t = with_acp();
    t.stores(Claude, FullAccess);
    t.stores(Codex, FullAccess);
    t.core()
        .set_agent_permission(Acp, Own, Some("antigravity"))
        .unwrap();
    let ledger = crate::ledger::Ledger::open(&t.home);
    ledger
        .set_rule(&t.project, |p| {
            p.seats = "auto".into();
            Ok(())
        })
        .unwrap();
    let (task, _) = ledger
        .make(&t.project, None, "Build", &[], false, 1)
        .unwrap();
    let task = ledger.attach(&task.id, &t.project, 2).unwrap();
    ledger
        .seat_with_write(
            &task.id,
            "giver",
            "Builder",
            Some(&t.project),
            3,
            &|_| false,
            true,
            None,
        )
        .unwrap();
    (t, ledger.list().unwrap())
}

fn handoff_words(
    core: &Sessions,
    ready: &Launch,
    expected: PermissionChoice,
) -> Result<(), String> {
    use AgentKind::{Acp, Claude, Codex};
    let to = ready.start.kind;
    let words = ready.settled(core, &ready.start.args).0;
    let args = [words.permission, words.approved_args, words.args].concat();
    let mode = words.ran_mode.as_deref();
    let name = match (to, expected) {
        (Acp, FullAccess) => None, // the target agent's own setting
        (Acp, _) => crate::agent_permission::acp_mode_name(expected),
        (Claude, Ask) => Some("manual"),
        (Claude, FullAccess) => Some("bypass permissions"),
        (Codex, Ask) => Some("ask"),
        (Codex, FullAccess) => Some("full-access"),
        _ => Some("auto"),
    };
    let words_ok = if to == Acp {
        args == ["fake"]
            && ready.strict_acp_mode_ceiling
                == crate::caps::canonical::from_choice(expected).filter(|_| expected != FullAccess)
    } else {
        loudest(to, &args) == Some(expected)
    };
    if words_ok && mode == name {
        Ok(())
    } else {
        Err(format!("{args:?} {mode:?}"))
    }
}

#[test]
fn user_handoff_keeps_a_full_access_project_lead_without_a_footer() {
    use crate::sessions::handoff::{
        handoff_authority, handoff_launch_from_meta, source_permission_ceiling,
    };
    use AgentKind::{Claude, Codex};
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    t.stores(Claude, FullAccess);
    t.stores(Codex, FullAccess);
    let id = t
        .start(None, claude_start(&t.project, &[]), |_| ())
        .unwrap()
        .id;
    t.argv(&id);
    let user_mode = || {
        let core = t.core();
        let start = StartSession {
            kind: Codex,
            ..claude_start(&t.project, &[])
        };
        let launch =
            handoff_launch_from_meta(&core, start, &core.entries[&id].meta, true, &[], true)
                .unwrap();
        handoff_authority(&core, &[], &id, &launch)
            .unwrap()
            .permission_ceiling
    };
    assert_eq!(user_mode(), Auto);
    t.coordinates(&id);
    assert_eq!(user_mode(), FullAccess);
    // Staffing by an agent still uses the ordinary ceiling.
    assert_eq!(
        source_permission_ceiling(&t.core(), &[], &id).unwrap(),
        Auto
    );
    t.core().entries.get_mut(&id).unwrap().observer.mode = Some(Ask);
    assert_eq!(user_mode(), Ask);
    t.core().entries.get_mut(&id).unwrap().observer.mode = None;
    let new = session_in(handoff_send(
        &t.core,
        None,
        &id,
        Codex,
        None,
        "go on",
        (None, None),
    ))
    .unwrap();
    assert_eq!(loudest(Codex, &t.argv(&new.id)), Some(FullAccess));
    set_allow_full(&mut t.core(), false);
    assert_eq!(user_mode(), Auto);
}

#[test]
fn handoff_keeps_the_asking_mode_typed_at_start() {
    use crate::sessions::handoff::source_permission_ceiling;
    use AgentKind::{Claude, Codex};
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    t.stores(Claude, FullAccess);
    t.stores(Codex, FullAccess);
    let mut modes = vec![];
    for (kind, args) in [
        (Claude, &["--permission-mode", "manual"][..]),
        (Claude, &["--permission-mode", "plan"]),
        (Codex, &["-a", "on-request", "-s", "workspace-write"]),
        (Codex, &["-a", "untrusted"]),
    ] {
        let start = StartSession {
            kind,
            ..claude_start(&t.project, args)
        };
        let id = t.start(None, start, |_| ()).unwrap().id;
        let mode = || source_permission_ceiling(&t.core(), &[], &id).unwrap();
        let live = mode();
        t.end(&id);
        modes.push((live, mode()));
    }
    assert_eq!(modes, [(Ask, Ask); 4]);
}

#[test]
fn handoff_keeps_manual_after_project_answers_are_turned_off() {
    use super::super::acp_perm_mode_tests::wait_step;
    use crate::sessions::handoff::source_permission_ceiling;
    let t = with_acp();
    t.stores(AgentKind::Acp, Own);
    t.core().permission_answers(&t.project, true).unwrap();
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake"])
    };
    let id = t.start(None, start, |_| ()).unwrap().id;
    let mode = || source_permission_ceiling(&t.core(), &[], &id).unwrap();
    wait_step(
        &mut t.core(),
        |c| c.entries[&id].observer.mode == Some(Auto),
        "answers active",
    );
    assert_eq!(mode(), Auto);
    t.core().permission_answers(&t.project, false).unwrap();
    wait_step(
        &mut t.core(),
        |c| c.entries[&id].observer.mode == Some(Ask),
        "answers off",
    );
    let live = mode();
    t.end(&id);
    let ended = mode();
    t.reopen(|_| ());
    assert_eq!([live, ended, mode()], [Ask; 3]);
}

#[test]
fn handoff_from_ended_acp_uses_the_last_effective_mode() {
    use super::super::acp_perm_mode_tests::wait_step;
    use AgentKind::{Acp, Claude, Codex};
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    approve_fake_acp(
        &t.home,
        "fake",
        &t.home.join("acp.log"),
        &["modes:request-review,accept-edits,auto,turbo", "load"],
    );
    t.stores(Claude, FullAccess);
    t.stores(Codex, FullAccess);
    t.stores(Acp, Own);
    t.core().permission_answers(&t.project, true).unwrap();
    let start = StartSession {
        kind: Acp,
        ..claude_start(&t.project, &["fake"])
    };
    let id = t.start(None, start, |_| ()).unwrap().id;
    wait_step(
        &mut t.core(),
        |core| {
            let e = &core.entries[&id];
            e.acp
                .as_ref()
                .is_some_and(|a| a.ready() && a.reported_mode() == Some("request-review"))
                && e.observer.mode == Some(Auto)
        },
        "project answers active",
    );
    crate::team::mark_outside(&t.home, &id, crate::team::Source::Web).unwrap();
    t.core().refresh().unwrap();
    assert_eq!(t.core().entries[&id].observer.mode, Some(Ask));
    t.end(&id);
    let row = crate::store::load(&t.home)
        .unwrap()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap();
    assert_eq!(
        (row.start_mode, row.ran_mode, row.next_mode),
        (Some(Ask), None, Some(Auto))
    );
    let modes = [Codex, Claude].map(|kind| {
        let new = session_in(handoff_send(
            &t.core,
            None,
            &id,
            kind,
            None,
            "go on",
            (None, None),
        ))
        .unwrap();
        loudest(kind, &t.argv(&new.id))
    });
    assert_eq!(modes, [Some(Ask); 2]);
}

fn check_running_target(core: &mut Sessions, project: &Path) {
    use crate::sessions::handoff::{check_existing_authority, source_strict_ceiling};
    let target =
        crate::sessions::tests_seed_meta("target", AgentKind::Claude, project, false, false, None);
    core.insert_test_entry(target);
    for mode in [Ask, Auto] {
        core.entries.get_mut("target").unwrap().observer.mode = Some(mode);
        let allowed = check_existing_authority(core, &[], "giver", "target").is_ok();
        assert_eq!(allowed, mode == Ask);
    }
    let strict = source_strict_ceiling(core, &[], "giver", true).unwrap();
    assert_eq!(strict, Some(CanonicalMode::Manual));
}

#[test]
fn handoff_new_session_uses_the_givers_mode() {
    use crate::sessions::handoff::{
        handoff_authority, handoff_launch_from_meta, prepare_hand_launch, same_start,
    };
    use AgentKind::{Acp, Claude, Codex};
    let (t, tasks) = handoff_giver();
    let mut failures = vec![];
    // The window projects the live report onto a copy. The stored ACP row has no permission_mode.
    for (kind, start, ran, report, ended, want) in [
        (Acp, Some(Ask), None, Some(Ask), false, Ask),
        (Acp, Some(Ask), None, Some(Auto), false, Auto),
        (Acp, Some(Ask), None, None, false, Auto),
        (Claude, None, None, None, false, Auto),
        (Claude, None, None, Some(Ask), false, Ask),
        (Codex, Some(Ask), Some("ask"), None, false, Ask),
        (Codex, Some(Ask), Some("own"), None, false, Ask),
        (
            Claude,
            None,
            Some("bypass permissions"),
            Some(FullAccess),
            false,
            FullAccess,
        ),
        (
            Codex,
            Some(FullAccess),
            Some("full-access"),
            None,
            false,
            FullAccess,
        ),
        (Codex, None, Some("full-access"), None, false, FullAccess),
        (Acp, Some(Ask), None, Some(FullAccess), false, FullAccess),
        (Acp, Some(Ask), Some("manual"), Some(Auto), false, Ask),
        (Acp, Some(Ask), Some("auto"), Some(Ask), false, Ask),
        (Acp, Some(Ask), None, None, true, Auto),
        // Ended while its answers were held back: the saved continuation mode is above its last one.
        (Acp, Some(Ask), Some("auto"), None, true, Ask),
        (Codex, Some(Own), None, None, true, Auto),
        (Claude, None, None, None, true, Auto),
    ] {
        for all in [&[][..], &tasks[..]] {
            for to in [Claude, Codex, Acp] {
                let mut row =
                    crate::sessions::tests_seed_meta("giver", kind, &t.project, false, false, None);
                row.acp_agent = (kind == Acp).then(|| "antigravity".into());
                row.start_mode = start;
                row.ran_mode = ran.map(String::from);
                if ended {
                    row.state = SessionState::Exited;
                    row.next_mode = (kind == Acp).then_some(Auto);
                }
                let mut core = t.core();
                core.insert_test_entry(row);
                core.entries.get_mut("giver").unwrap().observer.mode = report;
                if !ended && report.is_none() && want == Auto && all.is_empty() && to == Claude {
                    check_running_target(&mut core, &t.project);
                }
                let build = |core: &Sessions| {
                    let start = StartSession {
                        resume: None,
                        ..t.talk(to)
                    };
                    let giver = &core.entries["giver"].meta;
                    let launch =
                        handoff_launch_from_meta(core, start, giver, true, all, true).unwrap();
                    let auth = handoff_authority(core, all, "giver", &launch).unwrap();
                    (launch, auth)
                };
                let (launch, then) = build(&core);
                drop(core);
                let ready = prepare_hand_launch(launch).unwrap();
                let mut core = t.core();
                let expected = if all.is_empty() {
                    want
                } else {
                    crate::caps::meet(want, Auto)
                };
                let words = handoff_words(&core, &ready, expected);
                let mut changed = true;
                if kind == Acp && !ended && expected != Ask {
                    core.entries.get_mut("giver").unwrap().observer.mode = Some(Ask);
                    let (now, auth) = build(&core);
                    changed = auth.permission_ceiling == Ask
                        && !same_start(&ready.start, &then, &now.start, &auth);
                }
                if words.is_err() || !changed || then.permission_ceiling != expected {
                    failures.push(format!("{kind:?} {ran:?} {report:?} ended={ended} seats={} -> {to:?}: want {expected:?}, words={words:?} cap={:?} changed={changed}", all.len(), then.permission_ceiling));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} rows failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The own setting of the agent is no limit. Over a link with Full access the core names no mode then, and the agent
/// decides.
fn by_link(
    link: PermissionChoice,
    stored: PermissionChoice,
    old: PermissionChoice,
) -> PermissionChoice {
    match (stored, link) {
        (Own, FullAccess) => FullAccess,
        (Own, _) => lowest([link, FullAccess, old]),
        _ => lowest([link, stored, old]),
    }
}

/// Each agent, each Access of the link, each stored permission and each old mode.
#[test]
fn a_resume_over_a_link_takes_the_lowest_of_three() {
    for kind in RULED {
        let t = with_acp();
        t.ran("old", kind, None, Some(1));
        for stored in [Ask, AcceptEdits, Auto, FullAccess, Own] {
            if kind == AgentKind::Codex && stored == AcceptEdits {
                continue; // Codex has no such setting
            }
            t.stores(kind, stored);
            for (access, link) in LINKS {
                let launch = t.far(access, t.talk(kind));
                for old in MODES {
                    t.was("old", old);
                    let want = by_link(link, stored, old.unwrap_or(Auto));
                    let case = format!("{kind:?}, {link:?}, {stored:?}, {old:?}");
                    assert_eq!(t.mode(&launch), want, "{case}");
                }
            }
        }
    }
}

/// The whole way from the socket to the process and the row, also when the user presses Start anyway.
#[test]
fn a_resume_of_the_user_over_a_link_starts_in_the_old_mode() {
    for anyway in [false, true] {
        for (access, link) in LINKS {
            let t = Tree::new();
            let old = t.lead("manual");
            t.end(&old);
            let next = t.sent(access, t.again(&old, &[]), anyway);
            t.exactly(&next.id, Ask);
            let old = t.lead("auto");
            t.end(&old);
            let next = t.sent(access, t.again(&old, &[]), anyway);
            t.exactly(&next.id, lowest([link, Auto, Auto]));
        }
    }
}

/// No row of the conversation is here: Auto, still the lowest of three.
#[test]
fn a_conversation_without_a_row_counts_as_auto() {
    for kind in RULED {
        let t = with_acp();
        for stored in [Ask, AcceptEdits, Auto, FullAccess, Own] {
            if kind == AgentKind::Codex && stored == AcceptEdits {
                continue; // Codex has no such setting
            }
            t.stores(kind, stored);
            for (access, link) in LINKS {
                let launch = t.far(access, t.talk(kind));
                let want = by_link(link, stored, Auto);
                assert_eq!(t.mode(&launch), want, "{kind:?}, {link:?}, {stored:?}");
            }
        }
    }
}

/// A row whose mode has no name that this version knows is as good as none.
#[test]
fn a_row_with_a_mode_that_cannot_be_read_counts_as_auto() {
    for kind in RULED {
        let t = Tree::new();
        t.ran("old", kind, None, Some(1));
        let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
        for word in ["own", "something new", ""] {
            let mut core = t.core();
            core.entries.get_mut("old").unwrap().meta.ran_mode = Some(word.into());
            drop(core);
            assert_eq!(t.mode(&launch), Auto, "{kind:?}, {word:?}");
        }
    }
}

/// A session went on to another conversation (/clear) and changed its mode there. The mode of the one that it left is
/// not known, and it is not the new one. A lower one still counts.
#[test]
fn a_conversation_that_its_session_left_does_not_take_the_later_mode() {
    for kind in RULED {
        let t = Tree::new();
        t.ran("old", kind, None, Some(1));
        let mut core = t.core();
        let row = &mut core.entries.get_mut("old").unwrap().meta;
        row.agent_session_id = Some("1e1e1e1e-1111-4222-8333-444444444444".into());
        row.prior_agent_session_ids = vec![TALK.into()];
        drop(core);
        let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
        for state in [SessionState::Exited, SessionState::Running] {
            t.core().entries.get_mut("old").unwrap().meta.state = state;
            for (now, want) in [(FullAccess, Auto), (Auto, Auto), (Ask, Ask)] {
                t.was("old", Some(now));
                assert_eq!(t.mode(&launch), want, "{kind:?}, {state:?}, {now:?}");
            }
        }
    }
}

/// A closed session comes back at most in Auto. So an old Closed row does not lift a later run in Ask whose row is gone.
/// A row that only ended keeps its mode: the user still sees it.
#[test]
fn a_closed_session_comes_back_at_most_in_auto() {
    for kind in RULED {
        let t = with_acp();
        t.stores(kind, FullAccess);
        t.ran("old", kind, Some(FullAccess), Some(1));
        let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
        assert_eq!(t.mode(&launch), FullAccess, "{kind:?}, ended");
        t.core().entries.get_mut("old").unwrap().meta.state = SessionState::Closed;
        t.ran("later", kind, Some(Ask), Some(2));
        assert_eq!(t.mode(&launch), Ask, "{kind:?}, the later run");
        t.core().entries.remove("later");
        for old in MODES {
            t.was("old", old);
            let want = lowest([FullAccess, Auto, old.unwrap_or(Auto)]);
            assert_eq!(t.mode(&launch), want, "{kind:?}, {old:?}");
        }
    }
}

/// Claude's own settings can switch Auto off. A lost mode then starts as a known Auto does: Claude asks.
#[test]
fn a_lost_mode_asks_where_claude_has_auto_switched_off() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let settings = t.home.join("user/.claude/settings.json");
    fs::write(settings, r#"{"disableAutoMode":"disable"}"#).unwrap();
    let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
    assert_eq!(t.mode(&launch), Ask, "lost");
    t.ran("old", kind, Some(Auto), Some(1));
    assert_eq!(t.mode(&launch), Ask, "known");
}

/// Three Macs resume one conversation whose mode is lost, each at most at its own link. What one of them starts is a
/// known mode for the others.
#[test]
fn three_macs_resume_a_conversation_with_a_lost_mode() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let macs = [
        (MachineAccess::ApprovalRequired, Ask),
        (MachineAccess::Auto, Auto),
        (MachineAccess::FullAccess, Auto),
    ];
    let macs = macs.map(|(access, want)| (t.far(access, t.talk(kind)), want));
    for (launch, want) in &macs {
        assert_eq!(t.mode(launch), *want);
    }
    t.ran("first", kind, Some(Ask), Some(1));
    for (launch, _) in &macs {
        assert_eq!(t.mode(launch), Ask);
    }
}

/// The last run counts, all runs when their order is not known, and each live run before any ended one.
#[test]
fn the_run_that_counts_is_the_last_one_or_the_lowest_live_one() {
    let kind = AgentKind::Claude;
    // A mode that is lost counts as Auto among the others.
    let (full, auto, ask) = (Some(FullAccess), Some(Auto), Some(Ask));
    let cases = [
        ([(full, Some(1)), (ask, Some(2))], Ask),
        ([(ask, Some(1)), (full, Some(2))], FullAccess),
        ([(full, Some(2)), (auto, Some(2))], Auto),
        ([(full, Some(2)), (auto, None)], Auto),
        ([(full, Some(1)), (None, Some(2))], Auto),
        ([(ask, Some(1)), (None, Some(2))], Auto),
        ([(None, Some(1)), (full, Some(2))], FullAccess),
        ([(None, Some(2)), (full, Some(2))], Auto),
        ([(None, Some(2)), (ask, Some(2))], Ask),
        ([(None, None), (ask, Some(2))], Ask),
        ([(None, None), (None, None)], Auto),
    ];
    for (runs, want) in cases {
        for order in [[0, 1], [1, 0]] {
            let t = Tree::new();
            for (id, at) in ["a", "b"].into_iter().zip(order) {
                t.ran(id, kind, runs[at].0, runs[at].1);
            }
            let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
            assert_eq!(t.mode(&launch), want, "{runs:?}");
        }
    }
    let t = Tree::new();
    for (id, mode, at) in [("a", FullAccess, 1), ("b", Auto, 2), ("c", Ask, 3)] {
        t.ran(id, kind, Some(mode), Some(at));
    }
    let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
    for id in ["a", "b"] {
        t.core().entries.get_mut(id).unwrap().meta.state = SessionState::Running;
    }
    assert_eq!(t.mode(&launch), Auto);
    t.was("b", None);
    assert_eq!(t.mode(&launch), Auto, "one live mode is lost");
    t.was("a", Some(Ask));
    assert_eq!(t.mode(&launch), Ask, "the other live run is lower");
}

/// The user lowers the stored permission, or the old run goes down, while the start is prepared.
#[test]
fn what_goes_down_during_the_preparation_still_counts() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    t.ran("old", kind, Some(FullAccess), Some(1));
    let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
    assert_eq!(t.mode(&launch), FullAccess);
    t.stores(kind, Auto);
    assert_eq!(t.mode(&launch), Auto);
    t.was("old", Some(Ask));
    assert_eq!(t.mode(&launch), Ask);
}

/// Beside an ended session in Ask, a new session, a Shell and a start of an agent of another Mac get no limit from it. A
/// resume of the user here has tests of its own.
#[test]
fn no_other_start_is_lowered() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    t.ran("old", kind, Some(Ask), Some(1));
    let link = MachineAccess::FullAccess;
    let new = t.far(link, claude_start(&t.project, &[]));
    let mut shell = t.far(link, claude_start(&t.project, &[]));
    (shell.start.kind, shell.start.resume) = (AgentKind::Shell, Some(TALK.into()));
    let agent = t.core().launch(t.talk(kind)).on_machine(Some(link));
    let agent = agent.prepare().unwrap();
    for (launch, what) in [(new, "new"), (shell, "shell"), (agent, "agent")] {
        let cap = launch.settled(&t.core(), &launch.start.args).1;
        assert_eq!(cap, FullAccess, "{what}");
    }
}

/// A Home session starts from another Mac only with Full access.
#[test]
fn a_home_session_is_refused_on_a_capped_link() {
    let t = with_acp();
    let folder = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&folder).unwrap();
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        for (access, _) in &LINKS[..3] {
            let start = StartSession {
                project: folder.clone(),
                ..t.talk(kind)
            };
            let launch = t.core().launch(start).owner_terminal();
            let refused = launch.on_machine(Some(*access)).prepare().err();
            let refused = refused.expect("refused");
            assert!(refused.contains("Home sessions start only"), "{refused}");
        }
    }
}

// The user of this Mac.

impl Tree {
    /// The start of the user here, prepared: in the window, else in a terminal.
    fn near(&self, window: bool, start: StartSession) -> Launch {
        let launch = self.core().launch(start);
        let launch = if window {
            launch.owner_start()
        } else {
            launch.owner_terminal()
        };
        launch.prepare().unwrap()
    }
}

/// The setting is Full access. The old mode counts, also of a session that was closed, and a lost one is Auto.
#[test]
fn a_resume_of_the_user_here_is_at_most_in_the_old_mode() {
    for kind in RULED {
        let t = with_acp();
        t.stores(kind, FullAccess);
        t.ran("old", kind, None, Some(1));
        let launch = t.near(true, t.talk(kind));
        for state in [
            SessionState::Exited,
            SessionState::Resumable,
            SessionState::Closed,
        ] {
            t.core().entries.get_mut("old").unwrap().meta.state = state;
            for old in MODES {
                t.was("old", old);
                let want = old.unwrap_or(Auto);
                assert_eq!(t.mode(&launch), want, "{kind:?}, {state:?}, {old:?}");
            }
        }
    }
}

/// The old mode is higher than the setting: the setting counts.
#[test]
fn a_resume_of_the_user_here_does_not_pass_the_setting() {
    for kind in RULED {
        let t = Tree::new();
        t.ran("old", kind, Some(FullAccess), Some(1));
        for stored in [Ask, Auto, FullAccess] {
            t.stores(kind, stored);
            let launch = t.near(true, t.talk(kind));
            let (words, _, _) = launch.settled(&t.core(), &launch.start.args);
            let all = [words.permission, words.approved_args, words.args].concat();
            assert_eq!(loudest(kind, &all), Some(stored), "{kind:?}, {all:?}");
        }
    }
}

/// A conversation from outside has no row here.
#[test]
fn a_conversation_that_is_not_known_here_starts_at_most_in_auto() {
    for kind in RULED {
        let t = with_acp();
        t.stores(kind, FullAccess);
        let launch = t.near(true, t.talk(kind));
        assert_eq!(t.mode(&launch), Auto, "{kind:?}");
    }
}

/// The first start of a session has no old mode, also beside an ended session in Ask.
#[test]
fn a_first_start_of_the_user_here_is_not_lowered() {
    for kind in RULED {
        let t = with_acp();
        t.stores(kind, FullAccess);
        t.ran("old", kind, Some(Ask), Some(1));
        for window in [true, false] {
            let start = StartSession {
                resume: None,
                ..t.talk(kind)
            };
            let launch = t.near(window, start);
            assert_eq!(t.mode(&launch), FullAccess, "{kind:?}, {window}");
        }
    }
}

/// The same command from inside a session: the limits of that session hold, so an agent raises no mode this way.
#[test]
fn a_mode_that_an_agent_names_with_a_resume_stays_below_its_own() {
    let t = Tree::new();
    let own = t.lead("auto");
    t.end(&own);
    let asks = t.lead("manual");
    for (mode, args) in [
        (Some(CanonicalMode::Auto), vec![]),
        (Some(CanonicalMode::FullAccess), vec![]),
        (None, vec!["--permission-mode", "auto"]),
        (None, vec!["--dangerously-skip-permissions"]),
    ] {
        let start = StartSession {
            permission_mode: mode.map(Into::into),
            ..t.again(&own, &args)
        };
        let started = t.start(Some(&asks), start, |_| ());
        let case = format!("{mode:?}, {args:?}");
        match started {
            Ok(session) => {
                t.at_most(&session.id, Ask);
                t.end(&session.id);
            }
            Err(e) => assert!(
                e.contains("caps_escalation_denied") || e.contains("operation not granted"),
                "{case}: {e}"
            ),
        }
    }
}

/// A session left the conversation (/clear) and runs on in another one. A later run of the conversation asked and ended:
/// that one is the last run, and the session that left is no live run of it.
#[test]
fn a_live_session_that_left_the_conversation_does_not_hide_its_last_run() {
    for kind in RULED {
        let t = Tree::new();
        t.stores(kind, FullAccess);
        t.ran("left", kind, Some(FullAccess), Some(1));
        t.ran("last", kind, Some(Ask), Some(2));
        {
            let mut core = t.core();
            let row = &mut core.entries.get_mut("left").unwrap().meta;
            row.agent_session_id = Some("1e1e1e1e-1111-4222-8333-444444444444".into());
            row.prior_agent_session_ids = vec![TALK.into()];
        }
        let here = t.near(true, t.talk(kind));
        let far = t.far(MachineAccess::FullAccess, t.talk(kind));
        t.core().entries.get_mut("left").unwrap().meta.state = SessionState::Running;
        assert_eq!(t.mode(&here), Ask, "{kind:?}, here");
        assert_eq!(t.mode(&far), Ask, "{kind:?}, over a link");
    }
}

// The setting, and what the user chooses after the start.

/// Claude goes on in the mode that its footer showed last. Not when the setting is lower now.
#[test]
fn the_mode_that_a_session_showed_last_does_not_pass_the_setting() {
    for (kind, footers) in [
        (AgentKind::Claude, ["auto", "bypass permissions"]),
        (AgentKind::Codex, ["auto", "full-access"]),
    ] {
        if !RULED.contains(&kind) {
            continue;
        }
        for footer in footers {
            for stored in [Ask, Auto] {
                let t = Tree::new();
                t.ran("old", kind, None, Some(1));
                t.shows("old", Some(footer));
                t.stores(kind, stored);
                let launch = t.near(true, t.talk(kind));
                let (words, _, _) = launch.settled(&t.core(), &launch.start.args);
                let all = [words.permission, words.approved_args, words.args].concat();
                let case = format!("{kind:?}, {footer}, {all:?}");
                assert_eq!(loudest(kind, &all), Some(stored), "{case}");
            }
        }
    }
}

/// The user raises a resumed session, and it ends. The next resume starts in the mode that the user chose.
#[test]
fn a_mode_that_the_user_chooses_after_a_resume_is_the_next_old_mode() {
    for kind in RULED {
        let t = Tree::new();
        t.stores(kind, FullAccess);
        t.ran("old", kind, Some(Ask), Some(1));
        // A start that goes on for a run takes over its record in the queue.
        t.core().queue.register("old", kind, 1).unwrap();
        let next = t.start(None, t.talk(kind), |_| ()).unwrap().id;
        t.exactly(&next, Ask);
        t.shows(&next, Some("auto"));
        t.core()
            .entries
            .get_mut(&next)
            .unwrap()
            .meta
            .agent_session_id = Some(TALK.into());
        t.end(&next);
        let last = t.start(None, t.talk(kind), |_| ()).unwrap().id;
        t.exactly(&last, Auto);
    }
}

/// The start is in Ask, and Full access stays in the cycle of Claude when the setting has it there, as in a first start.
#[test]
fn a_resumed_claude_keeps_full_access_in_its_cycle() {
    let skip = crate::agent_permission::ALLOW_SKIP.to_string();
    let kind = AgentKind::Claude;
    for (stored, kept) in [(FullAccess, true), (Ask, false)] {
        for old in [Some(Ask), None] {
            let t = Tree::new();
            t.stores(kind, stored);
            t.ran("old", kind, old, Some(1));
            let launch = t.near(true, t.talk(kind));
            let (words, _, _) = launch.settled(&t.core(), &launch.start.args);
            let case = format!("{stored:?}, {old:?}, {:?}", words.permission);
            assert_eq!(words.permission.contains(&skip), kept, "{case}");
        }
    }
    // Under a lead it is not there.
    let t = Tree::new();
    t.stores(kind, FullAccess);
    let lead = t.lead("manual");
    let worker = t.worker(&lead, "manual");
    let next = t.resume(&worker, &[]).unwrap().id;
    assert!(!t.argv(&next).contains(&skip));
}

// A mode that the user names with a resume.

impl Tree {
    /// The highest mode in the words of `launch` if it started now.
    fn says(&self, launch: &Launch) -> Option<PermissionChoice> {
        let words = launch.settled(&self.core(), &launch.start.args).0;
        let all = [words.permission, words.approved_args, words.args].concat();
        loudest(launch.start.kind, &all)
    }
    /// The user starts the ended session `id` again without its conversation, with the arguments that it had.
    fn card_start(&self, id: &str, args: &[&str]) -> Launch {
        let kind = self.core().entries[id].meta.kind;
        let start = StartSession {
            kind,
            ..claude_start(&self.project, args)
        };
        let mut launch = self.core().launch(start).owner_start();
        launch.again(&self.core(), id, true);
        launch.prepare().unwrap()
    }
}
/// The setting is the own mode of Claude, so the core names none. The arguments that the session had name one, and that
/// one stays.
#[test]
fn a_lower_mode_in_the_recorded_arguments_stays_beside_an_own_setting() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let settings = t.home.join("user/.claude/settings.json");
    fs::write(settings, r#"{"permissions":{"defaultMode":"auto"}}"#).unwrap();
    t.stores(kind, Own);
    t.ran("old", kind, Some(Auto), Some(1));
    let launch = t.card_start("old", &[]);
    assert_eq!(t.says(&launch), None, "Claude decides");
    let launch = t.card_start("old", &["--permission-mode", "acceptEdits"]);
    assert_eq!(t.says(&launch), Some(AcceptEdits));
}

/// The command that the user approved has a value that reads like a word of the agent. The first start is as before.
#[test]
fn the_value_of_an_option_does_not_lower_a_first_start() {
    let t = Tree::new();
    t.stores(AgentKind::Claude, FullAccess);
    let mut launch = t.near(true, claude_start(&t.project, &[]));
    for args in [
        &["--append-system-prompt", "attach"][..],
        &["--append-system-prompt", "--continue"],
        &["--add-dir", "attach"],
        &["--mcp-config", "a", "attach"],
        &["--file", "attach"],
        &["-d", "attach"],
        &["-n", "attach"],
        &["-n", "--continue"],
        &["-ncore"],
        &[" --continue"],
        &["fix it", "attach"],
        &["-p", "--", "--continue"],
        &["-p", "--", "attach"],
        &["--dangerously-skip-permissions", "--", "attach"],
    ] {
        launch.approved_args = args.iter().map(|a| a.to_string()).collect();
        assert_eq!(t.cap(&launch), FullAccess, "{args:?}");
    }
}

impl Tree {
    /// All words of `launch` if it started now.
    fn words(&self, launch: &Launch) -> Vec<String> {
        let words = launch.settled(&self.core(), &launch.start.args).0;
        [words.permission, words.approved_args, words.args].concat()
    }
    /// Whether Claude has Full access in its mode cycle then.
    fn cycles(&self, launch: &Launch) -> bool {
        let skips = [
            "--allow-dangerously-skip-permissions",
            "--dangerously-skip-permissions",
        ];
        let words = self.words(launch);
        words.iter().any(|word| skips.contains(&word.as_str()))
    }
}

/// The user resumes the Lead itself. Its mode is the limit that stays, so Full access is not in the cycle, as before. When
/// the footer showed the mode, the resume starts in it, and nothing is above it.
#[test]
fn a_resumed_lead_does_not_get_full_access_in_its_cycle() {
    let kind = AgentKind::Claude;
    for mode in [Ask, Auto] {
        let t = Tree::new();
        t.stores(kind, FullAccess);
        t.ran("old", kind, Some(mode), Some(1));
        let launch = t.near(true, t.talk(kind));
        t.core().grants.led = Some("old".into());
        assert_eq!(t.says(&launch), Some(mode));
        assert!(!t.cycles(&launch), "{mode:?}: {:?}", t.words(&launch));
    }
    let t = Tree::new();
    t.stores(kind, FullAccess);
    t.ran("old", kind, None, Some(1));
    t.shows("old", Some("manual"));
    let launch = t.near(true, t.talk(kind));
    t.core().grants.led = Some("old".into());
    assert_eq!(t.says(&launch), Some(Ask));
    assert!(t.cycles(&launch), "{:?}", t.words(&launch));
}

/// The core keeps Full access in the cycle of a lowered start where it was before, and over no link below Full access.
#[test]
fn only_the_core_keeps_full_access_in_the_cycle() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    t.ran("old", kind, Some(Ask), Some(1));
    for stored in [AcceptEdits, Auto, FullAccess] {
        t.stores(kind, stored);
        let launch = t.near(true, t.talk(kind));
        assert_eq!(t.says(&launch), Some(Ask), "{stored:?}");
        assert!(t.cycles(&launch), "{stored:?}");
        let launch = t.far(MachineAccess::AutoAcceptEdits, t.talk(kind));
        assert!(!t.cycles(&launch), "{stored:?}, over a link");
    }
}

/// A Home session that starts again for another Mac: there its old mode counts, not only its own setting.
#[test]
fn a_home_session_that_starts_again_over_a_link_keeps_its_old_mode() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let folder = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&folder).unwrap();
    let key = crate::home_lock::MODE_KEY.to_string();
    let set = serde_json::json!("accept-edits");
    t.core().settings.features.insert(key, set);
    t.ran("old", kind, Some(Ask), Some(1));
    {
        let mut core = t.core();
        let row = &mut core.entries.get_mut("old").unwrap().meta;
        (row.project, row.cwd) = (folder.clone(), folder.clone());
        row.home_lock = true;
    }
    for (far, want) in [(true, Ask), (false, AcceptEdits)] {
        let mut launch = t.core().launch(claude_start(&folder, &[]));
        launch = match far {
            true => launch.owner_terminal(),
            false => launch.owner_start(),
        };
        launch = launch.on_machine(far.then_some(MachineAccess::FullAccess));
        launch.again(&t.core(), "old", true);
        let launch = launch.prepare().unwrap();
        assert_eq!(t.says(&launch), Some(want), "{far}");
    }
}

/// The user hands the work back from a session in Auto to a Claude session that ended in Ask, or in a mode that is not
/// known.
#[test]
fn a_session_that_gets_the_work_back_starts_at_most_in_its_old_mode() {
    let kind = AgentKind::Claude;
    for (stored, known, want) in [
        (FullAccess, true, Ask),
        (FullAccess, false, Auto),
        (Own, true, Ask),
        (Own, false, Auto),
    ] {
        let t = Tree::new();
        let old = t.lead("manual");
        for event in ["UserPromptSubmit", "Stop"] {
            let hook = SessionReq::Hook {
                id: old.clone(),
                event: event.into(),
                payload: serde_json::json!({}),
            };
            t.core().handle(hook.into()).unwrap();
        }
        t.stops(&old);
        if !known {
            t.was(&old, None);
        }
        t.stores(kind, stored);
        let from = cat_as(&mut t.core(), &t.project, AgentKind::Codex);
        t.shows(&from, Some("auto"));
        for id in [&old, &from] {
            let mut core = t.core();
            core.entries.get_mut(id).unwrap().meta.conversation = Some("work".into());
        }
        let target = t.core().handoff_target(&from, kind, None, (None, None));
        let (_, Err(launch)) = target.unwrap() else {
            panic!("the old session does not run");
        };
        assert!(launch.start.resume.is_some(), "it goes on");
        assert!(!launch.owner, "the source is below Full access");
        let launch = crate::sessions::handoff::prepare_hand_launch(*launch).unwrap();
        assert_eq!(t.says(&launch), Some(want), "{stored:?}, {known}");
        assert_eq!(t.mode(&launch), want, "{stored:?}, {known}");
        // The core itself adds the words of a read-only source.
        t.core().entries.get_mut(&from).unwrap().meta.read_only = true;
        let target = t.core().handoff_target(&from, kind, None, (None, None));
        let launch = target.unwrap().1.expect_err("the old session does not run");
        assert!(!launch.start.args.is_empty() && !launch.limit.typed);
    }
}

/// A Home session has a setting of its own. The one of Claude does not count for it, also over a link.
#[test]
fn a_home_session_over_a_link_starts_at_most_in_its_own_setting() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let folder = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&folder).unwrap();
    let key = crate::home_lock::MODE_KEY.to_string();
    let set = serde_json::json!("accept-edits");
    t.core().settings.features.insert(key, set);
    t.stores(kind, Ask);
    t.ran("old", kind, Some(AcceptEdits), Some(1));
    let start = StartSession {
        project: folder,
        ..t.talk(kind)
    };
    let launch = t.far(MachineAccess::FullAccess, start.clone());
    assert_eq!(t.says(&launch), Some(AcceptEdits));
    t.was("old", Some(Ask));
    assert_eq!(t.says(&launch), Some(Ask));
    // It takes no mode from a command, also no lower one.
    let start = StartSession {
        args: vec!["--permission-mode".into(), "manual".into()],
        ..start
    };
    let launch = t.core().launch(start).owner_terminal();
    let far = launch.on_machine(Some(MachineAccess::FullAccess));
    let refused = far.prepare().err().expect("refused");
    assert!(refused.contains("this argument is not taken"), "{refused}");
}

impl Tree {
    /// The user, or the lead `by`, moves the session `id` to the account "plan".
    fn moved(&self, id: &str, by: Option<&str>) -> Launch {
        self.moved_with(id, by, &[], false)
    }
    /// The same for a session that was started with `args`.
    fn moved_with(&self, id: &str, by: Option<&str>, args: &[String], read_only: bool) -> Launch {
        let core = self.core();
        let meta = core.entries[id].meta.clone();
        let agent = crate::accounts::agent_of(meta.kind).unwrap();
        let by = by.map(|id| self.caller(id));
        let args = Some(args);
        let build = failover::build_failover_launch_for_test;
        let user = by.is_none();
        build(
            &core,
            user,
            by.as_ref(),
            &meta,
            args,
            agent,
            "plan",
            read_only,
        )
        .unwrap()
        .0
    }
}

/// The setting went down to Ask after the session ended: a move to another account does not pass it. A session that still
/// runs keeps its mode on the new account.
#[test]
fn an_ended_session_does_not_pass_the_setting_on_another_account() {
    for kind in RULED {
        let t = Tree::on(crate::accounts::agent_of(kind));
        let lead = t.lead("auto");
        t.stores(kind, Ask);
        t.ran("old", kind, None, Some(1));
        t.shows("old", Some("auto"));
        if kind == AgentKind::Codex {
            let auto = vec!["--approve-for-me".to_string()];
            t.core().entries.get_mut("old").unwrap().permission = auto;
        }
        for by in [None, Some(lead.as_str())] {
            t.core().entries.get_mut("old").unwrap().meta.state = SessionState::Exited;
            assert_eq!(t.mode(&t.moved("old", by)), Ask, "{kind:?}, {by:?}");
            t.core().entries.get_mut("old").unwrap().meta.state = SessionState::Running;
            let launch = t.moved("old", by);
            assert_eq!(t.cap(&launch), FullAccess, "{kind:?}, {by:?}, runs");
            assert_eq!(t.says(&launch), Some(Auto), "{kind:?}, {by:?}, runs");
        }
    }
}

/// An ACP agent gets no word about the mode, so `begins` says how high it may begin. The limit that stays is not lowered:
/// the user can raise the session. `old` ran in a mode that is known or not.
#[test]
fn an_acp_session_that_starts_again_begins_at_most_in_its_old_mode() {
    let kind = AgentKind::Acp;
    for (old, stored, want) in [
        (Some(Ask), FullAccess, Ask),
        (Some(AcceptEdits), Auto, AcceptEdits),
        (Some(Auto), Ask, Ask),
        (Some(Auto), Own, Auto),
        (None, FullAccess, Ask),
    ] {
        let t = with_acp();
        t.stores(kind, stored);
        t.ran("old", kind, old, Some(1));
        let case = format!("{old:?}, {stored:?}");
        let begins = |launch: &Launch| launch.settled(&t.core(), &launch.start.args).0.begins;
        for window in [true, false] {
            let launch = t.near(window, t.talk(kind));
            assert_eq!(begins(&launch), Some(want), "{case}, {window}");
            assert_eq!(t.cap(&launch), FullAccess, "{case}, {window}");
        }
        let from = cat_as(&mut t.core(), &t.project, AgentKind::Codex);
        t.shows(&from, Some("auto"));
        for id in ["old", &from] {
            let mut core = t.core();
            core.entries.get_mut(id).unwrap().meta.conversation = Some("work".into());
        }
        let target = (t.core()).handoff_target(&from, kind, Some("fake"), (None, None));
        let (_, Err(launch)) = target.unwrap() else {
            panic!("the old session does not run");
        };
        assert!(launch.start.resume.is_some(), "it goes on");
        let launch = crate::sessions::handoff::prepare_hand_launch(*launch).unwrap();
        assert_eq!(begins(&launch), Some(want), "{case}, a hand-off back");
    }
    // A first start has no session before it.
    let t = with_acp();
    let first = StartSession {
        resume: None,
        ..t.talk(kind)
    };
    let launch = t.near(true, first);
    assert_eq!(launch.settled(&t.core(), &launch.start.args).0.begins, None);
}

/// The old mode and the setting do not lower the limit that stays with these agents: only the mode of a session that
/// still ran when the user started it again does.
#[test]
fn other_agents_start_as_before() {
    let others = [AgentKind::Codex, AgentKind::Acp];
    for kind in others.into_iter().filter(|kind| !RULED.contains(kind)) {
        let t = with_acp();
        t.stores(kind, FullAccess);
        t.ran("old", kind, Some(Ask), Some(1));
        for window in [true, false] {
            let launch = t.near(window, t.talk(kind));
            assert_eq!(t.mode(&launch), FullAccess, "{kind:?}, {window}");
        }
        let launch = t.far(MachineAccess::FullAccess, t.talk(kind));
        assert_eq!(t.mode(&launch), FullAccess, "{kind:?}, over a link");
        for talk in [None, Some(TALK.to_string())] {
            for (ended, want) in [(true, FullAccess), (false, Ask)] {
                let start = StartSession {
                    resume: talk.clone(),
                    ..t.talk(kind)
                };
                let mut launch = t.core().launch(start).owner_start();
                launch.again(&t.core(), "old", ended);
                let launch = launch.prepare().unwrap();
                assert_eq!(t.mode(&launch), want, "{kind:?}, {talk:?}, {ended}");
            }
        }
        let from = t.lead("auto");
        t.shows(&from, Some("bypass permissions"));
        let launch = {
            let core = t.core();
            let from = core.entries[&from].meta.clone();
            let start = t.talk(kind);
            crate::sessions::handoff::handoff_launch_from_meta(&core, start, &from, true, &[], true)
        };
        let launch = launch.unwrap().prepare().unwrap();
        assert_eq!(t.mode(&launch), FullAccess, "{kind:?}, a hand-off back");
    }
}

// Which starts have the rule.

impl Tree {
    /// Asserts that `launch` starts with exactly the words that it had before the rule for ended sessions.
    fn as_before(&self, launch: &Launch, case: &str) {
        let args = &launch.start.args;
        let (now, cap, _) = launch.settled(&self.core(), args);
        let before = launch.words(args, FullAccess);
        assert_eq!(cap, FullAccess, "{case}");
        assert_eq!(now.permission, before.permission, "{case}");
        assert_eq!(now.approved_args, before.approved_args, "{case}");
        assert_eq!(now.args, before.args, "{case}");
        assert_eq!(now.ran_mode, before.ran_mode, "{case}");
    }
}

/// The user resumes a session in Ask with words of the agent. Nothing reads them, so the start is as it was before,
/// whatever they say: in the window, in a terminal and over a link.
#[test]
fn a_resume_with_typed_words_is_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    t.stores(kind, FullAccess);
    t.ran("old", kind, Some(Ask), Some(1));
    for args in [
        &["--permission-mode", "auto"][..],
        &["--permission-mode=manual"],
        &[" --permission-mode=auto"],
        &["--name", "--permission-mode=auto"],
        &["--output-format", "--permission-mode=auto"],
        &["-p", "--", "x", "--permission-mode", "auto"],
        &["--setting-sources", "project"],
        &["--settings", "{}"],
        &["--agent=careful"],
        &["--restricted"],
        &["--verbose"],
        &["--model=opus"],
        &["--continue", "--fork-session"],
        &["--resume", TALK],
        &["attach", TALK],
        &["fix it"],
        &["--"],
        &[""],
        &[" --nunchiro-read-only"],
        &["--disallowedTools", "Edit"],
    ] {
        let case = format!("{args:?}");
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        for talk in [Some(TALK.to_string()), None] {
            let start = StartSession {
                args: args.clone(),
                resume: talk,
                ..t.talk(kind)
            };
            t.as_before(&t.near(true, start.clone()), &case);
            t.as_before(&t.near(false, start.clone()), &case);
            t.as_before(&t.far(MachineAccess::FullAccess, start), &case);
        }
    }
}

/// The same for an environment that the user gives.
#[test]
fn a_resume_with_a_typed_environment_is_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    t.stores(kind, FullAccess);
    t.ran("old", kind, Some(Ask), Some(1));
    for window in [true, false] {
        let mut launch = t.near(window, t.talk(kind));
        launch.env.insert("A".into(), "b".into());
        t.as_before(&launch, "an environment");
    }
}

/// The card of a session that stopped before its first answer starts it with the words that it had. With typed ones among
/// them it is as before.
#[test]
fn a_card_that_repeats_typed_words_is_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    t.stores(kind, Ask);
    t.ran("old", kind, Some(Ask), Some(1));
    for args in [
        &["--permission-mode", "auto"][..],
        &["--dangerously-skip-permissions"],
        &["fix it"],
    ] {
        t.as_before(&t.card_start("old", args), &format!("{args:?}"));
    }
}

/// Words that the core writes itself can be typed too, so they do not count as its own: the start is as before.
#[test]
fn a_resume_with_typed_words_of_the_core_is_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    t.stores(kind, FullAccess);
    t.ran("old", kind, Some(Ask), Some(1));
    let read_only = crate::caps::read_only_args(kind);
    let own = vec![crate::api::READ_ONLY_ARG.to_string()];
    let no_mcp = vec![crate::api::NO_MCP_ARG.to_string()];
    for args in [
        read_only.clone(),
        own.clone(),
        no_mcp,
        [read_only, own].concat(),
    ] {
        let case = format!("{args:?}");
        let start = StartSession {
            args,
            ..t.talk(kind)
        };
        t.as_before(&t.near(true, start.clone()), &case);
        t.as_before(&t.near(false, start.clone()), &case);
        t.as_before(&t.far(MachineAccess::FullAccess, start), &case);
    }
}

/// A move to another account: the core itself makes it read-only, so the old mode still counts. Words that the session
/// was started with leave it as before, also when they read like those of the core.
#[test]
fn a_move_with_recorded_words_is_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::on(crate::accounts::agent_of(kind));
    t.stores(kind, Ask);
    t.ran("old", kind, None, Some(1));
    t.shows("old", Some("auto"));
    t.core().entries.get_mut("old").unwrap().meta.state = SessionState::Exited;
    assert_eq!(t.mode(&t.moved_with("old", None, &[], true)), Ask);
    for args in [
        vec!["--verbose".to_string()],
        crate::caps::read_only_args(kind),
    ] {
        t.as_before(
            &t.moved_with("old", None, &args, false),
            &format!("{args:?}"),
        );
    }
}

impl Tree {
    /// The user approves the command of Claude with `args`.
    fn approves(&self, args: &[&str]) {
        let kind = AgentKind::Claude;
        let path = self.home.join("recorder/claude").display().to_string();
        let args = args.iter().map(|a| a.to_string()).collect();
        let check = crate::approval::command_check(&self.home, kind, path, args, vec![]);
        let hash = check.unwrap().hash.unwrap();
        crate::approval::command_grant(&self.home, kind, &hash).unwrap();
    }
}

/// The command that the user approved has arguments of its own: a resume with it is as before.
#[test]
fn a_resume_with_approved_arguments_is_as_before() {
    let kind = AgentKind::Claude;
    for args in [
        &["--permission-mode", "auto"][..],
        &["--dangerously-skip-permissions"],
        &["--verbose"],
    ] {
        let t = Tree::new();
        t.stores(kind, FullAccess);
        t.ran("old", kind, Some(Ask), Some(1));
        t.approves(args);
        for launch in [
            t.near(true, t.talk(kind)),
            t.far(MachineAccess::FullAccess, t.talk(kind)),
        ] {
            assert_eq!(launch.approved_args, args);
            t.as_before(&launch, &format!("{args:?}"));
        }
    }
}

/// A session below a lead has the limits of the lead and no other: the setting went down to Ask, and each way back is as
/// before. The lead can be on another Mac.
#[test]
fn a_session_below_a_lead_starts_again_as_before() {
    let kind = AgentKind::Claude;
    for far_lead in [false, true] {
        let t = Tree::new();
        let mut lead = t.lead("bypassPermissions");
        if far_lead {
            lead = crate::machines::forwarded_caller_id(TALK, &lead);
        }
        t.ran("old", kind, Some(FullAccess), Some(1));
        t.core().entries.get_mut("old").unwrap().meta.parent = Some(lead);
        t.stores(kind, Ask);
        let link = MachineAccess::FullAccess;
        for (launch, case) in [
            (t.near(true, t.talk(kind)), "in the window"),
            (t.near(false, t.talk(kind)), "in a terminal"),
            (t.far(link, t.talk(kind)), "over a link"),
            (t.card_start("old", &[]), "a new conversation"),
        ] {
            t.as_before(&launch, &format!("{case}, {far_lead}"));
        }
    }
}

/// Below a lead the core writes the approved mode into its own words. The start still has approved arguments.
#[test]
fn a_worker_with_an_approved_mode_is_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    let lead = t.lead("auto");
    t.ran("old", kind, Some(Auto), Some(1));
    t.core().entries.get_mut("old").unwrap().meta.parent = Some(lead);
    t.stores(kind, Ask);
    t.approves(&["--permission-mode", "auto"]);
    let launch = t.near(true, t.talk(kind));
    assert!(launch.approved_args.is_empty());
    assert_eq!(t.says(&launch), Some(Auto));
    assert_eq!(t.mode(&launch), Auto);
}

// Where the core names no mode, the agent decides.

/// Claude itself goes on in the mode in which the conversation ended, also in Plan. A word of the core would replace it.
#[test]
fn a_resume_in_a_terminal_is_as_before() {
    let kind = AgentKind::Claude;
    for stored in [Ask, AcceptEdits, Auto, FullAccess, Own] {
        let t = Tree::new();
        let settings = t.home.join("user/.claude/settings.json");
        fs::write(settings, r#"{"permissions":{"defaultMode":"auto"}}"#).unwrap();
        t.stores(kind, stored);
        let check = |case: &str| {
            let launch = t.near(false, t.talk(kind));
            assert_eq!(t.says(&launch), None, "{stored:?}, {case}");
            t.as_before(&launch, &format!("{stored:?}, {case}"));
        };
        check("no row");
        t.ran("old", kind, None, Some(1));
        for old in MODES {
            t.was("old", old);
            check(&format!("{old:?}"));
        }
        for footer in [
            "plan",
            "manual",
            "accept edits",
            "auto",
            "bypass permissions",
        ] {
            t.shows("old", Some(footer));
            check(footer);
        }
    }
}

/// The setting is the own mode of Claude. The core names a mode only where the session showed one, and then that one.
#[test]
fn a_resume_beside_an_own_setting_is_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    t.stores(kind, Own);
    t.ran("old", kind, None, Some(1));
    let link = MachineAccess::FullAccess;
    for old in MODES {
        t.was("old", old);
        t.as_before(&t.near(true, t.talk(kind)), &format!("{old:?}"));
        t.as_before(&t.far(link, t.talk(kind)), &format!("{old:?}, far"));
        t.as_before(&t.card_start("old", &[]), &format!("{old:?}, card"));
    }
    for (footer, word) in [
        ("plan", "plan"),
        ("manual", "manual"),
        ("accept edits", "acceptEdits"),
        ("auto", "auto"),
    ] {
        t.shows("old", Some(footer));
        let launch = t.near(true, t.talk(kind));
        let words = launch.settled(&t.core(), &launch.start.args).0;
        assert_eq!(words.permission[..2], ["--permission-mode", word]);
        assert_eq!(launch.permission[..2], words.permission[..2], "{footer}");
    }
}

/// The mode word that Claude gets.
fn named(words: &[String]) -> &str {
    let mode = words.windows(2).find(|w| w[0] == "--permission-mode");
    let skips = words.iter().any(|w| w == "--dangerously-skip-permissions");
    match mode {
        _ if skips => "bypassPermissions",
        Some(mode) => &mode[1],
        None => "none",
    }
}

/// A session ended in Plan, or in a mode that is not known: what the core names for each setting, without the rule and
/// with it. A mode that is not known is at most Auto and never above the setting. Prints the table too: run it with
/// `--success-output immediate`.
#[test]
fn the_table_of_ended_sessions() {
    let kind = AgentKind::Claude;
    println!("ended in | setting | start | without the rule | now");
    for (stored, setting, limited) in [
        (Ask, "manual", "manual"),
        (AcceptEdits, "acceptEdits", "acceptEdits"),
        (Auto, "auto", "auto"),
        (FullAccess, "bypassPermissions", "auto"),
        (Own, "none", "none"),
    ] {
        for (ended, footer, before, now) in [
            ("Plan", Some("plan"), "plan", "plan"),
            ("not known", None, setting, limited),
        ] {
            let t = Tree::new();
            t.stores(kind, stored);
            t.ran("old", kind, None, Some(1));
            t.shows("old", footer);
            let link = MachineAccess::FullAccess;
            for (place, launch, before, now) in [
                ("window", t.near(true, t.talk(kind)), before, now),
                ("link", t.far(link, t.talk(kind)), before, now),
                ("terminal", t.near(false, t.talk(kind)), "none", "none"),
            ] {
                let args = &launch.start.args;
                let without = launch.words(args, FullAccess).permission;
                let with = launch.settled(&t.core(), args).0.permission;
                let (without, with) = (named(&without), named(&with));
                let row = format!("{ended} | {stored:?} | {place} | {without} | {with}");
                println!("{row}");
                assert_eq!((without, with), (before, now), "{row}");
            }
        }
    }
}

// The start as it was before the rule is complete first. The rule only lowers it.

/// A Lead ended in Auto, and Claude's settings turn Auto off: its next session asks. While that one is prepared, the
/// setting goes down to Accept edits, which is above what the limit of the Lead gives.
#[test]
fn a_resumed_lead_with_auto_turned_off_asks_whatever_the_setting_is() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let settings = t.home.join("user/.claude/settings.json");
    fs::write(settings, r#"{"disableAutoMode":"disable"}"#).unwrap();
    t.stores(kind, FullAccess);
    t.ran("old", kind, Some(Auto), Some(1));
    let launch = t.near(true, t.talk(kind));
    t.core().grants.led = Some("old".into());
    assert_eq!(t.says(&launch), Some(Ask), "before");
    t.stores(kind, AcceptEdits);
    assert_eq!(t.says(&launch), Some(Ask), "after");
}

/// The core names no mode, and then the limit of the Lead writes one. A setting that went down counts for that one too.
#[test]
fn a_mode_that_the_limit_of_a_lead_writes_does_not_pass_the_setting() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let settings = t.home.join("user/.claude/settings.json");
    fs::write(settings, r#"{"permissions":{"defaultMode":"auto"}}"#).unwrap();
    t.stores(kind, Own);
    t.ran("old", kind, Some(Auto), Some(1));
    let launch = t.near(true, t.talk(kind));
    assert_eq!(t.says(&launch), None, "without the Lead");
    t.core().grants.led = Some("old".into());
    assert_eq!(t.says(&launch), Some(Auto), "with it");
    t.stores(kind, Ask);
    assert_eq!(t.says(&launch), Some(Ask), "after");
}

/// The last step never raises: each mode that the start has without it, against each mode that a start may have at most,
/// also no mode and one that has no name here. The start gets the lower one of the two, and else it stays as it is, word
/// for word. The limit that stays is the one without the step.
#[test]
fn the_last_step_never_raises() {
    let kind = AgentKind::Claude;
    let mode = "--permission-mode";
    for (own, no_auto) in [("{}", false), (r#"{"disableAutoMode":"disable"}"#, true)] {
        let t = Tree::new();
        fs::write(t.home.join("user/.claude/settings.json"), own).unwrap();
        t.stores(kind, FullAccess);
        t.ran("old", kind, None, Some(1));
        let mut launch = t.near(true, t.talk(kind));
        let starts: [(&[&str], Option<PermissionChoice>); 7] = [
            (&[], None),
            (&[mode, "something new"], None),
            (&[mode, "plan"], Some(Ask)),
            (&[mode, "manual"], Some(Ask)),
            (&[mode, "acceptEdits"], Some(AcceptEdits)),
            (&[mode, "auto"], Some(Auto)),
            (&["--dangerously-skip-permissions"], Some(FullAccess)),
        ];
        for (words, without) in starts {
            launch.permission = words.iter().map(|word| word.to_string()).collect();
            launch.ran_mode = Some("auto".into());
            // A mode that is not known, or that has no name here, is at most Auto.
            let known = MODES.map(|old| (old, None, old.unwrap_or(Auto)));
            for (old, footer, most) in known.into_iter().chain([(None, Some("else"), Auto)]) {
                t.shows("old", footer);
                if footer.is_none() {
                    t.was("old", old);
                }
                let (now, cap, _) = launch.settled(&t.core(), &launch.start.args);
                let case = format!(
                    "{own}, {words:?}, {old:?}, {footer:?}: {:?}",
                    now.permission
                );
                assert_eq!(cap, FullAccess, "{case}");
                // Where Claude's settings turn Auto off, a limit that gives Auto gives Ask. Full access is no limit.
                let want = without.map(|without| match crate::caps::meet(without, most) {
                    Auto if no_auto && most != FullAccess => Ask,
                    mode => mode,
                });
                let begins = loudest(kind, &now.permission);
                if let Some(without) = without {
                    let begins = begins.expect("a mode");
                    assert!(rank(begins) <= rank(without), "{case}");
                }
                if want == without {
                    assert_eq!(now.permission, launch.permission, "{case}");
                    assert_eq!(now.ran_mode, launch.ran_mode, "{case}");
                    continue;
                }
                assert_eq!(begins, want, "{case}");
                let shown = match want {
                    Some(Ask) => "manual",
                    Some(AcceptEdits) => "accept edits",
                    _ => "auto",
                };
                assert_eq!(now.ran_mode.as_deref(), Some(shown), "{case}");
            }
        }
    }
}

/// The row of a session that goes on names the mode in which it begins, before Claude draws its footer. The footer showed
/// Auto last: where Claude's settings turn Auto off now, the session asks, and its row says so.
#[test]
fn a_lowered_start_records_the_mode_in_which_it_begins() {
    let kind = AgentKind::Claude;
    for (own, shown, mode) in [
        ("{}", "auto", Auto),
        (r#"{"disableAutoMode":"disable"}"#, "manual", Ask),
    ] {
        let t = Tree::new();
        fs::write(t.home.join("user/.claude/settings.json"), own).unwrap();
        t.stores(kind, FullAccess);
        t.ran("old", kind, None, Some(1));
        t.shows("old", Some("auto"));
        t.core().queue.register("old", kind, 1).unwrap();
        let next = t.start(None, t.talk(kind), |_| ()).unwrap().id;
        t.exactly(&next, mode);
        let ran = t.core().entries[&next].meta.ran_mode.clone();
        assert_eq!(ran.as_deref(), Some(shown), "{own}");
    }
}

/// The setting is Full access and the old mode was Ask: the session begins in Ask, its record says so, and it is the limit
/// of its workers. The user can raise it as high as before, and then the raised mode is their limit.
#[test]
fn the_user_can_raise_a_lowered_start_as_before() {
    let kind = AgentKind::Claude;
    let t = Tree::new();
    t.stores(kind, FullAccess);
    t.ran("old", kind, Some(Ask), Some(1));
    let launch = t.near(true, t.talk(kind));
    assert_eq!(t.cap(&launch), FullAccess);
    assert!(t.cycles(&launch), "{:?}", t.words(&launch));
    drop(launch);
    t.core().queue.register("old", kind, 1).unwrap();
    let next = t.start(None, t.talk(kind), |_| ()).unwrap().id;
    t.exactly(&next, Ask);
    t.at_most(&t.child(&next, &[]).unwrap().id, Ask);
    t.shows(&next, Some("bypass permissions"));
    assert_eq!(t.stored(&next), Some(FullAccess));
    t.exactly(&t.worker(&next, "auto"), Auto);
}

/// Every setting before and after the preparation, old mode and place, for a Lead and for no Lead, with Auto and Full
/// access turned off in Claude's settings or not: the start is at most what it is without the rule, and where nothing is
/// named there, it is the same.
#[cfg(feature = "measure")]
#[test]
fn the_rule_only_lowers() {
    let kind = AgentKind::Claude;
    let settings = [Ask, AcceptEdits, Auto, FullAccess, Own];
    let start = |launch: &Launch, t: &Tree| {
        let (words, cap, _) = launch.settled(&t.core(), &launch.start.args);
        (words.permission, cap, words.ran_mode)
    };
    let height = |words: &[String]| match named(words) {
        "plan" => Some(0),
        "manual" => Some(1),
        "acceptEdits" => Some(2),
        "auto" => Some(3),
        "bypassPermissions" => Some(4),
        _ => None,
    };
    let mut lowered = 0;
    for own in [
        "{}",
        r#"{"permissions":{"defaultMode":"auto"}}"#,
        r#"{"disableAutoMode":"disable"}"#,
        r#"{"permissions":{"disableBypassPermissionsMode":"disable"}}"#,
    ] {
        let t = Tree::new();
        fs::write(t.home.join("user/.claude/settings.json"), own).unwrap();
        t.ran("old", kind, None, Some(1));
        let footers = [None, Some("plan"), Some("manual"), Some("auto")];
        let olds = MODES.map(|mode| (mode, None)).into_iter();
        for (old, footer) in olds.chain(footers.map(|footer| (None, footer))) {
            t.shows("old", footer);
            if footer.is_none() {
                t.was("old", old);
            }
            for before in [AcceptEdits, FullAccess, Own] {
                t.stores(kind, before);
                let link = MachineAccess::FullAccess;
                let mut launches = [
                    t.near(true, t.talk(kind)),
                    t.near(false, t.talk(kind)),
                    t.far(link, t.talk(kind)),
                    t.far(MachineAccess::Auto, t.talk(kind)),
                    t.card_start("old", &[]),
                ];
                for after in settings {
                    t.stores(kind, after);
                    for led in [None, Some("old")] {
                        t.core().grants.led = led.map(String::from);
                        for (place, launch) in launches.iter_mut().enumerate() {
                            let (now, cap, ran) = start(launch, &t);
                            // A start with typed words has no rule.
                            launch.limit.typed = true;
                            let (without, limit, record) = start(launch, &t);
                            launch.limit.typed = false;
                            let case = format!("{own}, {old:?}, {footer:?}, {before:?}, {after:?}");
                            let case = format!("{case}, {led:?}, {place}: {without:?}, {now:?}");
                            assert!(height(&now) <= height(&without), "{case}");
                            assert_eq!(cap, limit, "{case}");
                            if height(&now) == height(&without) {
                                assert_eq!(now, without, "{case}");
                                assert_eq!(ran, record, "{case}");
                            } else {
                                let begins = crate::agent_permission::claude_start_mode(&now);
                                assert!(begins.is_some(), "{case}");
                                assert_eq!(ran.as_deref(), begins, "{case}");
                                lowered += 1;
                            }
                        }
                    }
                }
                t.core().grants.led = None;
            }
        }
    }
    assert!(lowered > 0);
}

/// The user opens an ended Lead again: in its own last mode, and the setting is no limit. In Full access when nobody
/// knows the mode.
#[test]
fn an_ended_lead_that_the_user_opens_again_keeps_its_mode() {
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        // This ACP agent has no flag for Full access.
        let full = if kind == AgentKind::Acp {
            Auto
        } else {
            FullAccess
        };
        let t = with_acp();
        t.ran("old", kind, None, Some(1));
        for (old, allow, want) in [
            (Some(FullAccess), true, full),
            (Some(Auto), true, Auto),
            (Some(Ask), true, Ask),
            (None, true, full),
            (Some(FullAccess), false, Auto),
        ] {
            t.was("old", old);
            set_allow_full(&mut t.core(), allow);
            t.stores(kind, Ask);
            let launch = {
                let core = t.core();
                let launch = core.launch(t.talk(kind)).owner_start();
                launch.starts_lead(&core, None, Default::default())
            };
            let launch = launch.prepare().unwrap();
            let words = launch.settled(&t.core(), &launch.start.args).0;
            let ran = crate::caps::ran_choice(words.ran_mode.as_deref());
            let begins = words.begins.map_or(ran, |most| lowest([ran, most, most]));
            assert_eq!(begins, want, "{kind:?}: {old:?}, {allow}");
            if kind != AgentKind::Acp {
                assert_eq!(t.says(&launch), Some(want), "{kind:?}: {old:?}, {allow}");
            }
        }
    }
}

/// Plan does less than Manual, so a mode that comes with a resume does not end it.
#[test]
fn a_conversation_in_plan_goes_on_in_plan() {
    use CanonicalMode as M;
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        let t = with_acp();
        t.ran("old", kind, None, Some(1));
        let row = |core: &mut Sessions| {
            let meta = &mut core.entries.get_mut("old").unwrap().meta;
            meta.ran_mode = Some("plan".into());
        };
        row(&mut t.core());
        t.stores(kind, FullAccess);
        for named in [M::Manual, M::Auto, M::FullAccess] {
            for named in [StartMode::from(named), StartMode::Picked { picked: named }] {
                let start = StartSession {
                    permission_mode: Some(named),
                    ..t.talk(kind)
                };
                let launch = t.core().launch(start).owner_start().prepare().unwrap();
                let words = launch.settled(&t.core(), &launch.start.args).0;
                assert_eq!(
                    words.ran_mode.as_deref(),
                    Some("plan"),
                    "{kind:?}, {named:?}"
                );
                let writes = words.permission.iter().any(|w| w == "workspace-write");
                assert!(!writes, "{named:?}: {:?}", words.permission);
                if kind == AgentKind::Claude {
                    let plan = words
                        .permission
                        .windows(2)
                        .any(|w| w == ["--permission-mode", "plan"]);
                    assert!(plan, "{named:?}: {:?}", words.permission);
                }
            }
        }
    } // Two projects can use the same ACP agent and conversation id: only the run of this project counts.
    let t = with_acp();
    let kind = AgentKind::Acp;
    t.ran("old", kind, None, Some(1));
    t.ran("other", kind, None, Some(2));
    t.stores(kind, FullAccess);
    for (here, there) in [("plan", "request-review"), ("request-review", "plan")] {
        {
            let mut core = t.core();
            for (id, mode) in [("old", here), ("other", there)] {
                core.entries.get_mut(id).unwrap().meta.ran_mode = Some(mode.into());
            }
            core.entries.get_mut("other").unwrap().meta.project = t.home.join("other");
        }
        let start = StartSession {
            permission_mode: Some(M::Auto.into()),
            ..t.talk(kind)
        };
        let launch = t.core().launch(start).owner_start().prepare().unwrap();
        let words = launch.settled(&t.core(), &launch.start.args).0;
        let ran = words.ran_mode.as_deref();
        assert_eq!(ran == Some("plan"), here == "plan", "{ran:?}, {there}");
    }
}

/// A mode that comes with a resume only lowers it: not above the mode of the conversation, nor above the setting.
#[test]
fn a_mode_named_for_a_resume_only_lowers_it() {
    use CanonicalMode as M;
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        let t = with_acp();
        t.ran("old", kind, Some(Ask), Some(1));
        for (old, setting, named, want) in [
            (Ask, FullAccess, M::Auto, Ask),
            (Auto, FullAccess, M::FullAccess, Auto),
            (FullAccess, Ask, M::Auto, Ask),
            (FullAccess, FullAccess, M::Auto, Auto),
            (Auto, Auto, M::Manual, Ask),
        ] {
            t.was("old", Some(old));
            t.stores(kind, setting);
            let start = StartSession {
                permission_mode: Some(named.into()),
                ..t.talk(kind)
            };
            let launch = t.core().launch(start).owner_start().prepare().unwrap();
            let words = launch.settled(&t.core(), &launch.start.args).0;
            let ran = crate::caps::ran_choice(words.ran_mode.as_deref());
            let begins = words.begins.map_or(ran, |most| lowest([ran, most, most]));
            assert_eq!(begins, want, "{kind:?}: {old:?}, {setting:?}, {named:?}");
            if kind != AgentKind::Acp {
                assert_eq!(t.says(&launch), Some(want), "{kind:?}: {old:?}, {named:?}");
            }
        }
    }
}
