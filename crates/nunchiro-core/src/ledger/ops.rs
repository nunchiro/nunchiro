//! The ledger's requests: who asks and what they ask, and each operation, for the socket and the window alike.
use super::*;

/// Who asks (`Sessions::task_caller`).
pub(crate) struct Who {
    /// `None`: the owner with no project named, who reads every place.
    pub place: Option<PathBuf>,
    /// The lead of the place (the owner's request), or the lead this session is or works for.
    pub lead: Option<String>,
    /// The owner, or the lead's own seat: makes, staffs and closes tasks.
    pub decides: bool,
    pub session: Option<String>,
    pub name: String,
}

/// `Request::Task`, as its fields.
pub(crate) struct Ask {
    pub operation: String,
    pub id: Option<String>,
    pub text: String,
    pub accept: Vec<String>,
    pub project: Option<PathBuf>,
    pub path: Option<PathBuf>,
    pub session: Option<String>,
    pub cites: Option<String>,
    pub all: bool,
    pub level: Option<crate::team::Level>,
    pub who: Option<String>,
    pub due: Option<String>,
    pub effort: Option<String>,
    pub package: Option<package::Fill>,
    pub why: Option<String>,
    pub account: Option<String>,
    pub after: Vec<String>,
}

/// Lead structure m5 F3: the daily Digest (`task daily`: `text` is since when, ms), read by the user and the Home lead;
/// `digest-group` and `digest-shows` are the user's alone: a session is refused, so no agent moves a kind out of the
/// cards.
fn daily(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    caller: Option<&crate::grants::Caller>,
    operation: &str,
    text: &str,
) -> crate::api::Response {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let who = sessions.task_caller(caller, None)?;
    let team = crate::team::Team::open(sessions.home());
    let home_lead = who.decides
        && who
            .lead
            .as_ref()
            .is_some_and(|l| team.lead_of(None).is_some_and(|t| t.id == *l));
    if who.session.is_some() && operation != "daily" {
        return Err(
            "only the user moves a kind between a card and the Digest, or sets when the Digest \
                    shows (Settings > General > What comes to you)"
                .into(),
        );
    }
    if who.session.is_some() && !home_lead {
        return Err("only the user and the Home lead read the Digest".into());
    }
    if operation != "daily" {
        sessions.digest_set(operation, text)?;
    }
    let since = text.trim().parse::<u64>().unwrap_or(0);
    let inputs = sessions.digest_inputs();
    let tasks = Ledger::open(sessions.home()).list()?;
    Ok(crate::api::Reply::Daily {
        digest: crate::digest::build(&tasks, inputs, since),
    })
}

/// The three requests of slices g to i, for the socket and the window alike.
pub(crate) fn dispatch(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    caller: Option<&crate::grants::Caller>,
    request: crate::api::Request,
) -> crate::api::Response {
    use crate::api::Request;
    match request {
        Request::Task {
            operation, text, ..
        } if matches!(
            operation.as_str(),
            "daily" | "digest-group" | "digest-shows"
        ) =>
        {
            daily(registry, caller, &operation, &text)
        }
        Request::Task {
            operation,
            id,
            text,
            accept,
            project,
            path,
            session,
            cites,
            all,
            level,
            who,
            due,
            effort,
            package,
            why,
            account,
            after,
        } => {
            // Mockup m5 F4: a one-writer refusal of a staffing step is said in the task's room too.
            let named = matches!(operation.as_str(), "staff" | "assign" | "attach")
                .then(|| id.clone())
                .flatten();
            let r = serve(
                registry,
                caller,
                Ask {
                    operation,
                    id,
                    text,
                    accept,
                    project,
                    path,
                    session,
                    cites,
                    all,
                    level,
                    who,
                    due,
                    effort,
                    package,
                    why,
                    account,
                    after,
                },
            );
            if let (Err(e), Some(id)) = (&r, named)
                && writer_refusal(e)
                && let Ok(mut sessions) = registry.lock()
            {
                let home = sessions.home().to_path_buf();
                if let Some(t) = Ledger::open(&home)
                    .list()
                    .ok()
                    .and_then(|all| all.into_iter().find(|t| t.id == id))
                {
                    sessions.writer_refused(&t.place, e);
                }
            }
            r
        }
        Request::Note {
            operation,
            id,
            text,
            scope,
            task,
            lesson,
        } => crate::notes::serve(registry, caller, operation, id, text, scope, task, lesson),
        Request::Role {
            operation,
            role,
            name,
            why,
        } => crate::roles::serve(registry, caller, operation, role, name, why),
        _ => Err("not a ledger request".into()),
    }
}

/// One ledger request. Git is read with no lock held; the registry is locked only to ask who the caller is and what
/// each seat does now.
pub(crate) fn serve(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    caller: Option<&crate::grants::Caller>,
    ask: Ask,
) -> crate::api::Response {
    let lock = || {
        registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())
    };
    let now = crate::queue::now_ms();
    let (home, who) = {
        let sessions = lock()?;
        (
            sessions.home().to_path_buf(),
            sessions.task_caller(caller, ask.project.as_deref())?,
        )
    };
    let ledger = Ledger::open(&home);
    let decides = |what: &str| {
        if who.decides {
            Ok(())
        } else {
            Err(format!(
                "only the coordinator of a place or the user may {what} a task"
            ))
        }
    };
    let orderer = match &who.session {
        None => "the user".to_string(),
        Some(_) => who.name.clone(),
    };
    // A session reaches the tasks of its own place only.
    let mine = |t: &Task| who.place.as_ref().is_none_or(|p| *p == t.place);
    // Home view change 5: the Home lead's own seat reads every place's tasks, and nothing more.
    let team = crate::team::Team::open(&home);
    let home_lead = who.decides
        && who.session.is_some()
        && who
            .lead
            .as_ref()
            .is_some_and(|l| team.lead_of(None).is_some_and(|t| t.id == *l));
    // A task's review is never its own leader's: the place's coordinator, the task's lead, or that lead's live seat.
    let leads_it = |t: &Task, session: &str| -> Result<bool, String> {
        let sessions = lock()?;
        let coordinator = sessions.coordinator_key(&t.place);
        let keys = [coordinator.as_deref(), t.lead.as_deref()];
        Ok(keys
            .into_iter()
            .flatten()
            .any(|k| k == session || sessions.seat_of(k).as_deref() == Some(session)))
    };
    let named = |id: &Option<String>| -> Result<Task, String> {
        let id = id
            .as_deref()
            .ok_or("name the task: its id is in `nunchiro task list`")?;
        let all = ledger.list()?;
        if let Some(t) = all.iter().find(|t| t.id == id && mine(t)) {
            return Ok(t.clone());
        }
        // Look 1117 home S2-5: the Home lead sees every place's tasks, so "no task" read as a missing task. It is a
        // refusal, and says what to do instead.
        match all.iter().find(|t| t.id == id) {
            Some(t) if home_lead => Err(format!(
                "task {id} is in {}: the Home lead reads other projects' tasks; it cannot change them. Send a goal to that project's lead with nunchiro task goal --project {}",
                t.place
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                t.place.display()
            )),
            _ => Err(format!("no task {id} in this place")),
        }
    };
    // Look 1117 home S2-4: the Home lead names another project with --project to read that place's tasks (read only).
    let other = match (&ask.project, &who.place) {
        (Some(p), Some(own)) if home_lead => {
            let p = std::fs::canonicalize(p).map_err(|e| e.to_string())?;
            (p != *own).then_some(p)
        }
        _ => None,
    };
    // Project notes and design first (project_notes.rs): decisions, the roadmap card, design questions, and the
    // user's approval of a direction.
    if matches!(
        ask.operation.as_str(),
        "decide" | "roadmap" | "design-ask" | "design-approve" | "just-do-it"
    ) {
        return crate::project_notes::op(
            registry,
            &home,
            &who,
            &ask.operation,
            &ask.text,
            ask.who.as_deref(),
            &ask.accept,
        );
    }
    let changed: Vec<Task> = match ask.operation.as_str() {
        // Read only: no task is closed from here (`list` closes the merged ones of its own place).
        "list-all" => {
            if !home_lead {
                return Err("only the Home lead lists every place's tasks".into());
            }
            let mut tasks: Vec<Task> = ledger
                .list()?
                .into_iter()
                .filter(|t| ask.all || t.closed.is_none())
                .collect();
            tasks.sort_by(|a, b| a.place.cmp(&b.place));
            return Ok(crate::api::Reply::Tasks {
                tasks: views(registry, &home, tasks)?,
                place: None,
            });
        }
        // Home view change 1: the user's digest of every registered project. `text` is when the window was last
        // there (ms), for what changed since.
        // Look 1117 home S2-4: the Home lead reads it too (`nunchiro task digest`), to say which project needs the user.
        "digest" => {
            if who.session.is_some() && !home_lead {
                return Err("only the user and the Home lead read the Home digest".into());
            }
            let since = ask.text.trim().parse::<u64>().unwrap_or(0);
            let tasks = ledger.list()?;
            let sessions = lock()?;
            let (roots, facts) = sessions.digest_facts();
            // Ticket 993: both readers of the digest (the user, the Home lead) read every place's schedules.
            let failed_runs = sessions.failed_runs();
            let outbox = sessions.outbox_count(); // ticket 1002 lane 2
            let loop_cards = sessions.loop_card_count(); // ticket 1003
            drop(sessions);
            // Ticket 1003: the open loops' counts; a store that cannot be read counts as none here (`task loops` says why).
            let open = crate::loops::Loops::open(&home).list().unwrap_or_default();
            return Ok(crate::api::Reply::Digest {
                projects: digest(&tasks, roots, facts, &team, since),
                failed_runs,
                outbox,
                loops: crate::loops::counts(&open, &crate::loops::today(now)),
                loop_cards,
            });
        }
        // Ticket 1003: the open loops (`loops.rs`). The user and the Home lead read them. The user's own shell adds
        // and closes rows; the Home lead only asks, on a card, and nothing is stored or closed before the yes.
        "loops" | "promise" | "waiting" | "loop-close" => {
            let owner = who.session.is_none();
            if !owner && !home_lead {
                return Err("only the user and the Home lead reach the open loops".into());
            }
            let loops = crate::loops::Loops::open(&home);
            let text = |text: String| Ok(crate::api::Reply::Text { text });
            let session = who.session.clone().unwrap_or_default();
            return match ask.operation.as_str() {
                "loops" => {
                    let open = loops.list()?;
                    let today = crate::loops::today(now);
                    Ok(crate::api::Reply::Loops {
                        counts: crate::loops::counts(&open, &today),
                        loops: open,
                        today,
                    })
                }
                "loop-close" => {
                    let id = ask
                        .id
                        .as_deref()
                        .ok_or("name the open loop: its id is in `nunchiro task loops`")?;
                    let row = loops
                        .list()?
                        .into_iter()
                        .find(|r| r.id == id)
                        .ok_or_else(|| format!("no open loop {id}"))?;
                    let words = crate::loops::words(&row);
                    if owner {
                        loops.close(id, now)?;
                        lock()?.retire_loop_cards(id)?;
                        return text(format!("Closed open loop {id}: {words}."));
                    }
                    crate::sessions::schedules::shown_as_stored(&ask.text)?;
                    let why = Some(line(&ask.text, 300)).filter(|w| !w.is_empty());
                    lock()?.ask_loop(&session, "close", row, who.name.clone(), why)?;
                    text(format!(
                        "Asked the user to close open loop {id} ({words}). It stays open until their yes; the answer comes as a line in your room."
                    ))
                }
                kind => {
                    let source = if owner {
                        "the user"
                    } else {
                        "the user's words, heard by the Home lead"
                    };
                    let row = crate::loops::draft(
                        kind,
                        ask.who.as_deref().unwrap_or_default(),
                        &ask.text,
                        ask.due.as_deref(),
                        ask.cites.as_deref().unwrap_or(source),
                    )?;
                    let words = crate::loops::words(&row);
                    if owner {
                        let kept = loops.add(row, now)?;
                        lock()?.loops_changed();
                        return text(format!("Kept open loop {}: {words}.", kept.id));
                    }
                    if let Some(open) = loops
                        .list()?
                        .into_iter()
                        .find(|r| crate::loops::same(r, &row))
                    {
                        return text(format!(
                            "Open loop {} already holds this: {}.",
                            open.id,
                            crate::loops::words(&open)
                        ));
                    }
                    // The yes keeps the row as the card shows it: no hidden characters in its words.
                    for said in [Some(&ask.text), ask.who.as_ref(), ask.cites.as_ref()] {
                        crate::sessions::schedules::shown_as_stored(
                            said.map_or("", String::as_str),
                        )?;
                    }
                    lock()?.ask_loop(&session, "add", row, who.name.clone(), None)?;
                    text(format!(
                        "Asked the user to keep this open loop: {words}. Nothing is kept before their yes; the answer comes as a line in your room."
                    ))
                }
            };
        }
        // Home view change 4: the Home lead asks to give a project's lead a goal. It becomes the user's card; nothing
        // reaches the project before the yes.
        "goal" => {
            if !home_lead {
                return Err("only the Home lead asks to give a project's lead a goal".into());
            }
            let project = ask
                .project
                .as_deref()
                .ok_or("name the project with --project")?;
            let project = std::fs::canonicalize(project).map_err(|e| e.to_string())?;
            let name = project
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let lead = team.lead_of(Some(&project)).ok_or_else(|| {
                format!(
                    "{name} has no leader: a goal goes to a project's leader, and only the user adds one (the tree or Settings > Team)"
                )
            })?;
            // Refused, not cleaned: the card would not show hidden characters, and Send would put them in the room.
            crate::sessions::schedules::shown_as_stored(&ask.text)?;
            let text = line(&ask.text, 2000);
            if text.is_empty() {
                return Err("say the goal in a line".into());
            }
            let session = who.session.clone().unwrap_or_default();
            lock()?.ask_goal(&session, project, lead.id, who.name.clone(), text)?;
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![],
                place: None,
            });
        }
        "list" if other.is_some() => {
            let tasks = ledger
                .list()?
                .into_iter()
                .filter(|t| Some(&t.place) == other.as_ref() && (ask.all || t.closed.is_none()))
                .collect();
            return Ok(crate::api::Reply::Tasks {
                tasks: views(registry, &home, tasks)?,
                place: None,
            });
        }
        "list" => {
            // The invariant: an edit of playbook.toml made outside Settings waits for the user's card.
            // A playbook problem never fails the list: it is logged.
            if let Some(place) = who.place.as_deref()
                && let Err(e) = lock()?.playbook_check(place)
            {
                eprintln!("playbook check for {} skipped: {e}", place.display());
            }
            let mut tasks = ledger.list()?;
            // A task whose approved commit is in the project is closed here, not when its lead gets to say done
            // (real-app look 11-17: a merged task read "merge" for minutes while the lead worked on the next one).
            let mut merged = false;
            for t in tasks.iter_mut().filter(|t| mine(t)) {
                if in_project(t) {
                    *t = ledger.close(&t.id, "merged", now)?;
                    lock()?.retire_merge_card(&t.id)?;
                    crate::events::tasks(&t.place);
                    merged = true;
                }
            }
            if merged {
                crate::advance::release(registry, &home);
            }
            let tasks = tasks
                .into_iter()
                .filter(|t| mine(t) && (ask.all || t.closed.is_none()))
                .collect();
            return Ok(crate::api::Reply::Tasks {
                tasks: views(registry, &home, tasks)?,
                place: who.place.as_deref().map(|p| Place {
                    judge_found: judge_default(p),
                    ..ledger.place(p)
                }),
            });
        }
        "show" => {
            // Reading is the Home lead's in every place.
            let task = match (home_lead, ask.id.as_deref()) {
                (true, Some(id)) => ledger.list()?.into_iter().find(|t| t.id == id),
                _ => None,
            };
            let task = match task {
                Some(t) => t,
                None => named(&ask.id)?,
            };
            let package = Packages::open(&home).get(&task.id)?;
            let mut tasks = views(registry, &home, vec![task])?;
            tasks[0].package = Some(package);
            return Ok(crate::api::Reply::Tasks {
                tasks,
                place: who.place.as_deref().map(|p| ledger.place(p)),
            });
        }
        // Ticket 1095: the task's package, filled by the place's lead or the user only (threat 1: a worker seat never
        // writes the owner's quotes). `text` is the part's words or a line's number; `package` the rest.
        op if op
            .strip_prefix("package-")
            .is_some_and(|p| package::PARTS.contains(&p)) =>
        {
            decides("fill the package of")?;
            let task = named(&ask.id)?;
            if task.closed.is_some() {
                return Err(format!(
                    "task {} is closed: its package is kept as it is",
                    task.id
                ));
            }
            let fill = ask.package.clone().unwrap_or_default();
            let part = &op["package-".len()..];
            let (_, package) = Packages::open(&home).change(&task.id, |p| {
                package::apply(
                    p,
                    &home,
                    part,
                    &ask.text,
                    &fill,
                    &who.name,
                    who.session.is_none(),
                    now,
                )
            })?;
            crate::events::tasks(&task.place);
            let mut tasks = views(registry, &home, vec![task])?;
            tasks[0].package = Some(package);
            return Ok(crate::api::Reply::Tasks { tasks, place: None });
        }
        // Ticket 1095 rule 3: the first prompt `task staff` sends (`seat_up`): the package's quoted lines and background
        // go in front of it, in full, and the words are kept as the seat's brief. `session` is the seat.
        "brief" => {
            decides("brief a seat of")?;
            let task = named(&ask.id)?;
            let seat = ask.session.as_deref().ok_or("name the seat")?;
            return ledger
                .brief(&task.id, seat, &ask.text, now)
                .map(|text| crate::api::Reply::Text { text });
        }
        // A goal run (mockup lead-structure-m1 F3). The coordinator drafts the direction; the user alone sets its judge
        // and presses Start; the coordinator ends it with goal-done, which the core refuses while the judge fails.
        "direction" => {
            decides("direct")?;
            let place = who.place.clone().ok_or("no place for this session")?;
            let by = who.session.clone().unwrap_or_else(|| "user".into());
            let head = head_of(&place);
            // The commits since the user last accepted the checkout that are not exactly reviewed merges: the card
            // lists them (its Start accepts them); under act, then report, the run's end refuses them.
            let trusted = ledger.place(&place).trusted;
            // Listed up to the HEAD the card shows, read once above.
            let bad = match (&trusted, &head) {
                // A history the listing cannot read is said on the card, never shown as nothing to accept.
                (Some(t), Some(h)) => {
                    goal::unreviewed(&place, t, h, &granted_of(&ledger, &place, h)?)
                        .unwrap_or_else(|e| vec![(String::new(), e)])
                }
                _ => vec![],
            };
            let now_is = ledger.set_rule(&place, |p| {
                // With no trusted point there is nothing to check a run from: under act, then report it waits on a
                // card too, whose Start accepts the checkout as it is.
                let mut rules = p.clone();
                if trusted.is_none() || super::budget::day_out(p, now) {
                    rules.unattended = "card".into();
                }
                let mut d = goal::draft(
                    &rules,
                    &by,
                    &ask.text,
                    &ask.accept,
                    ask.due.as_deref(),
                    now,
                    &crate::usage::local_offset,
                )?;
                // Started at once (act, then report): it checks from the trusted point. A card shows the checkout as
                // it is now, and its Start accepts it.
                if d.started.is_some() {
                    d.base = trusted.clone();
                } else {
                    d.shown = head.clone();
                    d.untrusted = trusted.is_none();
                    (d.unreviewed, d.unreviewed_count) = goal::listed(&bad);
                }
                p.direction = Some(d);
                Ok(())
            })?;
            crate::events::tasks(&place);
            let Some(d) = now_is.direction.as_ref() else {
                unreachable!("set just above");
            };
            // A room line, so the window draws the card (or the report) now, and the log keeps it.
            // One statement per lock: a guard held in the `if let` would deadlock the second.
            let lead = lock()?.coordinator_key(&place);
            if let Some(lead) = lead {
                let body = format!(
                    "{} drafted a goal run's direction: \"{}\".{}",
                    who.name,
                    d.goal,
                    if d.report {
                        " It started at once (act, then report)."
                    } else {
                        " It waits for the user's Start."
                    }
                );
                lock()?.team_note(
                    &place,
                    &lead,
                    who.session.as_deref(),
                    body,
                    crate::room::TeamNote {
                        what: "direction".into(),
                        worktree: None,
                        name: None,
                        branch: None,
                        merged: None,
                        seat: None,
                    },
                );
            }
            return Ok(crate::api::Reply::Text {
                text: if d.report {
                    "The goal run starts now: the user's rules say act, then report, so this direction is posted as your report. Staff and run it."
                    .to_string()
                } else if d.untrusted && now_is.unattended == "act" {
                    "The direction waits on the user's card, though the rules say act, then report: the user has not accepted this checkout yet, so there is no point to check the run from. No seat starts before they press Start. End your turn now: their Start comes as a line in your room."
                    .to_string()
                } else {
                    "The direction waits on the user's card; no seat starts before they press Start. End your turn now: their Start comes as a line in your room."
                    .to_string()
                },
            });
        }
        // The user's way out of a run whose judge cannot pass, or a card they do not want: the direction goes.
        "direction-drop" => {
            if who.session.is_some() {
                return Err("only the user sets a goal run's judge and starts it".into());
            }
            let place = who
                .place
                .as_deref()
                .ok_or("name the project with --project")?;
            let now_is = ledger.set_rule(place, |p| {
                p.direction = None;
                Ok(())
            })?;
            crate::events::tasks(place);
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![],
                place: Some(now_is),
            });
        }
        // The user's Start of the draft they read (`id`: its `at`), with every field as the card showed it or the user
        // left it (`text` goal, `accept` done lines, `due` stop time, `why` the judge as Settings writes it).
        "direction-start" => {
            if who.session.is_some() {
                return Err("only the user sets a goal run's judge and starts it".into());
            }
            let place = who
                .place
                .as_deref()
                .ok_or("name the project with --project")?;
            let at: u64 = ask
                .id
                .as_deref()
                .and_then(|i| i.parse().ok())
                .ok_or("name the direction you read (its id, `task list --json` shows it)")?;
            let head = start_head(registry, &ledger, place, now)?;
            let now_is = ledger.set_rule(place, |p| {
                let d = p
                    .direction
                    .as_ref()
                    .filter(|d| d.waits())
                    .ok_or("no direction waits here")?;
                let rules = p.clone();
                let resolve = |j: &str| {
                    let mut probe = rules.clone();
                    rule(&mut probe, "judge", j, None)?;
                    Ok(judge_of(&probe, place))
                };
                // The window sends every field (`all`); the user's shell starts the draft as `task list` showed it.
                let (goal, done, stop, judge) = if ask.all {
                    (
                        ask.text.clone(),
                        ask.accept.clone(),
                        ask.due.clone().unwrap_or_default(),
                        ask.why.clone().unwrap_or("default".into()),
                    )
                } else {
                    (
                        d.goal.clone(),
                        d.done.clone(),
                        d.stop.clone().unwrap_or_default(),
                        d.judge.clone().unwrap_or("default".into()),
                    )
                };
                let seen = goal::Seen {
                    at,
                    goal: &goal,
                    done: &done,
                    stop: &stop,
                    judge: &judge,
                };
                if d.shown.is_none() {
                    return Err(
                        "the checkout could not be read when this card was drafted; draft again"
                            .into(),
                    );
                }
                if head != d.shown {
                    return Err("the checkout moved since this card; draft again".into());
                }
                let mut started = goal::start(d, &seen, resolve, now, &crate::usage::local_offset)?;
                // Start accepts the checkout the card showed: the trusted point moves there.
                started.base = head.clone();
                p.trusted = head.clone();
                p.direction = Some(started);
                Ok(())
            })?;
            crate::events::tasks(place);
            // The registry lock is taken twice, one statement each: a guard held in the `if let` would deadlock.
            let lead = lock()?.coordinator_key(place);
            if let (Some(lead), Some(d)) = (lead, &now_is.direction) {
                let judge = run_judge_of(&now_is, place);
                lock()?.team_note(
                    place,
                    &lead,
                    None,
                    format!(
                        "The user pressed Start. {}",
                        goal::sentence(d, judge.as_deref())
                    ),
                    crate::room::TeamNote {
                        what: "goal-start".into(),
                        worktree: None,
                        name: None,
                        branch: None,
                        merged: None,
                        seat: None,
                    },
                );
            }
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![],
                place: Some(now_is),
            });
        }
        "goal-done" => {
            decides("end the goal run of")?;
            let place = who.place.clone().ok_or("no place for this session")?;
            let rules = ledger.place(&place);
            if !rules.direction.as_ref().is_some_and(goal::Direction::runs) {
                return Err("no goal run is under way here".into());
            }
            // The judge kept with the run at its Start runs in the project's checkout, where the run's work has merged,
            // at its committed HEAD (judge.rs: sandboxed, never as the owner, refused if the checkout is dirty or the
            // run changes it). The end binds to the run read here.
            let d = rules
                .direction
                .clone()
                .ok_or("no goal run is under way here")?;
            // No judge: the coordinator's word alone ends nothing; the user ends the run on a card (or ends it here).
            let Some(judge) = run_judge_of(&rules, &place) else {
                if let Some(session) = &who.session {
                    lock()?.ask_goal_end(session, &place, &d)?;
                    return Ok(crate::api::Reply::Text {
                        text: "No judge is set for this run, so the user ends it: a card asks them now. End your turn; their answer comes as a line in your room.".into(),
                    });
                }
                ledger.set_rule(&place, |p| {
                    let now_d = p
                        .direction
                        .as_ref()
                        .ok_or("the run changed while the judge ran: nothing was ended")?;
                    p.direction = Some(goal::end(now_d, d.at, d.started, None, now)?);
                    Ok(())
                })?;
                crate::events::tasks(&place);
                return Ok(crate::api::Reply::Text {
                    text: "The goal run ended without a judge.".into(),
                });
            };
            // What the judge measures is only reviewed work: every commit since the run's start, up to the one the judge
            // runs on (read once here; the judge refuses a checkout that is not exactly it), brings in reviewed work.
            let head = crate::process::git_read(
                &place,
                &["rev-parse", "HEAD"],
                std::time::Duration::from_secs(10),
            )?;
            let commit = String::from_utf8_lossy(&head).trim().to_string();
            let granted = granted_of(&ledger, &place, &commit)?;
            goal::reviewed(
                &place,
                d.base.as_deref(),
                &commit,
                &granted,
                rules.unattended == "act",
            )?;
            let judged = {
                let name = place.file_name().unwrap_or_default().to_string_lossy();
                let log = home.join("judge").join(format!("goal-{name}.log"));
                let tree = crate::judge::Tree {
                    repo: place.clone(),
                    commit: commit.clone(),
                };
                crate::judge::run(&judge, &[tree], &home, crate::judge::LIMIT, &log)?;
                Some(commit)
            };
            ledger.set_rule(&place, |p| {
                let now_d = p
                    .direction
                    .as_ref()
                    .ok_or("the run changed while the judge ran: nothing was ended")?;
                p.direction = Some(goal::end(now_d, d.at, d.started, judged.clone(), now)?);
                Ok(())
            })?;
            crate::events::tasks(&place);
            return Ok(crate::api::Reply::Text {
                text: format!(
                    "The goal run is done: the judge passed on {}. Report it to the user in a few lines.",
                    judged
                        .as_deref()
                        .map(|c| &c[..c.len().min(12)])
                        .unwrap_or_default()
                ),
            });
        }
        // The user's rules for this place (Settings > Team > How this place works). The invariant: an agent never
        // changes them, so a session's request is refused before anything is read.
        op @ ("main-ask" | "coordinator" | "judge" | "review-paths" | "unattended" | "heavy"
        | "small-fixes" | "reviewer-family" | "turn-budget" | "context-handover"
        | "run-budget" | "day-budget" | "playbook-file") => {
            if who.session.is_some() {
                return Err(RULES_USER_ONLY.into());
            }
            let place = who
                .place
                .as_deref()
                .ok_or("name the project with --project")?;
            // "Open as file": the file is written from the rules in force when it is not there yet.
            if op == "playbook-file" {
                let now_is = ledger.place(place);
                if !crate::playbook::path(place).exists() {
                    crate::playbook::written(place, &now_is);
                }
                return Ok(crate::api::Reply::Text {
                    text: crate::playbook::path(place).display().to_string(),
                });
            }
            let text = ask.text.trim();
            // The coordinator: a session of this place, or none. The live seat of the place's lead bot is no stored
            // session: the lead bot coordinates when none is named, so its seat clears the choice.
            let coordinator = if op == "coordinator" {
                let sessions = lock()?;
                let team = crate::team::Team::open(&home);
                let lead = team.lead_of(team.place(place).as_deref()).map(|t| t.id);
                match text {
                    "" => None,
                    id if lead.is_some_and(|l| sessions.seat_of(&l).as_deref() == Some(id)) => None,
                    id if sessions.session_place(id)? == place => Some(id.to_string()),
                    _ => return Err("that session works in another project".into()),
                }
            } else {
                None
            };
            // A place's first coordinator: the user accepts the checkout as it is, and a goal run's end checks the commits
            // after it. Later, only a card's Start (after it listed the commits) moves the point.
            let head = (op == "coordinator").then(|| head_of(place)).flatten();
            let now_is = ledger.set_rule(place, |p| {
                if op == "coordinator" {
                    p.coordinator_gone = None;
                    p.trusted = p.trusted.take().or(head.clone());
                }
                rule(p, op, text, coordinator)
            })?;
            // The user sets a rule here: the core looks at the checkout now (a remote on a host, its branch).
            owner_saw(&ledger, place);
            crate::events::tasks(place);
            let lead = lock()?.coordinator_key(place);
            // Naming a coordinator gives it every open task of the place, however the role got here (a move, an
            // Undo, a pass through none, a closed session).
            if op == "coordinator"
                && let Some(to) = lead.as_deref()
            {
                ledger.rekey(place, to)?;
            }
            if let Some(lead) = lead {
                let name = place.file_name().unwrap_or_default().to_string_lossy();
                let body = if op == "coordinator" {
                    coordinator_line(&name, &now_is, place)
                } else {
                    format!(
                        "The user changed a rule here. {}",
                        rule_sentences(&now_is, place)
                    )
                };
                lock()?.team_note(
                    place,
                    &lead,
                    None,
                    body,
                    crate::room::TeamNote {
                        what: op.into(),
                        worktree: None,
                        name: None,
                        branch: None,
                        merged: None,
                        seat: None,
                    },
                );
            }
            // The coordinator is no rule of the file: naming one leaves the project's files alone.
            if op != "coordinator" {
                crate::playbook::written(place, &now_is);
            }
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![],
                place: Some(now_is),
            });
        }
        // Slice i: the user's choices for this place (`text`): `way` solo|team|strict, `grant` ask|edits. The
        // place's lead hears a new way in the room.
        op @ ("way" | "grant" | "auto" | "account" | "merge-ask") => {
            if who.session.is_some() && op == "account" {
                return Err("only the user sets the account a place's seats start on (`nunchiro task account <label> --project DIR` in the user's shell, or Settings > Team)".into());
            }
            if who.session.is_some() {
                return Err(
                    "only the user sets a place's way of working and what its seats may do".into(),
                );
            }
            let place = who
                .place
                .as_deref()
                .ok_or("name the project with --project")?;
            let now_is = match op {
                "way" => ledger.set_place(place, Some(ask.text.trim()), None, None)?,
                "grant" => ledger.set_place(place, None, Some(ask.text.trim()), None)?,
                "account" => ledger.set_account(place, known_account(&home, ask.text.trim())?)?,
                "merge-ask" => ledger.set_ask_merge(
                    place,
                    match ask.text.trim() {
                        "on" => true,
                        "off" => false,
                        _ => return Err("asking before merging task work is on or off".into()),
                    },
                )?,
                _ => {
                    let on = match ask.text.trim() {
                        "on" => true,
                        "off" => false,
                        _ => return Err("auto-advance is on or off".into()),
                    };
                    ledger.set_place(place, None, None, Some(on))?
                }
            };
            owner_saw(&ledger, place);
            crate::events::tasks(place);
            if let Some(lead) = who.lead.as_ref() {
                let body = if op == "way" {
                    format!(
                        "The user set the way of working here to {} (`nunchiro skill get orchestration --file levels.md`).",
                        now_is.way
                    )
                } else if op == "auto" {
                    crate::advance::auto_line(now_is.auto)
                } else if op == "merge-ask" {
                    if now_is.ask_merge {
                        "The user wants a merge card again before task work merges here: `nunchiro task ask-merge <id>` asks them.".to_string()
                    } else {
                        "The user lets reviewed task work merge into your working branch here without a card: `nunchiro task ask-merge <id>` then tells you to merge it. The default branch follows the user's \"Into main: ask me\" rule.".to_string()
                    }
                } else if op == "account" {
                    match &now_is.account {
                        Some(label) => format!(
                            "The user set seats here to start on the account {label} (`nunchiro task staff` uses it unless --account names another)."
                        ),
                        None => "The user set seats here to start on your own account.".to_string(),
                    }
                } else if now_is.seats == "edits" {
                    "The user lets seats here edit files in their worktree without asking; commands still ask.".to_string()
                } else {
                    "The user wants seats here to ask before each edit and command.".to_string()
                };
                lock()?.team_note(
                    place,
                    lead,
                    None,
                    body,
                    crate::room::TeamNote {
                        what: op.into(),
                        worktree: None,
                        // Ticket 1081: the window says "Auto-advance is now on" from it.
                        name: (op == "auto").then(|| if now_is.auto { "on" } else { "off" }.into()),
                        branch: None,
                        merged: None,
                        seat: None,
                    },
                );
            }
            crate::playbook::written(place, &now_is);
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![],
                place: Some(now_is),
            });
        }
        "new" => {
            decides("make")?;
            let place = who
                .place
                .as_deref()
                .ok_or("name the project with --project")?;
            ledger.check_new_after(place, &ask.after)?;
            let (task, _) = ledger.make(
                place,
                who.lead.as_deref(),
                &ask.text,
                &ask.accept,
                false,
                now,
            )?;
            if ask.after.is_empty() {
                vec![task]
            } else {
                vec![ledger.set_after(&task.id, &ask.after, &orderer, now)?]
            }
        }
        // What a task waits for, set as a whole; none clears it. The lead of the place and the user.
        "after" => {
            decides("change the order of")?;
            let task = named(&ask.id)?;
            let was = blockers(&task, &ledger.list()?);
            let set = ledger.set_after(&task.id, &ask.after, &orderer, now)?;
            // The user's Start anyway or Stop waiting: the lead hears which wait the user ended.
            let ended: Vec<String> = was
                .iter()
                .filter(|b| !set.after.contains(&b.id))
                .map(|b| {
                    format!(
                        "The owner let \"{}\" start without waiting for \"{}\".",
                        set.title, b.title
                    )
                })
                .collect();
            if let (None, Some(lead), false) = (&who.session, &who.lead, ended.is_empty()) {
                lock()?.team_note(
                    &set.place,
                    lead,
                    None,
                    ended.join(" "),
                    crate::room::TeamNote {
                        what: "after".into(),
                        worktree: None,
                        name: None,
                        branch: None,
                        merged: None,
                        seat: None,
                    },
                );
            }
            vec![set]
        }
        "attach" => {
            decides("staff")?;
            let task = named(&ask.id)?;
            let path = ask.path.as_deref().ok_or("requires --path")?;
            let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
            // Only a worktree this core manages for the task's own project.
            if lock()?
                .recorded_worktree(&path)
                .is_none_or(|w| w.project != task.place || w.missing)
            {
                return Err("not a worktree of this task's project".into());
            }
            // One writer per task: a worktree whose live writer would join the task's own is refused.
            {
                let sessions = lock()?;
                let live = |s: &str| sessions.seat_now(s).live;
                let brings = ledger.of_worktree(&path).is_some_and(|from| {
                    from.id != task.id
                        && from.seats.iter().any(|s| {
                            s.writes
                                && s.worktree.as_deref() == Some(path.as_path())
                                && live(&s.session)
                        })
                });
                if brings {
                    one_writer(&task, &live)?;
                }
            }
            vec![ledger.attach(&task.id, &path, now)?]
        }
        "assign" => {
            decides("staff")?;
            let task = named(&ask.id)?;
            goal::seat_gate(&ledger.place(&task.place), now)?;
            let session = ask.session.as_deref().ok_or("requires a session id")?;
            let (label, cwd) = lock()?.seat_place(session, &task.place)?;
            // A seat is read-only only when its launch is, or when the core staffed it from a role that does not write:
            // never by its name alone. One already seated keeps the flag its start recorded.
            let read_only =
                lock()?.seat_read_only(&task, session, &label, now, who.session.as_deref());
            let writes = crate::roles::of(&home, &label).1 || !read_only;
            if !writes && leads_it(&task, session)? {
                return Err(format!(
                    "session {session} is the place's coordinator or the task's lead: its review would be its own; another session reviews it"
                ));
            }
            // A writer started by hand and assigned waits with its task as a staffed one does.
            if writes {
                let waits = blockers(&task, &ledger.list()?);
                if !waits.is_empty() {
                    return Err(not_started(&task, &waits));
                }
            }
            let worktree = task.worktrees.iter().find(|w| **w == cwd).cloned();
            // The running seats, and the bot and model family the core knows the session as (what the track record
            // counts), read in one lock. One writer per task: the record refuses a second live writer (`Ledger::seat_as`).
            let (running, known) = super::record::seat_facts(&*lock()?, &task, session);
            let seated = ledger.seat_as(
                &task.id,
                session,
                &label,
                worktree.as_deref(),
                now,
                &|s| running.contains(s),
                read_only,
                known,
            )?;
            // Look v9 B N-S3-6: the level `staff` opened the seat at, so its rows show the bars and what it runs.
            lock()?.seated(session, ask.level)?;
            vec![kept_kind(&ledger, &mut *lock()?, session, seated)?]
        }
        verdict @ ("pass" | "changes") => {
            // The task is named, or it is the one the calling seat sits on.
            let task = match (&ask.id, &who.session) {
                (None, Some(session)) => ledger
                    .of_seat(session)
                    .filter(|t| mine(t))
                    .ok_or("this session is no seat of a task of its place; name the task")?,
                _ => named(&ask.id)?,
            };
            // A review is a reviewer's: the user, or a seat of this task that does not write. Never the builder's own.
            let by = match &who.session {
                None => "user".to_string(),
                Some(session) => {
                    let seat = task.seats.iter().find(|s| s.session == *session);
                    if seat.is_none_or(|s| s.writes || super::record::own_work_now(&task, s, &lock))
                    {
                        return Err(format!(
                            "only a reviewer seat of task {} that is not the bot that wrote it reviews it (a \
                             read-only seat: `nunchiro task staff <id> Reviewer` starts one)",
                            task.id
                        ));
                    }
                    session.clone()
                }
            };
            let lead = who.session.is_some() && leads_it(&task, &by)?;
            if lead {
                return Err("this session is the place's coordinator or the task's lead: its review would be its own; another session reviews it".into());
            }
            // Read now, with no lock: the review speaks for exactly these files.
            let revision = revision_of(&task).ok_or(
                "the task's files cannot be read as one revision now: no review can bind to them",
            )?;
            vec![ledger.review(
                &task.id,
                Review {
                    revision,
                    pass: verdict == "pass",
                    note: ask.text.clone(),
                    by,
                    name: who.name.clone(),
                    at: now,
                    // Recorded as it was at the pass (a leader's own pass is refused above).
                    lead,
                },
            )?]
        }
        "learn" => {
            // The merge card shows the lesson and its yes keeps it: no hidden characters.
            for said in [Some(&ask.text), ask.cites.as_ref()] {
                crate::sessions::schedules::shown_as_stored(said.map_or("", String::as_str))?;
            }
            // A lesson is proposed by who learned it: a seat of the task (the task named or its own), or its lead.
            let task = match (&ask.id, &who.session) {
                (None, Some(session)) => ledger
                    .of_seat(session)
                    .filter(|t| mine(t))
                    .ok_or("this session is no seat of a task of its place; name the task")?,
                _ => named(&ask.id)?,
            };
            let seat = who
                .session
                .as_ref()
                .and_then(|s| task.seats.iter().find(|x| x.session == *s));
            let (name, role) = match seat {
                // A seat started by `task staff` is already named by its role ("Builder · tax").
                Some(seat)
                    if seat
                        .name
                        .to_lowercase()
                        .starts_with(&format!("{} ·", seat.role)) =>
                {
                    (seat.name.clone(), seat.role.clone())
                }
                Some(seat) => (
                    format!("{} · {}", cap(&seat.role), seat.name),
                    seat.role.clone(),
                ),
                None if who.decides && who.session.is_some() => {
                    (format!("Lead · {}", who.name), "lead".to_string())
                }
                None if who.decides => ("the user".to_string(), "lead".to_string()),
                None => return Err("only a seat of the task or its lead proposes a lesson".into()),
            };
            vec![ledger.learn(
                &task.id,
                Lesson {
                    text: ask.text.clone(),
                    name,
                    role,
                    cites: ask.cites.clone(),
                    at: now,
                },
            )?]
        }
        "merge" => {
            decides("ask to merge")?;
            let task = named(&ask.id)?;
            if task.worktrees.is_empty() {
                return Err("this task uses no worktree: there is nothing to merge (close it with `task done`)".into());
            }
            // Never a card for files no review saw: the state is read now, from the files as they are.
            let mut view = views(registry, &home, vec![task])?.remove(0);
            // A no-card yes is said again only while the user's rules still give that route here (the checkout may be on
            // another branch now): otherwise it goes, and the rules in force decide afresh.
            let mut stored_into_main = false; // as that same read saw it, for the words of the line said again
            if let Some(MergeOk {
                into: Some(into),
                pr,
                ..
            }) = &view.task.merge
            {
                let rules = ledger.place(&view.task.place);
                let stored = if *pr {
                    Route::PullRequest(into.clone())
                } else {
                    Route::Merge(into.clone())
                };
                let (now, main, _) = route_here(&ledger, &rules, &view.task.place);
                stored_into_main = main;
                if now != stored {
                    ledger.merge_no(&view.task.id, crate::queue::now_ms())?;
                    view = views(registry, &home, vec![named(&ask.id)?])?.remove(0);
                }
            }
            // The user's required review paths, whatever the way: work that touches one merges only after a passed
            // review of these very files, on every route.
            let required = ledger.place(&view.task.place).review_paths;
            if !matches!(view.state.as_str(), "approved" | "merge")
                && let Some(file) = touched(&view.task, &required).into_iter().next()
            {
                return Err(format!(
                    "task {} touches {file}, under a required review path: a Reviewer must pass these files first, whatever the way",
                    view.task.id
                ));
            }
            // A passed review counts only when its reviewer did not lead the task when it passed (as recorded then).
            if view.task.review.as_ref().is_some_and(|r| r.pass && r.lead) {
                return Err(format!(
                    "task {}'s review was by the place's coordinator or the task's lead: its review would be its own; another session reviews it",
                    view.task.id
                ));
            }
            if !matches!(view.state.as_str(), "approved" | "merge") {
                let why = if view.stale {
                    ", the files changed after the review"
                } else {
                    ""
                };
                return Err(format!(
                    "task {} is not approved for the files as they are now (state: {}{why}): have it reviewed \
                     first (`nunchiro task pass` by its reviewer seat)",
                    view.task.id, view.state
                ));
            }
            if view.state == "merge" {
                // A no-card yes of the user's rules says its route again (the pull request one included).
                if let Some(MergeOk {
                    into: Some(into),
                    pr,
                    revision,
                    ..
                }) = &view.task.merge
                {
                    let route = if *pr {
                        Route::PullRequest(into.clone())
                    } else {
                        Route::Merge(into.clone())
                    };
                    if let Some(line) = route_line(&route, stored_into_main, &view.task, revision) {
                        return Ok(crate::api::Reply::Text { text: line });
                    }
                }
                return Err(format!(
                    "the user already said yes to merging task {} at these files: merge it now",
                    view.task.id
                ));
            }
            let revision = view
                .task
                .review
                .as_ref()
                .map(|r| r.revision.clone())
                .unwrap_or_default();
            // The yes names commits: a reviewed worktree with uncommitted files has nothing exact to merge.
            if revision.contains('+') {
                return Err(format!(
                    "task {} was reviewed with uncommitted files: commit them, have that commit reviewed, then ask \
                     again (the user's yes names the exact commit to merge)",
                    view.task.id
                ));
            }
            // The review passed above, whatever the way: so every required review path is reviewed too.
            let reason = match ruled(&ledger, &home, &view.task, &revision, now)? {
                Ruled::Line(text) => {
                    // The yes is stored. A card that was asked only for want of a judge or a host would now say what
                    // is no longer true: it goes. Not taken away (the registry or its store failed): the yes stands,
                    // the card stays with its old words, and a yes on it is the user's own for this same commit.
                    if let Err(e) =
                        lock().and_then(|mut s| s.retire_reasoned_merge_card(&view.task))
                    {
                        eprintln!("task {}: its merge card stays: {e}", view.task.id);
                    }
                    return Ok(crate::api::Reply::Text { text });
                }
                Ruled::Card { reason } => reason,
            };
            let session = who.session.clone().unwrap_or_default();
            lock()?.ask_merge(&session, &view.task, &revision, reason)?;
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![view],
                place: None,
            });
        }
        // Slice i: what to start for a seat of `text` (a role's name) on this task. The caller then sends the start
        // itself, so every start check holds; the seat is recorded there by its name.
        "staff" => {
            decides("staff")?;
            return staff_asked(
                registry,
                &home,
                &named(&ask.id)?,
                &ask,
                who.session.as_deref(),
            );
        }
        how @ ("done" | "drop") => {
            decides("close")?;
            let task = named(&ask.id)?;
            let closed = ledger.close(
                &task.id,
                if how == "done" { "done" } else { "dropped" },
                now,
            )?;
            lock()?.retire_merge_card(&closed.id)?;
            // Its waiters' lead hears it now, not at the next pass.
            crate::advance::release(registry, &home);
            vec![closed]
        }
        _ => return Err("unknown task operation".into()),
    };
    for task in &changed {
        crate::events::tasks(&task.place);
    }
    Ok(crate::api::Reply::Tasks {
        tasks: views(registry, &home, changed)?,
        place: None,
    })
}

fn cap(word: &str) -> String {
    let mut c = word.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// The checkout's HEAD a Start binds to. A Start on a day that used its budget would stop at once: the day's card
/// comes first, and the Start is refused.
fn start_head(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    ledger: &Ledger,
    place: &Path,
    now: u64,
) -> Result<Option<String>, String> {
    if !super::budget::day_out(&ledger.place(place), now) {
        return Ok(head_of(place));
    }
    registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .budget_day_card(place);
    Err(super::budget::DAY_OUT_START.into())
}

/// Every commit a yes let merge into the branch `place`'s checkout is on, whose `tip` the caller read (each task keeps
/// its own): the user's yes on a card counts on any branch, a no-card yes of the rules only on the branch it named. A
/// yes for the working branch ("Task work: ask me" is off by default) has no judge behind it, so its commit merged
/// into main is no reviewed work there. With a checkout that is not on a branch at `tip` (detached, or moved since
/// `tip` was read) no rules' yes counts.
pub(super) fn granted_of(ledger: &Ledger, place: &Path, tip: &str) -> Result<Vec<String>, String> {
    let here = super::checkout::branch_at(place, tip);
    Ok(ledger
        .list()?
        .into_iter()
        .filter(|t| t.place == place)
        .flat_map(|t| {
            let ruled = t.granted_into.into_iter();
            let ruled = ruled.filter(|(_, into)| here.as_ref() == Some(into));
            t.granted.into_iter().chain(ruled.map(|(c, _)| c))
        })
        .collect())
}

/// The project checkout's HEAD commit; `None` when it has none or does not read.
fn head_of(project: &Path) -> Option<String> {
    crate::process::git_read(
        project,
        &["rev-parse", "HEAD"],
        std::time::Duration::from_secs(10),
    )
    .ok()
    .map(|o| String::from_utf8_lossy(&o).trim().to_string())
    .filter(|c| !c.is_empty())
}

pub(super) use super::checkout::checkout_branch;
#[cfg(test)]
pub(super) use super::checkout::working_branch;
use super::checkout::{current_branch, default_by_name};

/// The user set a rule for `place` (a rule command, or the playbook file applied from its card): the core looks at
/// the checkout now. It remembers a remote on a host (`seen_remotes`) and, the first time, the branch the checkout is
/// on (`checkout_branch`'s `remembered`). Not remembered (a detached HEAD, a failed write): the default branch stays
/// in doubt, which keeps the card, and the next rule the user sets tries again.
pub(crate) fn owner_saw(ledger: &Ledger, place: &Path) {
    seen_remotes(ledger, place);
    if ledger.home_branch(place).is_none()
        && let Some(branch) = current_branch(place)
        && let Err(e) = ledger.remember_branch(place, &branch)
    {
        eprintln!(
            "ledger: the branch of {} was not remembered: {e}",
            place.display()
        );
    }
}

pub(super) use super::remotes::{Remotes, remotes};

/// The remotes of `place` as git reads them now, with the core's memory kept: a remote on a host is remembered
/// (`Ledger::see_host`), and only that: a read that failed is careful for this pass (`Remotes::host`) and stores
/// nothing. Not remembered (the write failed): this pass is on the host's route all the same, and the next read of a
/// hosted remote stores it. Called at every merge ask and whenever the user's rules for the place are set.
pub(crate) fn seen_remotes(ledger: &Ledger, place: &Path) -> Remotes {
    let now = remotes(place);
    if now == Remotes::Hosted
        && let Err(e) = ledger.see_host(place)
    {
        eprintln!(
            "ledger: the hosted remote of {} was not remembered: {e}",
            place.display()
        );
    }
    now
}

/// Where reviewed work goes in `place`, by the user's rules (`merge_route`) and its remotes, from one read of the
/// checkout: the route, whether its branch is the default one, and, with the card, why the card is asked though the
/// rules asked for none (`OwnerAsk::Merge`). A caller takes the flag from here and never reads the branch again for
/// the same decision: a checkout that moves between two reads would give a route into main with the flag of a
/// working branch, and the judge would be skipped.
fn route_here(ledger: &Ledger, rules: &Place, place: &Path) -> (Route, bool, Option<&'static str>) {
    let branch = checkout_branch(place, ledger.home_branch(place).as_deref());
    let main = branch.as_ref().is_some_and(|(_, main)| *main);
    let hosted = seen_remotes(ledger, place).host();
    match merge_route(rules, branch, hosted) {
        // A project the core has seen with a remote on a host never merges into its default branch locally by the
        // rules: a session can remove that remote or turn it into a folder. The user's card, whose yes is the way.
        Route::Merge(_) if main && ledger.host_seen(place) => {
            (Route::Card, main, Some("host_gone"))
        }
        route => (route, main, None),
    }
}

/// What the user's merge rules give a reviewed task.
enum Ruled {
    /// No card: the yes is stored, and this line tells the coordinator the route.
    Line(String),
    /// The user's card. `reason`: the rules asked for no card into main, and the card says why it is asked all the
    /// same (`no_judge`, `host_gone`).
    Card { reason: Option<&'static str> },
}

/// The user's two merge rules for `task`, reviewed at `revision`: "Task work: ask me" for the coordinator's working
/// branch, "Into main: ask me" for the default branch. With no card the review still had to pass (the caller's
/// check), and into main the user's judge too.
fn ruled(
    ledger: &Ledger,
    home: &Path,
    task: &Task,
    revision: &str,
    now: u64,
) -> Result<Ruled, String> {
    let rules = ledger.place(&task.place);
    // One read of the checkout gives the route and whether it goes into the default branch.
    let (route, into_main, reason) = route_here(ledger, &rules, &task.place);
    let Some(line) = route_line(&route, into_main, task, revision) else {
        return Ok(Ruled::Card { reason });
    };
    let (into, pr) = match &route {
        Route::Merge(b) => (b.clone(), false),
        Route::PullRequest(b) => (b.clone(), true),
        Route::Card => unreachable!("a card has no line"),
    };
    if into_main {
        // Into main with no card only behind a check that depends on no model: with no judge (none set, and no test
        // command committed on the branch the work goes into) the user's card stays, on either route, and says why.
        let Some(judge) = judge_on(&rules, &task.place, &into) else {
            return Ok(Ruled::Card {
                reason: Some("no_judge"),
            });
        };
        // The core runs the user's judge on the reviewed files first: in each worktree at exactly its reviewed
        // commit, sandboxed, never as the owner (judge.rs); files that moved while it ran are no longer the ones the
        // review and the judge saw.
        judge_task(home, task, &judge, revision)?;
        if revision_of(task).as_deref() != Some(revision) {
            // After the judge ran (only its log is written): no yes is stored and no note says it passed, so nothing
            // may merge. The files are not the reviewed ones any more: the next pass is a new review of them and a
            // new ask, which runs the judge again.
            return Err(format!(
                "task {}'s files changed while the judge ran: nothing was merged; have them reviewed again",
                task.id
            ));
        }
    }
    // The judge may have run for minutes: the rules and the checkout are read again, and only the route they still
    // give is stored. Changed to the card, the card is raised; changed to another route, the coordinator asks again.
    let rules_now = ledger.place(&task.place);
    let (route_now, main_now, reason_now) = route_here(ledger, &rules_now, &task.place);
    // The same route means the same branch, the same default-branch flag and the same judge as the one that ran.
    if route_now == route && main_now == into_main && rules_now.judge == rules.judge {
        // After the judge ran (only its log is written). Failing, no yes is stored and no note says it passed, so
        // nothing may merge and the coordinator hears the error; its next ask runs the judge again.
        ledger.merge_granted(&task.id, revision, &into, pr, &rules_now, now)?;
        // The note only once the yes is stored: "Judge passed" never stands for a pass that let nothing merge. The
        // note is best effort (project_notes logs a failed write); the yes does not depend on it.
        if into_main {
            let line = format!("Judge passed · {}", task.title);
            crate::project_notes::progress(home, &task.place, &line, "core", false);
        }
        crate::events::tasks(&task.place);
        return Ok(Ruled::Line(line));
    }
    if route_now != Route::Card {
        // After the judge ran (only its log is written): no yes is stored and no note says it passed. The next ask
        // reads the rules and the checkout in force then, and runs the judge again.
        return Err(format!(
            "the user's rules or the checkout changed while the judge ran: nothing was merged; ask to merge task {} again",
            task.id
        ));
    }
    Ok(Ruled::Card { reason: reason_now })
}

/// The no-card line of `route` for `task`. Into the default branch of a repository whose remotes are all folders on
/// this Mac the merge stays local, so the line also says never to push.
fn route_line(route: &Route, into_main: bool, task: &Task, revision: &str) -> Option<String> {
    let line = route.line(&task.id, &task.title, revision)?;
    Some(match route {
        Route::Merge(branch) if into_main && remotes(&task.place) == Remotes::Local => {
            format!(
                "{line} The remote here is a folder on this Mac, no pull-request host: the merge stays local, never push {branch}."
            )
        }
        _ => line,
    })
}

/// Where reviewed task work goes, by the user's rules.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Route {
    /// The user's card first.
    Card,
    /// Merged locally into this branch, with no card.
    Merge(String),
    /// Into this default branch through a pull request and its green checks, with no card; never a direct push.
    PullRequest(String),
}

/// The route for a checkout on `branch` (`(name, default)`, `None` when unreadable): the working branch follows "Task
/// work: ask me", the default branch "Into main: ask me". A repository with a remote on a host (`remotes`) changes its
/// default branch only through a pull request.
pub(super) fn merge_route(p: &Place, branch: Option<(String, bool)>, remote: bool) -> Route {
    match branch {
        Some((b, false)) if !p.ask_merge => Route::Merge(b),
        Some((b, true)) if !p.ask_main && remote => Route::PullRequest(b),
        Some((b, true)) if !p.ask_main => Route::Merge(b),
        _ => Route::Card,
    }
}

impl Route {
    /// What the coordinator is told when no card is needed; `None` for the card.
    pub(super) fn line(&self, task: &str, title: &str, revision: &str) -> Option<String> {
        Some(match self {
            Route::Card => return None,
            Route::Merge(branch) => format!(
                "No card needed: the user's rules here let reviewed task work merge into {branch}. Merge task {task} \
                 ({title}) now into {branch}, exactly the reviewed commit as a merge commit (`git merge --no-ff {revision}`), with the message \
                 \"Merge task {task}: {title}\"."
            ),
            Route::PullRequest(branch) => format!(
                "No card needed: the user's rules here let reviewed work go into {branch}, through a pull request. Open a \
                 pull request of exactly the reviewed commit {revision} into {branch}, titled \"{title}\", and merge it \
                 only once its required checks are green. Never push to {branch} directly."
            ),
        })
    }
}

/// The task's changed files (each worktree since where it left the project's checkout) that fall under `paths`.
pub(super) fn touched(task: &Task, paths: &[String]) -> Vec<String> {
    if paths.is_empty() {
        return vec![];
    }
    changed(task)
        .into_iter()
        .filter(|f| under(f, paths))
        .collect()
}

/// The task's changed files: each worktree since where it left the project's checkout.
pub(super) fn changed(task: &Task) -> Vec<String> {
    let read = |dir: &Path, args: &[&str]| {
        crate::process::git_read(dir, args, std::time::Duration::from_secs(10))
            .ok()
            .map(|o| String::from_utf8_lossy(&o).into_owned())
    };
    let Some(base) = read(&task.place, &["rev-parse", "HEAD"]).map(|b| b.trim().to_string()) else {
        return vec![];
    };
    task.worktrees
        .iter()
        .filter_map(|w| read(w, &["diff", "--name-only", &format!("{base}...HEAD")]))
        .flat_map(|out| out.lines().map(String::from).collect::<Vec<_>>())
        .collect()
}

/// Whether `file` (repo-relative) is one of `paths` or inside one.
pub(crate) fn under(file: &str, paths: &[String]) -> bool {
    paths.iter().any(|p| {
        let p = p.trim_end_matches('/');
        file == p
            || file
                .strip_prefix(p)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// The user's judge on `task`'s worktrees, each at its reviewed commit: `revision` names one commit per worktree, in
/// their order (`revision_of`). The commits come from the review, never from what is checked out when this runs: the
/// judge refuses a tree that is anywhere else (judge.rs), so what passes is what the review saw. Its output is in
/// `judge/<task>.log`.
pub(super) fn judge_task(
    home: &Path,
    task: &Task,
    judge: &str,
    revision: &str,
) -> Result<(), String> {
    let commits: Vec<&str> = revision.split_whitespace().collect();
    if commits.len() != task.worktrees.len() {
        return Err(format!(
            "task {}'s review names {} commits for {} worktrees: nothing was judged; have it reviewed again",
            task.id,
            commits.len(),
            task.worktrees.len()
        ));
    }
    let trees: Vec<_> = task
        .worktrees
        .iter()
        .zip(commits)
        .map(|(w, commit)| crate::judge::Tree {
            repo: w.clone(),
            commit: commit.to_string(),
        })
        .collect();
    let log = home.join("judge").join(format!("{}.log", task.id));
    crate::judge::run(judge, &trees, home, crate::judge::LIMIT, &log)
}

/// `task staff`: the seat the caller asked for, on the role's own agent.
fn staff_asked(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
    ask: &Ask,
    by: Option<&str>,
) -> crate::api::Response {
    staff_plan(
        registry,
        home,
        task,
        &ask.text,
        ask.path.clone(),
        ask.level,
        ask.effort.clone(),
        ask.account.clone(),
        None,
        by,
    )
}

/// The agent the seated session started as, kept on its seat (`Ledger::seat_kind`) and in the task returned.
fn kept_kind(
    ledger: &Ledger,
    sessions: &mut crate::sessions::Sessions,
    session: &str,
    mut seated: Task,
) -> Result<Task, String> {
    if let Ok(kind) = sessions.session_of(session).map(|s| s.kind) {
        ledger.seat_kind(session, kind)?;
        for s in seated.seats.iter_mut().filter(|s| s.session == session) {
            s.kind = Some(kind);
        }
    }
    Ok(seated)
}

/// The room line a session gets when the user names it the coordinator: its place, the rules and where to start. The
/// turn budget joins it with the turnover that acts on it.
pub(crate) fn coordinator_line(name: &str, p: &Place, project: &Path) -> String {
    let budget = crate::team::turnover::budget_line(Some(p.turn_budget).filter(|b| *b > 0))
        .map(|l| format!(" {l}"))
        .unwrap_or_default();
    format!(
        "The user made this session the coordinator of {name}. {}{budget} Run `nunchiro task list` first.",
        rule_sentences(p, project)
    )
}

/// The one refusal of every rule a session asks to change: the invariant.
pub(crate) const RULES_USER_ONLY: &str = "only the user changes this place's rules (Settings > Team > How this place works); an agent cannot change them";

/// One rule of `p` from the user's words, checked. `coordinator` is the session `ops` already checked for that op.
pub(crate) fn rule(
    p: &mut Place,
    op: &str,
    text: &str,
    coordinator: Option<String>,
) -> Result<(), String> {
    let on_off = |what: &str| match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("{what} is on or off")),
    };
    match op {
        "main-ask" => p.ask_main = on_off("asking before merging into main")?,
        "small-fixes" => p.small_fixes = on_off("small fixes")?,
        "heavy" => {
            p.one_heavy = match text {
                "one" => true,
                "auto" => false,
                _ => return Err("heavy work on this Mac is auto or one".into()),
            }
        }
        "reviewer-family" => p.reviewer_family = on_off("a reviewer from another model family")?,
        "coordinator" => p.coordinator = coordinator,
        // `default`: the project's test command again; an empty judge is none.
        "judge" => {
            p.judge = match text {
                "default" => None,
                t if t.chars().count() > JUDGE_MAX || t.contains('\n') => {
                    return Err(format!(
                        "a judge is one command line of at most {JUDGE_MAX} characters"
                    ));
                }
                t => Some(t.to_string()),
            }
        }
        "review-paths" => {
            let paths: Vec<String> = text
                .lines()
                .map(|l| l.trim().trim_start_matches("./").to_string())
                .filter(|l| !l.is_empty())
                .collect();
            if paths.len() > REVIEW_PATHS_MAX
                || paths
                    .iter()
                    .any(|l| l.len() > 200 || l.starts_with('/') || l.split('/').any(|c| c == ".."))
            {
                return Err(format!(
                    "required review paths are at most {REVIEW_PATHS_MAX} paths inside the project"
                ));
            }
            p.review_paths = paths;
        }
        "unattended" => {
            if !["card", "act"].contains(&text) {
                return Err("before an unattended run: card or act".into());
            }
            p.unattended = text.into();
        }
        "turn-budget" => {
            let b = if text == "none" {
                0
            } else {
                text.parse().unwrap_or(1)
            };
            if !TURN_BUDGETS.contains(&b) {
                return Err("the coordinator turn budget is 100, 150, 300 or none".into());
            }
            p.turn_budget = b;
        }
        "context-handover" => p.context_handover = crate::team::turnover::context_choice(text)?,
        "run-budget" | "day-budget" => {
            let share = super::budget::choice(op, text)?;
            if op == "run-budget" {
                p.run_budget = share;
            } else {
                p.day_budget = share;
            }
            // A budget raised or turned off lifts its stop at once.
            super::budget::resettle(p, crate::queue::now_ms());
        }
        _ => return Err("unknown rule".into()),
    }
    Ok(())
}
const JUDGE_MAX: usize = 300;
const REVIEW_PATHS_MAX: usize = 20;

/// The judge of the place's goal run: the one the user set on its card, else the place's.
pub(crate) fn run_judge_of(p: &Place, project: &Path) -> Option<String> {
    match p.direction.as_ref().and_then(|d| d.judge.as_ref()) {
        Some(j) => Some(j.clone()).filter(|j| !j.trim().is_empty()),
        None => judge_of(p, project),
    }
}

/// The judge a place uses: the user's, else the project's test command; `None` when there is none.
pub(crate) fn judge_of(p: &Place, project: &Path) -> Option<String> {
    match &p.judge {
        Some(j) => Some(j.clone()).filter(|j| !j.trim().is_empty()),
        None => judge_default(project),
    }
}

/// The judge for work that goes into `branch`, the checked-out default branch a merge ask read (`route_here`): the
/// user's, else the test command of the manifests committed on that very branch. The branch being merged into, never
/// one found by a name a session can point elsewhere (`origin/HEAD` is a local ref; a branch called `main` can be
/// made beside the real default branch), so a task's own commit never supplies the judge of its own merge.
fn judge_on(p: &Place, project: &Path, branch: &str) -> Option<String> {
    match &p.judge {
        Some(j) => Some(j.clone()).filter(|j| !j.trim().is_empty()),
        None => manifests_at(project, &format!("refs/heads/{branch}")),
    }
}

/// The project's test command as the rule sentences and Settings' Judge row name it: read from the checked-out branch
/// when its name makes it the default one (what a merge ask would use, `judge_on`), else from the default branch found
/// by name (`default_head`), else, when no branch has such a name, from the checked-out one (in doubt it is the
/// default branch, as for the route).
// ponytail: words only, so the remembered branch (`Ledger::home_branch`) is not asked: a place whose default branch
// has another name reads the checked-out branch here also while that is a working branch. Pass the memory down
// (`judge_of`, `rule_sentences`) if these words must follow it; no merge is judged by this (`judge_on`).
pub(crate) fn judge_default(project: &Path) -> Option<String> {
    let head = |branch: String| format!("refs/heads/{branch}");
    let at = match current_branch(project) {
        Some(branch) if default_by_name(project, &branch) => head(branch),
        here => default_head(project).or(here.map(head))?,
    };
    manifests_at(project, &at)
}

/// The test command the manifests committed at `at` (a branch or a commit) name: Cargo, then a `test` script of
/// package.json (run with pnpm when a pnpm lock is committed too, else npm). Both: one after the other. Never the
/// working tree: a file a session wrote names no judge.
fn manifests_at(project: &Path, at: &str) -> Option<String> {
    // `./`: the project's own folder, also when it is a folder inside a larger repository.
    let git = |how: &str, file: &str| {
        crate::process::git_read(
            project,
            &["cat-file", how, &format!("{at}:./{file}")],
            std::time::Duration::from_secs(10),
        )
    };
    let node = git("-p", "package.json")
        .ok()
        .and_then(|t| serde_json::from_slice::<serde_json::Value>(&t).ok())
        .filter(|v| v["scripts"]["test"].is_string())
        .map(|_| {
            if git("-e", "pnpm-lock.yaml").is_ok() {
                "pnpm test"
            } else {
                "npm test"
            }
        });
    let cargo = git("-e", "Cargo.toml").is_ok().then_some("cargo test");
    let both: Vec<&str> = node.into_iter().chain(cargo).collect();
    (!both.is_empty()).then(|| both.join(" && "))
}

/// The commit of the project's default branch found by name: the local branch named like origin's default one, else
/// `main`, else `master`. A fallback for words only (`judge_default`): a session can move these names, so no merge is
/// judged by it. `None` when there is none.
fn default_head(project: &Path) -> Option<String> {
    let origin = crate::auto_pull::origin_default(project).ok();
    origin
        .iter()
        .map(String::as_str)
        .chain(["main", "master"])
        .find_map(|name| {
            crate::process::git_read(
                project,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("refs/heads/{name}^{{commit}}"),
                ],
                std::time::Duration::from_secs(10),
            )
            .ok()
            .map(|o| String::from_utf8_lossy(&o).trim().to_string())
            .filter(|c| !c.is_empty())
        })
}

/// The rule sentences a coordinator is told: the switchboard's values in words (its brief and its room line when the
/// user changes one). No method: how to plan and split the work is the coordinator's own.
pub(crate) fn rule_sentences(p: &Place, project: &Path) -> String {
    let mut out = vec![if p.ask_main {
        "Merging into main asks the user (`nunchiro task ask-merge <id>` raises the card)."
            .to_string()
    } else if judge_of(p, project).is_none() {
        "Merging into main asks the user while no test command is set for this place (`nunchiro task ask-merge <id>` raises the card); only the user sets one.".to_string()
    } else {
        "Merging into main needs no card: the review and the judge must pass. A repository with a remote on a host goes through a pull request and its green checks, never a direct push; where the only remote is a folder on this Mac the merge stays local: never push it.".to_string()
    }];
    out.push(if p.ask_merge {
        "Merging task work into your working branch asks the user.".into()
    } else {
        "Reviewed task work merges into your working branch without a card.".into()
    });
    out.push(if p.small_fixes {
        "Small fixes: you may make them yourself on your own branch.".into()
    } else {
        "Small fixes go to a task like any other work.".into()
    });
    out.push(crate::team::guide::reviewer_family(p.reviewer_family).into());
    out.push(match judge_of(p, project) {
        Some(j) => {
            format!("The judge is `{j}`: work is done only when it passes. You cannot change it.")
        }
        None => "There is no judge command here.".into(),
    });
    if !p.review_paths.is_empty() {
        out.push(format!(
            "A Reviewer must pass every change under {}.",
            p.review_paths.join(", ")
        ));
    }
    if let Some(d) = p.direction.as_ref().filter(|d| d.runs()) {
        out.push(goal::sentence(d, run_judge_of(p, project).as_deref()));
    }
    let share = |n: u8| match n {
        0 => "no limit".to_string(),
        n => format!("{n}% of each account's week"),
    };
    out.push(format!(
        "Budget: a goal run may use {}, this project a day {}; the user gets a card at 80%, and the run stops at 100%.",
        share(p.run_budget),
        share(p.day_budget)
    ));
    out.push("Only the user changes these rules, your permissions or the judge, and only the user approves for the user.".into());
    out.join(" ")
}
