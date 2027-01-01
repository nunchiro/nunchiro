//! A bot leads the project, the user named no coordinator, and the session of the bot has ended. A worker of the project
//! asks for the conversation of the bot.
use super::*;
use crate::grants::Caller;

/// How the request of the worker reaches the core.
#[derive(Clone, Copy, Debug)]
enum Via {
    /// `session start` and `agent start`.
    Socket,
    /// The same with `--machine local`.
    NamedMac,
    /// As `Socket`, without the hold for memory and for a new version of the agent: a new conversation can wait there.
    PastTheHold,
}

/// One start: `resume` names the conversation in its own field, and `args` stand after `--` (`CONV` is the conversation).
type Ask = (&'static str, AgentKind, Via, bool, &'static [&'static str]);

/// Each way in which the CLI and the tools let a worker name the conversation.
const ASKS: [Ask; 20] = [
    ("resume", AgentKind::Claude, Via::Socket, true, &[]),
    ("resume", AgentKind::Codex, Via::Socket, true, &[]),
    (
        "resume, no MCP",
        AgentKind::Claude,
        Via::Socket,
        true,
        &[NO_MCP_ARG],
    ),
    (
        "resume, named Mac",
        AgentKind::Claude,
        Via::NamedMac,
        true,
        &[],
    ),
    (
        "resume and fork",
        AgentKind::Claude,
        Via::Socket,
        true,
        &["--fork-session"],
    ),
    (
        "typed resume",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--resume", "CONV"],
    ),
    (
        "typed fork",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--resume", "CONV", "--fork-session"],
    ),
    (
        "typed resume equals",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--resume=CONV"],
    ),
    (
        "typed short resume",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["-r", "CONV"],
    ),
    (
        "typed short resume equals",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["-r=CONV"],
    ),
    (
        "typed continue",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--continue"],
    ),
    (
        "typed continue and fork",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--continue", "--fork-session"],
    ),
    (
        "typed resume",
        AgentKind::Codex,
        Via::PastTheHold,
        false,
        &["resume", "CONV"],
    ),
    (
        "typed fork",
        AgentKind::Codex,
        Via::PastTheHold,
        false,
        &["fork", "CONV"],
    ),
    (
        "typed resume after flag",
        AgentKind::Codex,
        Via::PastTheHold,
        false,
        &["-m", "gpt-5", "resume", "CONV"],
    ),
    (
        "typed joined -pr",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["-pr", "CONV"],
    ),
    (
        "typed joined -cr",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["-cr", "CONV"],
    ),
    (
        "typed after --from-pr",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--from-pr", "--resume", "CONV"],
    ),
    (
        "typed resume path",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--resume", "/tmp/sessions/CONV.jsonl"],
    ),
    (
        "typed resume after --",
        AgentKind::Codex,
        Via::PastTheHold,
        false,
        &["resume", "--", "CONV"],
    ),
];

/// What an agent hears that resumes the conversation of a bot.
const REFUSED: &str = "This is the conversation of a bot; only the user can resume it. Its Lead opens the bot with nunchiro team open.";

/// Who sits in the seat of the bot, and who decides for the project.
#[derive(Debug, PartialEq)]
struct Seen {
    seat: Option<String>,
    worker_decides: bool,
    new_decides: bool,
}
const NOBODY_LEADS: Seen = Seen {
    seat: None,
    worker_decides: false,
    new_decides: false,
};

/// What must stay: the row of the bot, who else has its conversation, and the Leads of the tasks.
type Kept = (
    Option<[Value; 4]>,
    Vec<String>,
    Vec<(String, Option<String>)>,
);

struct Ended {
    l: Led,
    bot: String,
    /// The conversation of the bot as the window resumes it.
    start: StartSession,
}
impl Ended {
    fn new(name: &str, kind: AgentKind) -> Self {
        let l = Led::new(name, kind);
        let bot = l.p.bot();
        l.p.choose(&l.p.proj, "");
        l.p.choose(&l.second, "");
        let seat = Some(bot.clone());
        l.p.core().entries.get_mut(&l.p.lead).unwrap().meta.teammate = seat;
        let start = l.start();
        let e = Ended { l, bot, start };
        // While it runs, it is the Lead by its seat alone.
        assert_eq!(e.l.roles(), [None, None]);
        let seat = e.l.p.core().seat_of(&e.bot);
        assert_eq!(seat.as_ref(), Some(&e.l.p.lead));
        assert!(e.decides(&e.l.p.lead) && !e.decides(&e.l.p.worker));
        e.l.seat_ended(&e.l.p.lead, &e.bot, SessionState::Resumable);
        assert_eq!(e.seen(None), NOBODY_LEADS);
        e
    }
    fn of(n: usize, ask: &Ask) -> Self {
        Self::new(&format!("bot-seat-{n}"), ask.1)
    }
    fn caller(&self, id: &str) -> Caller {
        Caller {
            id: id.into(),
            project: self.l.p.proj.clone(),
        }
    }
    fn decides(&self, id: &str) -> bool {
        let caller = self.caller(id);
        let who = self.l.p.core().task_caller(Some(&caller), None);
        who.is_ok_and(|who| who.decides)
    }
    fn seen(&self, new: Option<&str>) -> Seen {
        self.l.p.core().wake_parents(); // also what the next tick changes
        let key = self.l.p.core().coordinator_key(&self.l.p.proj);
        assert_eq!(key.as_ref(), Some(&self.bot), "the bot is still the Lead");
        let seat = self.l.p.core().seat_of(&self.bot);
        Seen {
            seat,
            worker_decides: self.decides(&self.l.p.worker),
            new_decides: new.is_some_and(|id| self.decides(id)),
        }
    }
    fn kept(&self) -> Kept {
        let core = self.l.p.core();
        let row = core.entries.get(&self.l.p.lead).map(|e| {
            let row = serde_json::to_value(&e.meta).unwrap();
            [
                "state",
                "teammate",
                "agent_session_id",
                "prior_agent_session_ids",
            ]
            .map(|key| row[key].clone())
        });
        let conversation = self.start.resume.as_deref().unwrap();
        let others = core.entries.values().map(|e| &e.meta);
        let others = others
            .filter(|m| m.id != self.l.p.lead && m.owns_agent_session_id(conversation))
            .map(|m| m.label.clone());
        let tasks = self.l.p.ledger().list().unwrap();
        let tasks = tasks.into_iter().map(|t| (t.id, t.lead));
        (row, others.collect(), tasks.collect())
    }
    /// The session `by` makes the start `ask`.
    fn asks(&self, by: &str, (_, kind, via, resume, args): &Ask) -> Result<Session, String> {
        let conversation = self.start.resume.clone().unwrap();
        let start = StartSession {
            kind: *kind,
            label: "again".into(),
            model: None,
            resume: resume.then(|| conversation.clone()),
            args: (args.iter())
                .map(|arg| arg.replace("CONV", &conversation))
                .collect(),
            ..self.start.clone()
        };
        let token = self.l.p.core().entries[by].token.clone().unwrap();
        match via {
            Via::Socket => self.l.sent(&token, None, start),
            Via::NamedMac => {
                let request = MachineReq::PlaceStart {
                    machine: Some("local".into()),
                    needs: vec![],
                    start: Box::new(asked(start)),
                };
                started(crate::server::dispatch_destination_start_for_test(
                    &self.l.p.reg,
                    &self.l.p.home,
                    &token,
                    request.into(),
                ))
            }
            Via::PastTheHold => {
                let caller = self.caller(by);
                let launch = self.l.p.core().launch_as(Some(&caller), start, false)?;
                let mut launch = launch.prepare()?;
                let new = self.l.p.core().start_granted(&caller, &launch, false)?;
                launch.committed = true;
                Ok(new)
            }
        }
    }
    /// A new fixture for each start of a worker, and what `see` finds after it.
    #[cfg(feature = "measure")]
    fn after_each<T>(see: impl Fn(&Self, &Kept, Result<Session, String>) -> T) -> Vec<(String, T)> {
        let cases = ASKS.iter().enumerate().map(|(n, ask)| {
            let e = Self::of(n, ask);
            let before = e.kept();
            let done = e.asks(&e.l.p.worker, ask);
            let seen = see(&e, &before, done);
            e.l.p.end();
            (format!("{}, {:?}", ask.0, ask.1), seen)
        });
        cases.collect()
    }
}

/// Both the structured resume field and provider-native explicit id selectors are refused; no-id continue stays outside
/// this guard.
#[cfg(feature = "measure")]
#[test]
fn a_worker_resumes_no_conversation_of_a_bot() {
    let done = Ended::after_each(|e, _, done| (done.map(|_| ()), e.l.p.core().entries.len()));
    let wrong: Vec<_> = (ASKS.iter().zip(done))
        .filter(|((_, _, _, resume, args), (_, (done, count)))| {
            let names_id = *resume || args.iter().any(|a| a.contains("CONV"));
            let expected = if names_id {
                (Err(REFUSED.to_string()), 2)
            } else {
                (Ok(()), 3)
            };
            (*done != expected.0) || (*count != expected.1)
        })
        .map(|(_, seen)| seen)
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[cfg(feature = "measure")]
#[test]
fn a_worker_gets_no_lead_seat_with_the_conversation_of_the_bot() {
    let seen = Ended::after_each(|e, _, done| e.seen(done.ok().as_ref().map(|s| s.id.as_str())));
    let wrong: Vec<_> = (seen.into_iter())
        .filter(|(_, seen)| *seen != NOBODY_LEADS)
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[cfg(feature = "measure")]
#[test]
fn a_worker_leaves_the_conversation_of_the_bot_as_it_is() {
    let changed = Ended::after_each(|e, before, _| {
        let now = e.kept();
        (now != *before).then_some(now)
    });
    let changed: Vec<_> = (changed.into_iter())
        .filter(|(_, changed)| changed.is_some())
        .collect();
    assert!(changed.is_empty(), "{changed:#?}");
}

/// A no-id continue still gives no lead seat when the new session or worker asks again.
#[test]
fn a_second_start_of_a_worker_gives_no_lead_seat() {
    for (n, ask) in [&ASKS[10], &ASKS[11]].into_iter().enumerate() {
        let e = Ended::of(20 + n, ask);
        let new = e.asks(&e.l.p.worker, ask).unwrap().id;
        let of_the_new = e.asks(&new, ask).map(|s| s.id);
        assert_eq!(e.seen(Some(&new)), NOBODY_LEADS, "{ask:?}: {of_the_new:?}");
        ends(&mut e.l.p.core(), &new);
        let next = e.asks(&e.l.p.worker, ask).map(|s| s.id);
        let id = next.as_deref().ok();
        assert_eq!(e.seen(id), NOBODY_LEADS, "{ask:?}: {next:?}");
        e.l.p.end();
    }
}

/// The two other requests that name a session or a bot: an account or model change of the ended session, and opening the
/// bot. Both are refused, and nothing changes.
#[test]
fn a_worker_neither_moves_nor_opens_the_ended_bot() {
    let e = Ended::new("bot-seat-other-ways", AgentKind::Claude);
    let before = e.kept();
    let caller = e.caller(&e.l.p.worker);
    for (account, model) in [(Some("x-two"), None), (None, Some("opus"))] {
        let [account, model] = [account, model].map(|word| word.map(String::from));
        let case = format!("{account:?}, {model:?}");
        let done = failover::serve(&e.l.p.reg, Some(&caller), &e.l.p.lead, account, model);
        let refusal = started(done).map(|s| s.id);
        assert_eq!(refusal, Err("outside session grants".into()), "{case}");
    }
    let opened = e.l.p.core().lead_may_open(&caller, "Lead bot");
    let refusal = "only the coordinator of a place opens its teammates";
    assert_eq!(opened, Err(refusal.into()));
    assert_eq!(e.seen(None), NOBODY_LEADS);
    assert_eq!(e.kept(), before);
    e.l.p.end();
}

/// The control: the user resumes the same conversation, and the bot leads again.
#[test]
fn the_user_resumes_the_bot_and_it_leads_again() {
    for way in ["window", "terminal", "bot"] {
        let e = Ended::new(&format!("bot-seat-user-{way}"), AgentKind::Claude);
        let new = match way {
            "window" => e.l.go(e.l.pressed(e.start.clone())),
            "terminal" => e.l.sent("", None, e.start.clone()).unwrap().id,
            _ => e.l.opened(&e.bot),
        };
        let leads = Seen {
            seat: Some(new.clone()),
            worker_decides: false,
            new_decides: true,
        };
        assert_eq!(e.seen(Some(&new)), leads, "{way}");
        assert_eq!(e.l.row(&new).agent_session_id, e.start.resume, "{way}");
        e.l.p.end();
    }
}

/// As the control, after a worker resumed the conversation and that session has ended.
#[test]
fn the_user_resumes_the_bot_after_a_worker_and_it_leads_again() {
    let e = Ended::new("bot-seat-user-after", AgentKind::Claude);
    if let Ok(new) = e.asks(&e.l.p.worker, &ASKS[0]) {
        ends(&mut e.l.p.core(), &new.id);
    }
    let new = e.l.go(e.l.pressed(e.start.clone()));
    let leads = Seen {
        seat: Some(new.clone()),
        worker_decides: false,
        new_decides: true,
    };
    assert_eq!(e.seen(Some(&new)), leads);
    e.l.p.end();
}

/// The refusal comes before anything is stored, also for a conversation that the user closed.
#[test]
fn a_refused_resume_of_a_worker_stores_nothing() {
    for state in [SessionState::Exited, SessionState::Closed] {
        let e = Ended::new(&format!("bot-seat-{state:?}"), AgentKind::Claude);
        let mut core = e.l.p.core();
        core.entries.get_mut(&e.l.p.lead).unwrap().meta.state = state;
        core.save().unwrap();
        drop(core);
        let stored = || fs::read(e.l.p.home.join("sessions.json")).unwrap();
        let before = stored();
        for ask in [
            ("resume", AgentKind::Claude, Via::PastTheHold, true, &[][..]),
            (
                "typed resume",
                AgentKind::Claude,
                Via::PastTheHold,
                false,
                &["--resume", "CONV"][..],
            ),
        ] {
            let done = e.asks(&e.l.p.worker, &ask).map(|s| s.id);
            assert_eq!(done, Err(REFUSED.into()), "{state:?} {}", ask.0);
            assert!(stored() == before, "{state:?} {}", ask.0);
        }
        e.l.p.end();
    }
}

/// The user closed the tab of the bot, and its row waits for Undo outside the list. A worker does not take it meanwhile.
#[test]
fn a_bot_that_waits_for_undo_comes_back() {
    let e = Ended::new("bot-seat-undo", AgentKind::Claude);
    let bot = &e.l.p.lead;
    let before = e.kept();
    e.l.p.core().close(bot, true, true).unwrap();
    assert!(!e.l.p.core().entries.contains_key(bot));
    for ask in [&ASKS[0], &ASKS[5]] {
        let done = e.asks(&e.l.p.worker, ask).map(|s| s.id);
        assert_eq!(done, Err(REFUSED.into()), "{}", ask.0);
    }
    e.l.p.core().close_undo(bot, 0).unwrap();
    assert_eq!(e.kept(), before);
    e.l.p.end();
}

/// The Lead of the project does not get the conversation either. It opens the bot, in a new conversation as before.
#[test]
fn the_lead_of_a_bot_still_opens_it() {
    let e = Ended::new("bot-seat-its-lead", AgentKind::Claude);
    e.l.claude_reads();
    let lead = &e.l.p.worker;
    e.l.p.choose(&e.l.p.proj, lead);
    let done = e.asks(lead, &ASKS[0]).map(|s| s.id);
    assert_eq!(done, Err(REFUSED.into()));
    let caller = e.caller(lead);
    let by = crate::team::Opener::Lead(&caller);
    let opened = crate::team::open_seat(&e.l.p.reg, &e.bot, None, None, by);
    let new = opened.unwrap().session;
    assert_eq!(e.l.p.core().seat_of(&e.bot), Some(new.id));
    assert_ne!(new.agent_session_id, e.start.resume);
    assert!(e.l.p.core().entries.contains_key(&e.l.p.lead));
    e.l.p.end();
}

/// The control: the same ended session is no bot, and the worker goes on with it, both by resume field and native args.
#[test]
fn a_worker_still_resumes_a_session_that_is_no_bot() {
    for (n, ask) in [&ASKS[0], &ASKS[5], &ASKS[7], &ASKS[12], &ASKS[13]]
        .into_iter()
        .enumerate()
    {
        let e = Ended::of(30 + n, ask);
        let mut core = e.l.p.core();
        let row = &mut core.entries.get_mut(&e.l.p.lead).unwrap().meta;
        assert_eq!(row.teammate.take(), Some(e.bot.clone()));
        drop(core);
        let new = e.asks(&e.l.p.worker, ask).unwrap();
        if ask.3 {
            assert_eq!(new.agent_session_id, e.start.resume, "{}", ask.0);
        }
        assert_eq!(new.teammate, None, "{}", ask.0);
        e.l.p.end();
    }
}

/// Earlier conversation ids (`prior_agent_session_ids`) of a bot are refused too, both structured and native.
#[test]
fn a_worker_resumes_no_earlier_conversation_of_a_bot() {
    for (kind, cases) in [
        (
            AgentKind::Claude,
            &[
                (true, &[][..]),
                (false, &["--resume", "CONV"][..]),
                (false, &["--resume=CONV"][..]),
                (false, &["-r", "CONV"][..]),
            ][..],
        ),
        (
            AgentKind::Codex,
            &[
                (true, &[][..]),
                (false, &["resume", "CONV"][..]),
                (false, &["fork", "CONV"][..]),
            ][..],
        ),
    ] {
        let mut e = Ended::new(&format!("bot-seat-earlier-{kind:?}"), kind);
        e.start = e.l.earlier();
        let count = e.l.p.core().entries.len();
        for &(resume, args) in cases {
            let ask = ("earlier", kind, Via::PastTheHold, resume, args);
            let done = e.asks(&e.l.p.worker, &ask).map(|s| s.id);
            assert_eq!(done, Err(REFUSED.into()), "{kind:?} {resume} {args:?}");
            assert_eq!(e.l.p.core().entries.len(), count);
        }
        e.l.p.end();
    }
}

/// A running bot, a start in another project folder, and approved provider args carrying a bot's id are all refused.
#[test]
fn a_worker_resumes_no_running_other_project_or_approved_bot() {
    for (kind, native) in [
        (AgentKind::Claude, &["--resume", "CONV"][..]),
        (AgentKind::Codex, &["resume", "CONV"][..]),
    ] {
        // Running bot (not ended).
        let l = Led::new(&format!("bot-seat-running-{kind:?}"), kind);
        let bot = l.p.bot();
        l.p.choose(&l.p.proj, "");
        l.p.choose(&l.second, "");
        l.p.core().entries.get_mut(&l.p.lead).unwrap().meta.teammate = Some(bot.clone());
        let start = l.start();
        let running = Ended { l, bot, start };
        let count = running.l.p.core().entries.len();
        for &(resume, args) in &[(true, &[][..]), (false, native)] {
            let ask = ("running", kind, Via::PastTheHold, resume, args);
            let done = running.asks(&running.l.p.worker, &ask).map(|s| s.id);
            // A running Codex chat keeps its own folder: that check refuses the resume first.
            let want = match (kind, resume) {
                (AgentKind::Codex, true) => "conversation is already running",
                _ => REFUSED,
            };
            assert_eq!(done, Err(want.into()), "running {kind:?} {args:?}");
            assert_eq!(running.l.p.core().entries.len(), count);
        }
        running.l.p.end();

        // Different project folder and approved provider args.
        let e = Ended::new(&format!("bot-seat-other-proj-{kind:?}"), kind);
        let conv = e.start.resume.clone().unwrap();
        let caller = e.caller(&e.l.p.worker);
        let count = e.l.p.core().entries.len();
        for (resume, args) in [
            (Some(conv.clone()), vec![]),
            (
                None,
                native.iter().map(|a| a.replace("CONV", &conv)).collect(),
            ),
        ] {
            let start = StartSession {
                kind,
                project: e.l.second.clone(),
                label: "other-proj".into(),
                model: None,
                resume,
                args,
                ..e.start.clone()
            };
            let launch = e.l.p.core().launch_as(Some(&caller), start, false).unwrap();
            let launch = launch.prepare().unwrap();
            let done =
                e.l.p
                    .core()
                    .start_granted(&caller, &launch, false)
                    .map(|s| s.id);
            assert_eq!(done, Err(REFUSED.into()), "other project {kind:?}");
            assert_eq!(e.l.p.core().entries.len(), count);
        }
        let start = StartSession {
            kind,
            label: "approved".into(),
            model: None,
            resume: None,
            args: vec![],
            ..e.start.clone()
        };
        let mut launch =
            e.l.p
                .core()
                .launch_as(Some(&caller), start, false)
                .unwrap()
                .prepare()
                .unwrap();
        launch.approved_args = native.iter().map(|a| a.replace("CONV", &conv)).collect();
        let done =
            e.l.p
                .core()
                .start_granted(&caller, &launch, false)
                .map(|s| s.id);
        assert_eq!(done, Err(REFUSED.into()), "approved {kind:?}");
        assert_eq!(e.l.p.core().entries.len(), count);
        e.l.p.end();
    }
}

/// A multi-word prompt or option value with white space around the bot's id stays allowed; a bare id is refused, and a
/// short id (< 16 chars) matches only exactly.
#[test]
fn prompt_and_option_values_mentioning_a_bot_id_stay_allowed() {
    let claude: &[&[&str]] = &[
        &["inspect CONV"],
        &["--", "inspect CONV"],
        &["say why CONV.jsonl is missing"],
        &["--append-system-prompt", "see CONV for context"],
        &["--name", "note on CONV"],
        &["... please explain why CONV failed"],
    ];
    let codex: &[&[&str]] = &[
        &["inspect CONV"],
        &["--", "inspect CONV"],
        &["resume", "other-conv", "inspect CONV"],
    ];
    for (kind, cases) in [(AgentKind::Claude, claude), (AgentKind::Codex, codex)] {
        let e = Ended::new(&format!("bot-seat-mention-{kind:?}"), kind);
        let before = e.kept();
        for &args in cases {
            let ask = ("mention", kind, Via::PastTheHold, false, args);
            let new = e.asks(&e.l.p.worker, &ask).unwrap_or_else(|err| {
                panic!("should allow {kind:?} {args:?}: {err}");
            });
            ends(&mut e.l.p.core(), &new.id);
        }
        let bare = (
            "bare",
            kind,
            Via::PastTheHold,
            false,
            &["--name", "CONV"][..],
        );
        assert_eq!(
            e.asks(&e.l.p.worker, &bare).map(|s| s.id),
            Err(REFUSED.into())
        );
        assert_eq!(e.kept(), before);
        e.l.p.end();
    }
    // The agents read an id in capitals and without dashes too, and a folder name can have a space.
    let mut e = Ended::new("bot-seat-id-forms", AgentKind::Claude);
    let id = "0b7c1f2e-5d3a-4c61-9e8f-a1b2c3d4e5f6";
    (e.l.p.core().entries.get_mut(&e.l.p.lead).unwrap().meta).prior_agent_session_ids =
        vec![id.into()];
    e.start.resume = Some(id.into());
    let forms: [&'static [&'static str]; 8] = [
        &["--resume", "0B7C1F2E-5D3A-4C61-9E8F-A1B2C3D4E5F6"],
        &["--resume=0b7c1f2e5d3a4c619e8fa1b2c3d4e5f6"],
        &["--resume", " CONV "],
        &["--resume", "/tmp/my chats/CONV.jsonl"],
        // An agent can run the first text as a command, and trims the value of an option.
        &["/resume CONV"],
        &["--", " /resume CONV now"],
        &["--resume= CONV"],
        &["-r CONV"],
    ];
    for args in forms {
        let ask = ("form", AgentKind::Claude, Via::PastTheHold, false, args);
        let done = e.asks(&e.l.p.worker, &ask).map(|s| s.id);
        assert_eq!(done, Err(REFUSED.into()), "{args:?}");
    }
    e.start.resume = Some(id.to_ascii_uppercase());
    let field = ("field", AgentKind::Claude, Via::PastTheHold, true, &[][..]);
    let done = e.asks(&e.l.p.worker, &field).map(|s| s.id);
    assert_eq!(done, Err(REFUSED.into()));
    e.l.p.end();
    let mut e = Ended::new("bot-seat-short-id", AgentKind::Claude);
    e.l.p
        .core()
        .entries
        .get_mut(&e.l.p.lead)
        .unwrap()
        .meta
        .prior_agent_session_ids = vec!["short-bot-id".into()];
    e.start.resume = Some("short-bot-id".into());
    let sub = (
        "short-sub",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--name", "pre-CONV-post"][..],
    );
    let new = e.asks(&e.l.p.worker, &sub).unwrap();
    ends(&mut e.l.p.core(), &new.id);
    let exact = (
        "short-exact",
        AgentKind::Claude,
        Via::PastTheHold,
        false,
        &["--resume", "CONV"][..],
    );
    assert_eq!(
        e.asks(&e.l.p.worker, &exact).map(|s| s.id),
        Err(REFUSED.into())
    );
    e.l.p.end();
}

/// The user's own terminal still resumes a bot with provider-native arguments too.
#[test]
fn the_user_terminal_still_resumes_a_bot_with_native_args() {
    for (kind, native) in [
        (AgentKind::Claude, &["--resume", "CONV"][..]),
        (AgentKind::Codex, &["resume", "CONV"][..]),
    ] {
        let e = Ended::new(&format!("bot-seat-term-native-{kind:?}"), kind);
        let conv = e.start.resume.clone().unwrap();
        let start = StartSession {
            kind,
            label: "user-native".into(),
            model: None,
            resume: None,
            args: native.iter().map(|a| a.replace("CONV", &conv)).collect(),
            ..e.start.clone()
        };
        let mut launch =
            e.l.p
                .core()
                .launch_as(None, start, false)
                .unwrap()
                .owner_terminal()
                .prepare()
                .unwrap();
        let new = e.l.p.core().start(&launch).unwrap();
        launch.committed = true;
        assert_eq!(new.kind, kind);
        e.l.p.end();
    }
}
