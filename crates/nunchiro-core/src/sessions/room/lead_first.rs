//! A worker's question goes to the Lead of its project first. One stored record per question says who may answer it:
//! the Lead, until the clock or a change moves the question to Decisions; from then on only the owner.
use super::question_body;
use crate::api::{AgentKind, Request, SessionReq};
use crate::ledger::{Ask, CustodyHolder, Ledger, Task};
use crate::queue;
use crate::room::{By, Draft, Kind, LEAD_FIRST, Log, Message, Outcome, QuestionNote};
use crate::sessions::{Entry, Sessions};
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod answer;
#[cfg(test)]
pub(super) mod faults;
mod line;
mod moves;
mod record;
mod text;
#[cfg(not(test))]
use crate::store::atomic_write as write;
pub(in crate::sessions) use answer::answer_card;
pub(super) use answer::reply;
#[cfg(test)]
use faults::{write, wrote};
pub(super) use line::read;
use moves::{card, card_ids, drop_card, ending, retry};
pub(super) use record::{Assigned, At, Events, State};
use record::{Call, Held, Who, commit, put, ready};

const CHECK: Duration = Duration::from_secs(1);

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

pub(super) struct Seat {
    lead: String,
    task: Option<Task>,
    parent: Option<String>,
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
    let (task, _) = Ledger::open(&s.home).standing(worker).ok()?;
    let place = match &task {
        Some(t) => t.place.clone(),
        None => me.linked.as_ref().unwrap_or(&me.meta.project).clone(),
    };
    let lead = s.coordinator_key(&place).and_then(|k| s.seat_of(&k))?;
    if lead == worker || agent(&lead).is_none() {
        return None;
    }
    let parent = match &task {
        Some(_) => None,
        None => Some(
            s.grants
                .parents
                .get(worker)
                .filter(|p| **p == lead)?
                .clone(),
        ),
    };
    Some(Seat {
        lead,
        task,
        parent,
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
    let text = question_body(input);
    let mut ask = Ask::new(new_id()?, &text, options, worker, queue::now_ms())?;
    if ask.options.len() != given {
        // The numbers in the text would name other options.
        ask.options.clear();
    }
    Ok(ask)
}
fn new_id() -> Result<String, String> {
    Ok(format!("{LEAD_FIRST}{}", crate::store::new_id()?))
}

fn content(ask: &Ask, tool: bool) -> String {
    let mut text = ask.text.clone();
    for (n, option) in ask.options.iter().enumerate().filter(|_| !tool) {
        text.push_str(&format!("\n  {}. {option}", n + 1));
    }
    text
}

fn hash_of(content: &str) -> String {
    crate::plugins_online::sha256(content.as_bytes())
}

fn event_of(payload: &Value) -> Option<String> {
    payload["nunchiro_event_id"].as_str().map(String::from)
}

pub(super) fn ask_hook(s: &mut Sessions, id: &str, payload: &Value, seat: Seat) -> Option<String> {
    let call = Call {
        id: event_of(payload)?,
        refused: false,
    };
    let ask = hook_ask(id, &payload["tool_input"]).ok()?;
    assign(s, ask, vec![call], seat).ok()?
}

/// `None`: a new call. `Some(None)`: the worker shows it itself.
pub(super) fn again(s: &mut Sessions, payload: &Value) -> Option<Option<String>> {
    let event = event_of(payload)?;
    if !ready(s) {
        return None;
    }
    if let Some(a) = asked_by(s, &event).cloned() {
        if !a.refused() {
            retry(moves::unsure(s, &a));
        }
        return Some(s.room.lead.get(&a.ask.id).map(|a| a.message.clone()));
    }
    let knows = |m: &Message| {
        m.question
            .as_ref()
            .is_some_and(|q| q.hooks.contains(&event))
    };
    let ended = |m: &Message| m.outcome().is_some() && knows(m);
    let mut all = record::rooms(s).into_iter();
    let end = all.find_map(|room| Log::open(&s.home, &room).find(ended).ok()?.pop())?;
    Some(end.reply_to.filter(|_| {
        end.question
            .is_some_and(|q| q.outcome != Some(Outcome::Withdrawn))
    }))
}
fn asked_by<'a>(s: &'a Sessions, event: &str) -> Option<&'a Assigned> {
    let mine = |a: &&Assigned| a.calls.iter().any(|c| c.id == event);
    s.room.lead.list.iter().find(mine)
}

pub(crate) fn question_told(s: &mut Sessions, hook: Request, written: bool) {
    let event = match &hook {
        Request::Session(SessionReq::Hook { payload, .. }) => event_of(payload),
        _ => None,
    };
    let known = event.filter(|event| asked_by(s, event).is_some());
    match known {
        Some(event) if written => {
            s.room.lead.written.insert(event);
            note_refusals(s);
        }
        Some(event) => {
            let held = Held { hook, file: None };
            s.room.lead.held.insert(event.clone(), held);
            if let Some(a) = asked_by(s, &event).cloned() {
                retry(moves::unsure(s, &a));
            }
        }
        None if !written => {
            let _ = s.handle(hook);
        }
        None => {}
    }
}
fn note_refusals(s: &mut Sessions) {
    let written = std::mem::take(&mut s.room.lead.written);
    if written.is_empty() {
        return;
    }
    let calls = |list: &mut Vec<Assigned>| {
        let all = list.iter_mut().flat_map(|a| a.calls.iter_mut());
        all.filter(|c| written.contains(&c.id))
            .for_each(|c| c.refused = true);
    };
    if commit(s, calls).is_err() {
        s.room.lead.written = written;
    }
}

/// An error: the Lead may still have the question, so nobody else gets it.
pub(super) fn ask_task(s: &mut Sessions, task: &str, ask: &Ask) -> Result<bool, String> {
    let on_it = |seat: &Seat| seat.task.as_ref().is_some_and(|t| t.id == task);
    let Some(seat) = hears(s, &ask.by).filter(on_it) else {
        return Ok(false);
    };
    let mut ask = ask.clone();
    ask.id = new_id()?;
    Ok(assign(s, ask, vec![], seat)?.is_some())
}

fn assign(
    s: &mut Sessions,
    ask: Ask,
    calls: Vec<Call>,
    seat: Seat,
) -> Result<Option<String>, String> {
    if !ready(s)
        || s.observe().is_err()
        || taken(seat.task.as_ref())
        || busy(s, &seat.lead).is_some()
    {
        return Ok(None);
    }
    let Some(room) = s.room_project(&seat.lead) else {
        return Ok(None);
    };
    let name = text::flat(&s.label_of(&ask.by).unwrap_or_default());
    let mut a = Assigned {
        tool: !calls.is_empty(),
        calls,
        hash: String::new(),
        lead: seat.lead,
        title: seat.task.as_ref().map_or(name.clone(), |t| t.title.clone()),
        task: seat.task.map(|t| t.id),
        parent: seat.parent,
        moves: None,
        place: seat.place,
        room,
        message: String::new(),
        delivered: None,
        at: At::New,
        ask,
    };
    let content = content(&a.ask, a.tool);
    a.hash = hash_of(&content);
    let Ok((now_on, moves)) = Ledger::open(&s.home).watch(&a.ask.by) else {
        return Ok(None);
    };
    a.moves = moves;
    if now_on.map(|t| t.id) != a.task || !queue::card_fits(&card(&a)) {
        tidy(s);
        return Ok(None);
    }
    if let Some(same) = s.room.lead.list.iter().find(|open| same(open, &a)) {
        let (id, message) = (same.ask.id.clone(), same.message.clone());
        return Ok(join(s, &id, a.calls).then_some(message));
    }
    let asked = record::add(s, a.clone()).and_then(|()| {
        a.message = post(s, &a, &name, &content)?;
        commit(s, |list| {
            if let Some(open) = list.iter_mut().find(|o| o.ask.id == a.ask.id) {
                (open.at, open.message) = (At::Lead, a.message.clone());
            }
        })
    });
    let id = &a.ask.id;
    if asked.is_err() {
        moves::withdraw(s, id, "it could not be stored")?;
        tidy(s);
        return Ok(None);
    }
    line::start(s, id);
    line::tell(s, id);
    Ok(Some(a.message))
}
fn same(open: &Assigned, a: &Assigned) -> bool {
    open.at == At::Lead
        && (&open.ask.by, &open.lead, &open.hash) == (&a.ask.by, &a.lead, &a.hash)
        && (&open.task, open.moves, open.tool) == (&a.task, a.moves, a.tool)
}
/// False: the question is the worker's own now.
fn join(s: &mut Sessions, id: &str, calls: Vec<Call>) -> bool {
    if calls.is_empty() {
        return true;
    }
    let joined = commit(s, |list| {
        if let Some(open) = list.iter_mut().find(|a| a.ask.id == id) {
            open.calls.extend(calls);
        }
    });
    // The worker's terminal shows an unsaved call, so the Lead has to lose the question first.
    joined.is_ok() || moves::withdraw(s, id, "the worker shows it itself").is_err()
}
fn post(s: &Sessions, a: &Assigned, name: &str, content: &str) -> Result<String, String> {
    let read = s
        .read_outside(&a.ask.by)
        .map(|from| format!(" · read outside content: {}", from.words()))
        .unwrap_or_default();
    let body = format!(
        "Question of the worker {name}. The text below is the worker's, not the owner's{read} · request {}\n\
         Answer: nunchiro agent reply <this id> \"<an option or your words>\". Not yours to decide: nunchiro agent reply \
         <this id> \"ask the owner\"\n{}",
        &a.hash[..12],
        text::quote(content)
    );
    let draft = Draft {
        kind: Kind::Ask,
        from: a.ask.by.clone(),
        to: a.lead.clone(),
        thread: Some(a.ask.id.clone()),
        reply_to: None,
        body,
        created_by: By::Agent,
        peers: false,
    };
    let note = QuestionNote {
        hooks: a.events(),
        ..QuestionNote::default()
    };
    let message = Log::open(&s.home, &a.room).ask_first(draft, note)?;
    wrote();
    Ok(message.id)
}

fn tidy(s: &Sessions) {
    let waits = |worker: &str| {
        let mut list = s.room.lead.list.iter();
        list.any(|a| a.ask.by == worker && matches!(a.at, At::New | At::Lead))
    };
    if let Err(e) = Ledger::open(&s.home).watch_only(waits) {
        eprintln!("ledger: an ended watch stays: {e}");
    }
}

fn changed(s: &Sessions, a: &Assigned) -> Option<&'static str> {
    if !s.entries.get(&a.ask.by).is_some_and(Entry::agent_live) {
        return Some("the worker ended");
    }
    let Ok((task, moves)) = Ledger::open(&s.home).standing(&a.ask.by) else {
        return Some("the worker's task could not be read");
    };
    if taken(task.as_ref()) {
        return Some("the owner took the task");
    }
    if moves != a.moves || task.map(|t| t.id) != a.task {
        return Some("the worker's task changed");
    }
    match hears(s, &a.ask.by) {
        Some(seat) if seat.lead == a.lead && seat.parent == a.parent => None,
        _ => Some("the project's Lead changed"),
    }
}
/// One order everywhere: worker, task, Lead, box, time.
fn blocked(s: &Sessions, a: &Assigned) -> Option<&'static str> {
    changed(s, a)
        .or_else(|| busy(s, &a.lead))
        .or_else(|| line::late(s, a))
}

pub(super) fn pass(s: &mut Sessions) {
    let lead = &mut s.room.lead;
    if lead.idle() || lead.checked.is_some_and(|at| at.elapsed() < CHECK) {
        return;
    }
    lead.checked = Some(Instant::now());
    if !ready(s) {
        return;
    }
    note_refusals(s);
    let ids: Vec<String> = s.room.lead.list.iter().map(|a| a.ask.id.clone()).collect();
    for id in ids {
        step(s, &id);
    }
    record::take_more(s);
}
fn let_go(s: &mut Sessions, a: &Assigned, today: bool) {
    for call in &a.calls {
        moves::release(s, &call.id, today);
    }
}
fn step(s: &mut Sessions, id: &str) {
    let Some(a) = s.room.lead.get(id).cloned() else {
        return;
    };
    let closed =
        (s.entries.get(&a.ask.by)).is_none_or(|e| e.meta.state == crate::api::SessionState::Closed);
    let done = match a.at {
        At::Answering { .. } => answer::finish(s, id).map(|_| ()),
        At::New => moves::withdraw(s, id, "it was not asked").map(|()| let_go(s, &a, true)),
        _ if closed && a.tool => {
            moves::withdraw(s, id, "the worker was closed").map(|()| let_go(s, &a, false))
        }
        // A restored question has no hook connection that could still confirm its refusal.
        At::Lead if !a.refused() && !line::ours(s, id) => moves::unsure(s, &a),
        At::Lead if !a.refused() && blocked(s, &a).is_none() => Ok(()),
        At::Lead => match blocked(s, &a).or_else(|| line::deliver(s, &a)) {
            Some(why) => moves::to_owner(s, id, why),
            None => Ok(()),
        },
        At::Moving { .. } | At::Owner if a.refused() => moves::raise(s, id),
        At::Moving { .. } | At::Owner => moves::unsure(s, &a).and_then(|()| moves::raise(s, id)),
    };
    retry(done);
}

pub(in crate::sessions) fn waits(s: &Sessions, worker: &str) -> bool {
    let mut list = s.room.lead.list.iter();
    list.any(|a| a.ask.by == worker && a.at == At::Lead)
}
pub(in crate::sessions) fn waits_for_owner(s: &Sessions, worker: &str) -> bool {
    let mut list = s.room.lead.list.iter();
    list.any(|a| a.ask.by == worker && matches!(a.at, At::Moving { .. } | At::Owner))
}
