//! A worker's question goes to the Lead of its project first. Its thread in the room log is the only stored truth: the
//! list here is folded from the logs at a start, and the Lead's right to answer is in memory only.
use super::question_body;
use crate::api::{AgentKind, Request, SessionReq, SessionState};
use crate::ledger::{Ask, CustodyHolder, Ledger, Task};
use crate::queue;
use crate::room::{Asked, By, Draft, Kind, LEAD_FIRST, Log, Message, PERSON, QuestionNote};
use crate::sessions::{Entry, Sessions};
use serde_json::Value;
use std::path::PathBuf;

mod answer;
mod line;
mod record;
#[cfg(test)]
use crate::room::faults::wrote;
pub(in crate::sessions) use answer::answer_card;
pub(super) use answer::reply;
pub(in crate::sessions) use line::before_delivery;
pub(super) use line::read;
use line::{REACH_MS, now};
pub(super) use record::Right;
pub(super) use record::{At, Question, State, pass};
use record::{End, act, card};
pub(in crate::sessions) use record::{located, start, waits, waits_for_owner, with_lead};

const OPEN_MAX: usize = 256;
const DELIVERIES: u32 = 3;

#[cfg(not(test))]
fn wrote() {}

fn say(what: String) {
    static SAID: std::sync::Mutex<std::collections::BTreeSet<String>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let Ok(mut said) = SAID.lock() else {
        return;
    };
    if said.len() >= 64 {
        said.clear();
    }
    if !said.contains(&what) {
        eprintln!("{what}");
        said.insert(what);
    }
}
fn retry<T>(done: Result<T, String>) {
    if let Err(e) = done {
        say(format!("a question for the Lead is tried again: {e}"));
    }
}

fn quote(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|line| format!("> {line}")).collect();
    lines.join("\n")
}
fn flat(text: &str) -> String {
    crate::sessions::wake::one_line(&Ask::clean(text)).replace('"', "")
}

pub(super) struct Seat {
    lead: String,
    /// Read before what they guard.
    number: u64,
    moves: u64,
    task: Option<Task>,
    place: PathBuf,
}

/// The one authority on who hears a worker: the live seat of its project's current Lead. Its open task decides first;
/// only without one does its parent count, and only when that is the Lead. `None`: today's path.
pub(super) fn hears(s: &Sessions, worker: &str) -> Option<Seat> {
    let agent = |id: &str| {
        s.entries.get(id).filter(|e| {
            e.agent_live()
                && e.meta.machine.is_none()
                && matches!(
                    e.meta.kind,
                    AgentKind::Claude | AgentKind::Codex | AgentKind::Acp
                )
                && !crate::sessions::memory::seat_is_home(&s.home, &e.meta)
        })
    };
    let me: &Entry = agent(worker)?;
    let moves = Ledger::open(&s.home).number(worker);
    let task = Ledger::open(&s.home).standing(worker).ok()?;
    let place = match &task {
        Some(t) => t.place.clone(),
        None => me.linked.as_ref().unwrap_or(&me.meta.project).clone(),
    };
    let number = Ledger::open(&s.home).number(&place.to_string_lossy());
    let lead = s.coordinator_key(&place).and_then(|k| s.seat_of(&k))?;
    if lead == worker || agent(&lead).is_none() {
        return None;
    }
    if task.is_none() && s.grants.parents.get(worker) != Some(&lead) {
        return None;
    }
    Some(Seat {
        lead,
        number,
        moves,
        task,
        place,
    })
}

fn busy(s: &Sessions, lead: &str) -> Option<&'static str> {
    let Some(e) = s.entries.get(lead).filter(|e| e.agent_live()) else {
        return Some("the Lead does not run");
    };
    if s.quota_until(lead).is_some() {
        return Some("the Lead is at its usage limit");
    }
    let shown = s.snapshot_session(&e.meta);
    if shown.attention.failed {
        return Some("the Lead's last turn failed");
    }
    if crate::delivery::blocked(&shown.pending)
        || crate::browser::step::waiting(&s.queue, lead)
        || crate::hands::step::waiting(&s.queue, lead)
    {
        return Some("the Lead waits on a card itself");
    }
    (s.box_edited(lead) || s.owner_text(lead)).then_some("the Lead's input box holds text")
}

fn taken(task: Option<&Task>) -> bool {
    task.is_some_and(|t| t.custody.holder == CustodyHolder::Owner)
}

enum Next {
    Stay,
    /// The close of its worker can still be undone.
    Wait,
    Again(Box<Seat>),
    End(End),
}

fn owner(why: &str) -> Next {
    Next::End(End::Owner(why.into()))
}
fn closed(s: &Sessions, q: &Question) -> Option<Next> {
    if q.own {
        return Some(Next::End(End::Withdrawn(
            "the worker shows it itself".into(),
        )));
    }
    let closing = s.close_hold.closing.as_ref();
    if closing.is_some_and(|c| c.entry.meta.id == q.worker) {
        return Some(Next::Wait);
    }
    let worker = s.entries.get(&q.worker);
    if worker.is_some_and(|e| e.meta.state != SessionState::Closed) {
        return None;
    }
    let why = "the worker was closed";
    Some(match q.asked.tool {
        true => Next::End(End::Withdrawn(why.into())),
        false => owner(why),
    })
}
/// The one check, in one order: in each pass, when the Lead reads the room and when it answers.
fn judge(s: &Sessions, q: &Question) -> Next {
    if let Some(next) = closed(s, q) {
        return next;
    }
    if !s.entries.get(&q.worker).is_some_and(Entry::agent_live) {
        return owner("the worker ended");
    }
    let moves = Ledger::open(&s.home).number(&q.worker);
    let Ok(task) = Ledger::open(&s.home).standing(&q.worker) else {
        return owner("the worker's task could not be read");
    };
    if taken(task.as_ref()) {
        return owner("the owner took the task");
    }
    if moves != q.moves || task.map(|t| t.id) != q.asked.task {
        return owner("the worker's task changed");
    }
    let Some(seat) = hears(s, &q.worker) else {
        return owner("the project's Lead changed: none runs now");
    };
    let reads = s.room_project(&seat.lead);
    if reads.is_none_or(|room| Log::open(&s.home, &room).dir() != q.dir) {
        return owner("the project's Lead changed: it reads another room");
    }
    if let Some(why) = busy(s, &seat.lead) {
        return owner(why);
    }
    match &q.at {
        At::Lead(right) if (&seat.lead, seat.number) == (&q.lead, right.number) => {
            match line::over(s, q, right) {
                Some(why) => owner(why),
                None => Next::Stay,
            }
        }
        _ => Next::Again(Box::new(seat)),
    }
}

fn hook_ask(worker: &str, input: &Value) -> Result<Ask, String> {
    let options = match input["questions"].as_array().map(Vec::as_slice) {
        Some([q]) if q["multiSelect"] != true => q["options"].as_array(),
        _ => None,
    };
    let label = |o: &Value| {
        o["label"]
            .as_str()
            .or(o.as_str())
            .unwrap_or_default()
            .into()
    };
    let options: Vec<String> = options.into_iter().flatten().map(label).collect();
    let given = options.len();
    let mut ask = Ask::new("", &question_body(input), options, worker, 0)?;
    if ask.options.len() != given {
        // The numbers in the text would name other options.
        ask.options.clear();
    }
    Ok(ask)
}

fn event_of(payload: &Value) -> Option<String> {
    payload["nunchiro_event_id"].as_str().map(String::from)
}

pub(super) fn ask_hook(s: &mut Sessions, id: &str, payload: &Value, seat: Seat) -> Option<String> {
    let ask = hook_ask(id, &payload["tool_input"]).ok()?;
    // Also when it is not certain: the question of a tool is never lost.
    assign(s, ask, Some(event_of(payload)), seat).ok()
}

pub(crate) fn question_unsent(s: &mut Sessions, hook: Request) {
    let Request::Session(SessionReq::Hook { id, payload, .. }) = &hook else {
        return;
    };
    let (worker, input) = (id.clone(), payload["tool_input"].to_string());
    let event = event_of(payload);
    if let Err(e) = s.handle(hook) {
        return say(format!("a question's own card was not made: {e}"));
    }
    let own = |i: &queue::Decision| i.kind == queue::Kind::Question && i.text == input;
    let first = |q: &&Question| event.is_some() && q.call == event && q.at.open();
    if s.queue.items_of(&worker).iter().any(own)
        && let Some(q) = s.room.lead.list.iter_mut().find(|q| first(&&**q))
    {
        q.own = true;
        let id = q.id.clone();
        record::step(s, &id);
    }
}

/// The open question that this one repeats, whoever has it now, also before the first check after a start.
fn repeated<'a>(
    s: &'a Sessions,
    ask: &Ask,
    task: Option<&String>,
    tool: bool,
) -> Option<&'a Question> {
    let moves = Ledger::open(&s.home).number(&ask.by);
    s.room.lead.list.iter().find(|q| {
        (q.at.waits() && !q.own)
            && (&q.worker, q.moves) == (&ask.by, moves)
            && (q.asked.task.as_ref(), q.asked.tool) == (task, tool)
            && (&q.asked.text, &q.asked.options) == (&ask.text, &ask.options)
    })
}

pub(super) fn ask_task(s: &mut Sessions, task: &str, ask: &Ask) -> Result<bool, String> {
    // Before a Lead is looked for: the next check moves it to the owner when none runs.
    if repeated(s, ask, Some(&task.into()), false).is_some_and(|q| q.at.open()) {
        return Ok(true);
    }
    let on_it = |seat: &Seat| seat.task.as_ref().is_some_and(|t| t.id == task);
    let Some(seat) = hears(s, &ask.by).filter(on_it) else {
        return Ok(false);
    };
    match assign(s, ask.clone(), None, seat) {
        Err(e) if crate::room::unsure(&e) => Err(e),
        asked => Ok(asked.is_ok()),
    }
}

/// `call`: the hook event of the worker's question tool. The message that asks, or why the Lead was not asked.
fn assign(
    s: &mut Sessions,
    ask: Ask,
    call: Option<Option<String>>,
    seat: Seat,
) -> Result<String, String> {
    let task = seat.task.as_ref().map(|t| &t.id);
    if let Some(open) = repeated(s, &ask, task, call.is_some()) {
        return Ok(open.message.clone());
    }
    let (worker, lead) = (ask.by, seat.lead.clone());
    let name = flat(&s.label_of(&worker).unwrap_or_default());
    let asked = Asked {
        title: seat.task.as_ref().map_or(name, |t| t.title.clone()),
        task: seat.task.as_ref().map(|t| t.id.clone()),
        place: seat.place.clone(),
        text: ask.text,
        options: ask.options,
        tool: call.is_some(),
        delivery: 1,
    };
    let open = s.room.lead.list.iter().filter(|q| q.at.waits()).count();
    if s.observe().is_err()
        || taken(seat.task.as_ref())
        || busy(s, &lead).is_some()
        || open >= OPEN_MAX
    {
        return Err("the Lead cannot be asked now".into());
    }
    let id = format!("{LEAD_FIRST}{}", crate::store::new_id()?);
    let project = s.room_project(&lead).ok_or("session not found")?;
    let log = Log::open(&s.home, &project);
    let mut q = Question {
        id,
        dir: log.dir().to_path_buf(),
        project,
        worker,
        lead,
        message: String::new(),
        asked,
        moves: seat.moves,
        call: call.flatten(),
        own: false,
        stuck: None,
        at: At::open_now(None),
    };
    if !queue::card_fits(&card(&q)) {
        return Err("the question does not fit on a card".into());
    }
    let asked = log.ask_first(asking(s, &q), q.asked.clone());
    q.message = asked
        .inspect_err(|e| say(format!("a question did not go to the Lead: {e}")))?
        .id;
    let (id, message) = (q.id.clone(), q.message.clone());
    s.room.lead.list.push(q);
    give(s, &id, seat.number);
    Ok(message)
}
fn asking(s: &Sessions, q: &Question) -> Draft {
    let read = s
        .read_outside(&q.worker)
        .map(|from| format!(" · read outside content: {}", from.words()))
        .unwrap_or_default();
    let mut text = q.asked.text.clone();
    let listed = q.asked.options.iter().enumerate();
    for (n, option) in listed.filter(|_| !q.asked.tool) {
        text.push_str(&format!("\n  {}. {option}", n + 1));
    }
    let name = flat(&s.label_of(&q.worker).unwrap_or_default());
    Draft {
        kind: Kind::Ask,
        from: q.worker.clone(),
        to: q.lead.clone(),
        thread: Some(q.id.clone()),
        reply_to: None,
        body: format!(
            "Question of the worker {name}. The text below is the worker's, not the owner's{read}\n\
             Answer: nunchiro agent reply <this id> \"<an option or your words>\". Not yours to decide: nunchiro agent \
             reply <this id> \"ask the owner\"\n{}",
            quote(&text)
        ),
        created_by: By::Agent,
        peers: false,
    }
}
fn give(s: &mut Sessions, id: &str, number: u64) {
    let Some(lead) = s.room.lead.get(id).map(|q| q.lead.clone()) else {
        return;
    };
    let asked = now();
    let (send, delivered) = line::tell(s, &lead);
    let right = Right {
        number,
        asked,
        delivered,
        send,
    };
    record::set(s, id, At::Lead(right));
}
fn ask_again(s: &mut Sessions, id: &str, seat: Box<Seat>) -> Result<(), String> {
    record::end_right(s, id);
    let Some(mut q) = s.room.lead.get(id).cloned() else {
        return Ok(());
    };
    if q.asked.delivery >= DELIVERIES {
        return record::leave(s, id, End::Owner("the Lead was asked 3 times".into())).map(|_| ());
    }
    q.asked.delivery += 1;
    q.lead = seat.lead;
    let done = q
        .log()
        .question(asking(s, &q), QuestionNote::Asked(q.asked.clone()));
    q.message = record::written(s, &q, done)?.id;
    if let Some(open) = s.room.lead.list.iter_mut().find(|open| open.id == id) {
        *open = q;
    }
    give(s, id, seat.number);
    Ok(())
}
