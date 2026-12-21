//! The ledger's requests: who asks and what they ask, and each operation, for the socket and the window alike.
use super::*;
#[path = "route.rs"]
mod route;
pub(crate) use route::*;
use route::{Ruled, branch_tip, route_here, route_line, ruled};

const KEYED: &[&str] = &["new", "settle", "staff", "review"];

/// Resources shared by the operations on a single task request.
#[derive(Clone, Copy)]
pub(super) struct TaskContext<'a> {
    pub registry: &'a std::sync::Mutex<crate::sessions::Sessions>,
    pub home: &'a Path,
    pub ledger: &'a Ledger,
}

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

/// Who a task request comes from: a caller (`None`: the owner), or a policy acting for a place (ORCH-2 §4), whose
/// `Who` the policy built with the place coordinator's authority (`policy::run::who`).
pub(crate) enum By<'a> {
    Caller(Option<&'a crate::grants::Caller>),
    Policy(Box<Who>),
}
impl By<'_> {
    pub(crate) fn who(
        self,
        sessions: &crate::sessions::Sessions,
        ask: &Ask,
    ) -> Result<Who, String> {
        let who = match self {
            By::Caller(caller) => sessions.task_caller(caller, ask.project.as_deref())?,
            By::Policy(who) => *who,
        };
        if matches!(
            ask.operation.as_str(),
            "check_staff" | "staff" | "assign" | "attach" | "fanout"
        ) && let Some(id) = &who.session
        {
            sessions.check_depth(id)?;
            who.check_staffing(sessions.session_depth(id))?;
        }
        Ok(who)
    }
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
    pub item: Option<Box<ItemParams>>,
}

fn record_loop_receipt(
    queue: &mut crate::queue::Queue,
    taint: Option<crate::team::Source>,
    now: u64,
    text: String,
    detail: Option<String>,
    effect: crate::queue::receipt::Effect,
) {
    let Ok(receipt_id) = crate::store::new_id() else {
        eprintln!("open loop: receipt id not generated");
        return;
    };
    let receipt =
        crate::queue::receipt::Receipt::new(receipt_id, now, text, detail, None, taint, effect);
    if let Err(e) = queue.record_receipt(receipt) {
        eprintln!("open loop: receipt not recorded: {e}");
    }
}

enum LoopAdd {
    Done(String),
    Recorded(
        String,
        Option<String>,
        crate::queue::receipt::Effect,
        String,
    ),
}

fn apply_loop_add(
    loops: &crate::loops::Loops,
    kind: &str,
    ask: &Ask,
    owner: bool,
    from: &str,
    now: u64,
) -> Result<LoopAdd, String> {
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
        return Ok(LoopAdd::Done(format!(
            "Kept open loop {}: {words}.",
            kept.id
        )));
    }
    if let Some(open) = loops
        .list()?
        .into_iter()
        .find(|r| crate::loops::same(r, &row))
    {
        return Ok(LoopAdd::Done(format!(
            "Open loop {} already holds this: {}.",
            open.id,
            crate::loops::words(&open)
        )));
    }
    validate_loop_text(ask)?;
    let kept = loops.add(row, now)?;
    let eff = crate::queue::receipt::Effect::LoopAdd {
        loop_id: kept.id.clone(),
        row_hash: crate::loops::row_hash(&kept),
    };
    Ok(LoopAdd::Recorded(
        format!("Added open loop {}: {words}", kept.id),
        Some(format!("from {from}")),
        eff,
        format!(
            "Kept open loop {}: {words}. Recorded in Digest with 24h undo.",
            kept.id
        ),
    ))
}

fn validate_loop_text(ask: &Ask) -> Result<(), String> {
    for said in [Some(&ask.text), ask.who.as_ref(), ask.cites.as_ref()] {
        crate::sessions::schedules::shown_as_stored(said.map_or("", String::as_str))?;
    }
    Ok(())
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
                    shows (Settings > Notifications > What comes to you)"
                .into(),
        );
    }
    if who.session.is_some() && !home_lead {
        return Err("only the user and the Home lead read the Digest".into());
    }
    let mut wake_tidy = false;
    if operation == "digest-tidy" {
        sessions.digest_tidy(text.trim())?;
        wake_tidy = true;
    } else if operation != "daily" {
        sessions.digest_set(operation, text)?;
    }
    let since = text.trim().parse::<u64>().unwrap_or(0);
    if operation == "daily" && since > 0 {
        let _ = sessions.queue.clear_retired_budget_before(since);
    }
    let inputs = sessions.digest_inputs();
    let home = sessions.home().to_path_buf();
    drop(sessions);
    if wake_tidy {
        crate::team::wake_goals(registry);
    }
    let tasks = Ledger::open(&home).list()?;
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
            "daily" | "digest-group" | "digest-shows" | "digest-tidy"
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
            item,
        } => {
            let ask = Ask {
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
                item,
            };
            if !KEYED.contains(&ask.operation.as_str())
                && ask
                    .item
                    .as_ref()
                    .and_then(|p| p.request_id.as_deref())
                    .is_some_and(|s| !s.trim().is_empty())
            {
                return Err("--request is only supported on task new, task settle, task staff and task review".into());
            }
            if super::item_ops::ITEM_OPS.contains(&ask.operation.as_str()) {
                return super::item_ops::serve_item_op(registry, By::Caller(caller), ask);
            }
            // Mockup m5 F4: a one-writer refusal of a staffing step is said in the task's room too.
            let named = matches!(ask.operation.as_str(), "staff" | "assign" | "attach")
                .then(|| ask.id.clone())
                .flatten();
            let r = serve(registry, By::Caller(caller), ask);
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
    caller: By<'_>,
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
        let who = caller.who(&sessions, &ask)?;
        (sessions.home().to_path_buf(), who)
    };
    let ledger = Ledger::open(&home);
    let ctx = TaskContext {
        registry,
        home: &home,
        ledger: &ledger,
    };
    let decides = |what: &str| {
        if who.decides {
            Ok(())
        } else {
            Err(format!(
                "only the coordinator of a place or the user may {what} a task"
            ))
        }
    };
    let name = who.name.as_str();
    let orderer = who.session.as_ref().map_or("the user", |_| name);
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
                    let closed = loops.close(id, now)?;
                    let mut sessions = lock()?;
                    sessions.retire_loop_cards(id)?;
                    let taint = sessions.read_outside(&session);
                    let eff = crate::queue::receipt::Effect::LoopClose {
                        loop_id: closed.id.clone(),
                        row_hash: crate::loops::row_hash(&closed),
                    };
                    record_loop_receipt(
                        &mut sessions.queue,
                        taint,
                        now,
                        format!("Closed open loop {}: {words}", closed.id),
                        why.or_else(|| Some(format!("from {}", who.name))),
                        eff,
                    );
                    text(format!(
                        "Closed open loop {id}: {words}. Recorded in Digest with 24h undo."
                    ))
                }
                kind => match apply_loop_add(&loops, kind, &ask, owner, &who.name, now)? {
                    LoopAdd::Done(msg) => {
                        if owner {
                            lock()?.loops_changed();
                        }
                        text(msg)
                    }
                    LoopAdd::Recorded(rcpt_text, detail, eff, msg) => {
                        let mut sessions = lock()?;
                        sessions.loops_changed();
                        let taint = sessions.read_outside(&session);
                        record_loop_receipt(
                            &mut sessions.queue,
                            taint,
                            now,
                            rcpt_text,
                            detail,
                            eff,
                        );
                        text(msg)
                    }
                },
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
            let lead = live_project_leader(&*lock()?, &team, &project).ok_or_else(|| {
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
            lock()?.ask_goal(&session, project, lead, who.name.clone(), text)?;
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
                super::after::release(registry, &home);
                crate::team::skills::check_all_regressions_off_lock(registry, &home);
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
                if trusted.is_none() {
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
            let head = head_of(place);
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
        op @ ("main-ask" | "default-branch" | "default-machine" | "runs-on" | "needs"
        | "coordinator" | "judge" | "review-paths" | "unattended" | "heavy"
        | "small-fixes" | "reviewer-family" | "turn-budget" | "context-handover"
        | "proof" | "playbook-file") => {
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
            if op == "default-branch" && !text.is_empty() && branch_tip(place, text).is_none() {
                return Err(format!("there is no branch {text} in this project"));
            }
            if matches!(op, "default-machine" | "runs-on") {
                check_place_machine_rule(&home, place, op, text, || {
                    let sessions = lock()?;
                    Ok((
                        sessions.remote_aliases(crate::machines::known(&home)?),
                        sessions.machine_config(text),
                    ))
                })?;
            }
            // The coordinator: a local session of this place, or none. The live seat of the place's lead bot is no
            // stored session: the lead bot coordinates when none is named, so its seat clears the choice.
            let coordinator = if op == "coordinator" {
                let sessions = lock()?;
                let team = crate::team::Team::open(&home);
                let lead = team.lead_of(team.place(place).as_deref()).map(|t| t.id);
                match text {
                    "" => None,
                    id if sessions.is_remote_session(id) => {
                        return Err("a remote session cannot coordinate a project".into());
                    }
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
            // The user sets a rule here: the core looks at the remotes now, and remembers one on a host.
            seen_remotes(&ledger, place);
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
            // Coordinator and host-local placement rules are not playbook file rules: leave project files alone.
            if !matches!(op, "coordinator" | "default-machine" | "runs-on" | "needs") {
                crate::playbook::written(place, &now_is);
            }
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![],
                place: Some(now_is),
            });
        }
        // Only the owner chooses the review policy and what seats may do. The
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
            crate::events::tasks(place);
            if let Some(lead) = who.lead.as_ref() {
                let body = if op == "way" {
                    format!("The user set the merge gate here to {}.", now_is.way)
                } else if op == "auto" {
                    if now_is.auto {
                        "The user turned orchestration watch and policies on here.".to_string()
                    } else {
                        "The user turned orchestration watch and policies off here.".to_string()
                    }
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
                } else if now_is.seats == "auto" {
                    "The user lets seats here run in auto mode: the agent's own safe checks decide, never full access; outward actions still ask.".to_string()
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
        "claim" => writers::claim(ctx, &who, &ask, now)?,
        "check_staff" => return Ok(crate::api::Reply::Ack),
        "fanout" => ledger.fanout(&who, &ask.text, ask.all, now)?,
        "new" => super::item_ops::create_task(&ledger, &who, &ask, orderer, now)?,
        // What a task waits for, set as a whole; none clears it. The lead of the place and the user.
        "after" => {
            decides("change the order of")?;
            let task = named(&ask.id)?;
            let was = blockers(&task, &ledger.list()?);
            let set = ledger.set_after(&task.id, &ask.after, orderer, now)?;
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
            if who.session.is_some() && task.watch.breaker_open {
                return Err(breaker::open_refusal(&task.id));
            }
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
            task.check_claim(who.session.as_deref(), ask.session.as_deref(), now)?;
            if who.session.is_some() && task.watch.breaker_open {
                return Err(breaker::open_refusal(&task.id));
            }
            goal::seat_gate(&ledger.place(&task.place), now)?;
            let session = ask.session.as_deref().ok_or("requires a session id")?;
            let (label, cwd) = lock()?.seat_place(session, &task.place)?;
            // A seat is read-only only when its launch is, or when the core staffed it from a role that does not write:
            // never by its name alone. One already seated keeps the flag its start recorded.
            let (read_only, keep_open_launched) = {
                let s = lock()?;
                (s.seat_read_only(&task, session), s.is_keep_open(session))
            };
            let writes = !read_only;
            {
                let s = lock()?;
                let follows = ask.item.as_ref().and_then(|p| p.follows.as_deref());
                super::item_ops::check_follows(&task, session, follows, &|id| {
                    let now = s.seat_now(id);
                    now.live || now.state == "lost"
                })?;
            }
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
            // MF-2 (K4): every writer seat is checked against every live writer of its checkout, a task without
            // worktrees too (its seats write in the place); only Home, a plain folder by design, is left out.
            if writes && !crate::home_lock::in_home(&home, &cwd) {
                let (live_all, seat_keys) = {
                    let s = lock()?;
                    let live_all: std::collections::BTreeSet<String> = ledger
                        .list()?
                        .iter()
                        .filter(|t| t.closed.is_none())
                        .flat_map(|t| &t.seats)
                        .filter(|seat| {
                            seat.writes && seat.session != session && s.seat_now(&seat.session).live
                        })
                        .map(|seat| seat.session.clone())
                        .collect();
                    (live_all, s.live_writer_keys(&[session.to_string()]))
                };
                ledger.writer_free_checkout(&cwd, |s| live_all.contains(s), &seat_keys)?;
            }
            let seated = writers::assign_seat(
                ctx,
                &who,
                &task.id,
                session,
                &label,
                worktree.as_deref(),
                writes,
                now,
            )?;
            // Look v9 B N-S3-6: the level `staff` opened the seat at, so its rows show the bars and what it runs.
            lock()?.seated(session, ask.level)?;
            let _ = kept_kind(&ledger, &mut *lock()?, session, seated)?;
            // K7 (§2.3): owner explicit seat assignment resets an open start breaker and retires its card.
            if who.session.is_none() && ledger.resume_staffing(&task.id)? {
                let _ = lock().map(|mut s| s.retire_item_ask(&task.id));
            }
            vec![super::item_ops::stamp_seat_meta(
                &ledger,
                &task.id,
                session,
                &who,
                &ask,
                keep_open_launched,
            )?]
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
            // K5 verdict authority (§2.2): never a writer, a writer-lineage seat, a writer-briefed seat,
            // the writer's bot, or the place coordinator / item lead.
            let (by, lead) = super::item_ops::check_verdict(&task, &who, &lock, &leads_it)?;
            // Read now, with no lock: the review speaks for exactly these files.
            let revision = round::current(&task).ok_or(
                "the task's files cannot be read as one revision now: no review can bind to them",
            )?;
            let rev_short: String = revision.chars().take(9).collect();
            let updated = ledger.review_shown(
                &task,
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
            )?;
            if verdict == "pass" {
                wake_lead_on_pass(&ledger, &lock, &updated, who.session.as_deref(), &rev_short);
            }
            vec![updated]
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
            // Check the current worktrees and policy even when repeating a prior grant.
            let mut view = merge_view(ctx, task)?;
            // A no-card yes is said again only while the user's rules still give that route here (the checkout may be on
            // another branch now): otherwise it goes, and the rules in force decide afresh.
            let mut stored_into_main = false; // as that same read saw it, for the words of the line said again
            if let Some(MergeOk {
                into: Some(into),
                pr,
                ..
            }) = &view.task.merge
            {
                let rules = ledger.try_place(&view.task.place)?;
                let stored = if *pr {
                    Route::PullRequest(into.clone())
                } else {
                    Route::Merge(into.clone())
                };
                let (now, main, _) = route_here(&ledger, &rules, &view.task.place);
                stored_into_main = main;
                if now != stored || rules.way == "solo" {
                    ledger.merge_no(&view.task.id, crate::queue::now_ms())?;
                    view = merge_view(ctx, named(&ask.id)?)?;
                }
            }
            let rules = ledger.try_place(&view.task.place)?;
            let task = &view.task;
            let rev = revision_of(task);
            let diff = rev
                .as_deref()
                .map_or(Diff::Unknown, |pin| changed(task, Some(pin)));
            let command = if rules.way == "auto" {
                judge_of(&rules, &task.place)
            } else {
                None
            };
            let judge = command.as_deref();
            if let Some(updated) =
                review::remember(&ledger, task, &rules, rev.as_deref(), &diff, judge)?
            {
                view.task = updated;
            }
            let task = &view.task;
            let need = review::assess(task, &rules, rev.as_deref(), &diff, judge, || {
                ledger.list().ok()
            });
            let revision = merge_revision(&view, &need, rev.as_deref(), judge)?;
            if task.merge.as_ref().is_some_and(|m| {
                m.revision == revision && (m.into.is_none() || need != review::Need::OwnerCard)
            }) {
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
            // The yes names commits: a reviewed worktree with uncommitted files has nothing exact to merge.
            if revision.contains('+') {
                return Err(format!(
                    "task {} was reviewed with uncommitted files: commit them, have that commit reviewed, then ask \
                     again (the user's yes names the exact commit to merge)",
                    view.task.id
                ));
            }
            let reason = match ruled(&ledger, &home, task, revision, &rules, &need, now)? {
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
            let session = who.session.as_deref().unwrap_or("owner");
            let (card, reason) = merge_card(task, revision, &need, reason);
            if !route::card_current(&ledger, task, &rules)?
                || revision_of(task).as_deref() != Some(revision)
            {
                return Err("the user's merge rules changed while this was decided: nothing was merged; ask again".into());
            }
            lock()?.ask_merge(session, &card, revision, reason)?;
            return Ok(crate::api::Reply::Tasks {
                tasks: vec![view],
                place: None,
            });
        }
        // Slice i: what to start for a seat of `text` (a role's name) on this task. The caller then sends the start
        // itself, so every start check holds; the seat is recorded there by its name.
        "staff" | "explain" => {
            decides("staff")?;
            return writers::staff_asked(ctx, &named(&ask.id)?, &ask, who.session.as_deref());
        }
        how @ ("done" | "drop") => {
            decides("close")?;
            let task = named(&ask.id)?;
            return close_task_op(ctx, &who, &task, &ask, how, now);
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

/// Session cleanup can already have removed the ended rows under this folder.
/// Keep the registry stable through the ledger update, then release waiters off-lock.
pub(crate) fn worktree_removed(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    path: &Path,
    merged: Option<bool>,
    pending_head: Option<&str>,
    ended: &[String],
    now: u64,
) -> Result<(), String> {
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    let sessions = lock()?;
    let closed =
        Ledger::open(home).worktree_gone_with_seats(path, merged, pending_head, now, |id| {
            let seat = sessions.seat_now(id);
            !seat.live
                && (matches!(seat.state, "exited" | "failed") || ended.iter().any(|s| s == id))
        })?;
    drop(sessions);
    if let Some(id) = closed {
        super::after::release(registry, home);
        lock()?.retire_merge_card(&id)?;
        crate::team::skills::check_all_regressions_off_lock(registry, home);
    }
    Ok(())
}

fn close_task_op(
    TaskContext {
        registry,
        home,
        ledger,
    }: TaskContext<'_>,
    who: &Who,
    task: &Task,
    ask: &Ask,
    how: &str,
    now: u64,
) -> crate::api::Response {
    let was_open = task.closed.is_none();
    let close_how = if how == "done" { "done" } else { "dropped" };
    let is_owner = who.session.is_none();
    let enforce_close_guard = registry
        .lock()
        .ok()
        .is_none_or(|s| s.close_guard_enforced());
    let receipt = ask.item.as_ref().and_then(|p| p.receipt.clone());
    let (closed, blockers) = super::close::close_item_guarded(
        registry,
        ledger,
        super::close::CloseRequest {
            task_id: &task.id,
            how: close_how,
            is_owner,
            enforce_close_guard,
            caller_session: who.session.as_deref(),
            caller_name: &who.name,
            receipt,
            now,
        },
    )?;
    if is_owner
        && was_open
        && let Some(ref close_info) = closed.closed
        && let Some(seat) = closed.seats.iter().rev().find(|s| s.writes)
        && let Some(model) = closed.writer_seat_model(seat)
    {
        crate::model_intel::stats::record_task_outcome(
            home,
            &model,
            &seat.role,
            seat.follows.is_some(),
            &close_info.how,
        );
    }
    if (blockers.is_empty() || how == "drop")
        && let Ok(mut s) = registry.lock()
    {
        let _ = s.retire_merge_card(&closed.id);
    }
    crate::team::skills::check_all_regressions_off_lock(registry, home);
    super::after::release(registry, home);
    crate::events::tasks(&closed.place);
    let mut out = views(registry, home, vec![closed])?;
    if !blockers.is_empty()
        && let Some(v) = out.first_mut()
    {
        v.close_warning = if is_owner {
            super::close::format_owner_confirm(&blockers)
        } else {
            Some(super::close::format_warn_note(&v.task.id, &blockers))
        };
        v.open_work = blockers;
    }
    Ok(crate::api::Reply::Tasks {
        tasks: out,
        place: None,
    })
}

fn cap(word: &str) -> String {
    let mut c = word.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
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

/// ORCH-2 §2.5, §5.5: immediate event wake to the lead on review pass (replaces the deleted periodic heartbeat while
/// preserving the `Team:` prefix for `UO1/legacy`).
fn check_place_machine_rule(
    home: &Path,
    place: &Path,
    op: &str,
    text: &str,
    fetch: impl FnOnce() -> Result<(Vec<String>, crate::machines::Config), String>,
) -> Result<(), String> {
    if op == "default-machine" && (text.is_empty() || text == "this-mac") {
        return Ok(());
    }
    if op == "runs-on" && matches!(text, "" | "default" | "this" | "this-mac" | "any") {
        return Ok(());
    }
    crate::machines::valid_alias(text)?;
    if crate::machines::policy::is_read_only(home, text)? {
        return Err(crate::machines::read_only::read_only_refusal(text));
    }
    let (aliases, cfg) = fetch()?;
    if !aliases.iter().any(|a| a == text) {
        return Err(format!("unknown machine {text}"));
    }
    // Both a default machine and a `Runs on` pin need a folder of this project on that machine (SET-IA-01).
    let canon = std::fs::canonicalize(place).unwrap_or_else(|_| place.to_path_buf());
    let has_folder = cfg
        .projects
        .keys()
        .any(|k| k == place || std::fs::canonicalize(k).is_ok_and(|ck| ck == canon));
    if !has_folder {
        return Err(crate::api::RefusalCode::ProjectNotAllowed.format(&format!(
            "No folder on {text} for {}. Set a folder in Settings > Projects first.",
            place.display()
        )));
    }
    Ok(())
}

fn wake_lead_on_pass<G: std::ops::DerefMut<Target = crate::sessions::Sessions>>(
    ledger: &Ledger,
    lock: &dyn Fn() -> Result<G, String>,
    task: &Task,
    caller: Option<&str>,
    rev_short: &str,
) {
    if !ledger.place(&task.place).auto {
        return;
    }
    if let Ok(mut sessions) = lock() {
        let mode = crate::liveness::shadow::mode(
            sessions
                .feature::<String>(crate::liveness::shadow::FEATURE)
                .as_deref(),
        );
        if mode != crate::liveness::shadow::Mode::Live {
            return;
        }
        let lead_seat = task
            .lead
            .as_deref()
            .and_then(|l| sessions.seat_of(l))
            .or_else(|| {
                sessions
                    .coordinator_key(&task.place)
                    .and_then(|k| sessions.seat_of(&k))
            });
        if let Some(seat) = lead_seat.filter(|s| caller != Some(s.as_str())) {
            let line = format!(
                "Team: task {} passed review at {} and awaits merge.",
                task.id, rev_short
            );
            let _ = sessions.core_line(&seat, line);
        }
    }
}

#[cfg(test)]
use super::review::policy_worktree;

#[cfg(test)]
pub(super) fn policy_request(home: &Path, task: &Task, op: &str) -> crate::api::Response {
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(home).unwrap());
    let request = serde_json::from_value(serde_json::json!({
        "op":"task", "operation":op, "id":task.id, "project":task.place
    }))
    .unwrap();
    dispatch(&registry, None, request)
}

#[cfg(test)]
pub(super) fn policy_done(
    ledger: &Ledger,
    task: &Task,
    hook: close::SeatStateHook<'_>,
) -> Result<(), String> {
    close::close_item_with_hooks(
        ledger,
        close::CloseRequest {
            task_id: &task.id,
            how: "done",
            is_owner: false,
            enforce_close_guard: false,
            caller_session: Some("lead"),
            caller_name: "Lead",
            receipt: None,
            now: 5,
        },
        None,
        &|_| Default::default(),
        hook,
    )
    .map(|_| ())
}

#[test]
fn auto_small_change_merges_with_a_core_receipt_and_no_reviewer() {
    policy_worktree("auto", |home, ledger, task| {
        assert!(
            policy_request(home, task, "merge")
                .unwrap_err()
                .contains("task prove")
        );
        policy_request(home, task, "prove").unwrap();
        assert!(matches!(
            policy_request(home, task, "merge").unwrap(),
            crate::api::Reply::Text { .. }
        ));
        let granted = ledger.list().unwrap().remove(0);
        assert!(granted.review.is_none());
        assert_eq!(granted.merge.unwrap().revision, revision_of(task).unwrap());
        policy_done(ledger, task, &|_| Ok(Default::default())).unwrap();
    });
}

#[test]
fn auto_refuses_a_seat_typed_receipt() {
    policy_worktree("auto", |home, ledger, task| {
        let pin = revision_of(task).unwrap();
        for (by, sha, command) in [
            (ReceiptBy::Seat, pin.as_str(), "test -d ."),
            (ReceiptBy::Core, "stale", "test -d ."),
            (ReceiptBy::Core, pin.as_str(), "true"),
        ] {
            ledger
                .change_task_with_wakes(&task.id, |t, _| {
                    t.receipt = Some(ItemReceipt::new(sha, command, "pass", by));
                    Ok(true)
                })
                .unwrap();
            assert!(
                policy_request(home, task, "merge")
                    .unwrap_err()
                    .contains("task prove")
            );
            assert!(
                policy_done(ledger, task, &|_| Ok(Default::default()))
                    .unwrap_err()
                    .starts_with("proof_required")
            );
        }
    });
}

#[test]
fn manual_non_protected_forces_owner_card_saying_not_reviewed() {
    policy_worktree("manual", |home, ledger, task| {
        assert!(matches!(
            policy_request(home, task, "merge").unwrap(),
            crate::api::Reply::Tasks { .. }
        ));
        let cards = crate::queue::Queue::open(home).unwrap().owner_items();
        assert!(cards.iter().any(|card| matches!(
            &card.owner,
            Some(crate::queue::OwnerAsk::Merge { title, reason, .. })
                if reason.as_deref() == Some("manual") && title.contains("Not reviewed. Not verified.")
        )));
        assert!(ledger.list().unwrap()[0].merge.is_none());
    });
}

#[test]
fn a_protected_path_needs_a_reviewer_in_manual() {
    policy_worktree("manual", |home, ledger, task| {
        ledger
            .set_rule(&task.place, |p| {
                p.review_paths.push("code".into());
                Ok(())
            })
            .unwrap();
        assert!(
            policy_request(home, task, "merge")
                .unwrap_err()
                .contains("required review path")
        );
        assert!(ledger.list().unwrap()[0].protected_seen.is_some());
    });
}

#[test]
fn close_snapshot_refuses_if_way_changes_during_probe() {
    policy_worktree("manual", |_, ledger, task| {
        let err = policy_done(ledger, task, &|_| {
            ledger.set_place(&task.place, Some("always"), None, None)?;
            Ok(Default::default())
        })
        .unwrap_err();
        assert!(err.starts_with("item_changed"));
        assert!(policy_done(ledger, task, &|_| Ok(Default::default())).is_err());
    });
}

#[test]
fn protected_seen_blocks_post_merge_empty_diff_bypass() {
    policy_worktree("manual", |home, ledger, task| {
        ledger
            .set_rule(&task.place, |p| {
                p.review_paths.push("code".into());
                Ok(())
            })
            .unwrap();
        let done = || policy_done(ledger, task, &|_| Ok(Default::default()));
        assert!(done().unwrap_err().contains("required review path"));
        let pin = revision_of(task).unwrap();
        policy_git(&task.place, &["merge", "--ff-only", &pin]);
        assert_eq!(changed(task, Some(&pin)).lines(), Some(0));
        assert!(done().unwrap_err().contains("required review path"));
        assert!(
            policy_request(home, task, "merge")
                .unwrap_err()
                .contains("required review path")
        );
        let reviewed = ledger
            .fixture_review(
                &task.id,
                Review {
                    revision: pin,
                    pass: true,
                    lead: false,
                    name: "Reviewer".into(),
                    by: "reviewer".into(),
                    at: 4,
                    note: String::new(),
                },
            )
            .unwrap();
        assert!(reviewed.protected_seen.is_none());
        done().unwrap();
    });
}

// A pending close is still subject to the live worker, ask and review gates.
fn merge_view(
    TaskContext { registry, home, .. }: TaskContext<'_>,
    mut task: Task,
) -> Result<View, String> {
    let pending = if close::pending_done(&task) {
        task.closed.take()
    } else {
        None
    };
    let mut view = views(registry, home, vec![task])?.remove(0);
    if pending.is_some() {
        view.task.closed = pending;
    }
    Ok(view)
}

fn merge_revision<'a>(
    view: &'a View,
    need: &review::Need,
    rev: Option<&'a str>,
    judge: Option<&str>,
) -> Result<&'a str, String> {
    let task = &view.task;
    let revision = match need {
        review::Need::Review(reasons) => {
            review::require_pass(task, rev, reasons, &view.state)?;
            rev
        }
        review::Need::Proof => {
            let pin = review::require_proof(task, rev, judge)?;
            review::require_proof(task, close::prove_revision(task).as_deref(), judge)?;
            Some(pin)
        }
        review::Need::OwnerCard => rev,
    };
    let revision = revision.ok_or(
        "the task's files cannot be read as one revision now; task prove requires a git checkout",
    )?;
    if !close::mergeable(task)
        || matches!(view.state.as_str(), "needs" | "working" | "asked")
        || (view.state == "review" && !view.stale)
    {
        return Err(format!(
            "task {} is not approved for the files as they are now (state: {}): have it reviewed first (`nunchiro task pass` by its reviewer seat)",
            task.id, view.state
        ));
    }
    Ok(revision)
}

fn merge_card(
    task: &Task,
    revision: &str,
    need: &review::Need,
    reason: Option<&'static str>,
) -> (Task, Option<&'static str>) {
    let mut card = task.clone();
    let reason = if review::passed(task, Some(revision)) {
        reason.filter(|r| *r != "manual").unwrap_or("reviewed")
    } else if *need == review::Need::Proof {
        match reason {
            Some("host_gone") => "proved_host_gone",
            Some("no_judge") => "proved_no_judge",
            _ => "proved",
        }
    } else {
        card.title = format!("Not reviewed. Not verified. {}", card.title);
        "manual"
    };
    (card, Some(reason))
}
