//! A worker's question goes to the Lead of its project first. One stored record per question says who may answer it:
//! the Lead, until the clock or a change moves the question to Decisions; from then on only the owner.
use super::{question_body, room_file};
use crate::api::{AgentKind, Reply, Request, Response, SessionReq};
use crate::ledger::{Ask, CustodyHolder, Ledger, Task};
use crate::queue::{self, LEAD_FIRST, OwnerAsk};
use crate::room::{By, Draft, Kind, Log, Message, PERSON};
use crate::sessions::{Entry, Sessions, wake};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ANSWER_MS: u64 = 3 * 60_000;
const REACH_MS: u64 = 10 * 60_000;
const KEPT: usize = 256;
const CHECK: Duration = Duration::from_secs(1);
const LINE: &str = "a question of a worker waits for you: run nunchiro agent check";
const TO_OWNER: &str = "ask the owner";
const TOO_LATE: &str = "too late: this question was answered already or went to the owner, and then only the owner answers it";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum At {
    Lead,
    /// Taken from the Lead, its card not raised yet.
    Moving,
    Owner,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Assigned {
    pub(super) ask: Ask,
    on_task: bool,
    hash: String,
    pub(super) lead: String,
    pub(super) task: Option<String>,
    parent: Option<String>,
    /// `Ledger::watch`'s number then: a move away and back is a change too.
    moves: Option<u64>,
    place: PathBuf,
    room: PathBuf,
    pub(super) message: String,
    pub(super) send: Option<String>,
    pub(super) delivered: Option<u64>,
    pub(super) at: At,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) list: Vec<Assigned>,
    pub(super) checked: Option<Instant>,
}

impl State {
    pub(super) fn load(home: &Path) -> Self {
        let list = crate::store::read_regular(&room_file(home))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect();
        Self {
            list,
            checked: None,
        }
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
    let options = options
        .into_iter()
        .flatten()
        .filter_map(|o| Some(o["label"].as_str().or(o.as_str())?.to_string()))
        .collect();
    let id = format!("ask-{}", crate::store::new_id()?);
    Ask::new(id, &question_body(input), options, worker, queue::now_ms())
}

fn content(ask: &Ask, on_task: bool) -> String {
    let mut text = ask.text.clone();
    for (n, option) in ask.options.iter().enumerate().filter(|_| on_task) {
        text.push_str(&format!("\n  {}. {option}", n + 1));
    }
    text
}

fn hash_of(content: &str) -> String {
    crate::plugins_online::sha256(content.as_bytes())
}

pub(super) fn ask_hook(s: &mut Sessions, id: &str, input: &Value, seat: Seat) -> Option<String> {
    assign(s, hook_ask(id, input).ok()?, false, seat)
}

pub(super) fn ask_task(s: &mut Sessions, task: &str, ask: &Ask) -> bool {
    hears(s, &ask.by)
        .filter(|seat| seat.task.as_ref().is_some_and(|t| t.id == task))
        .and_then(|seat| assign(s, ask.clone(), true, seat))
        .is_some()
}

fn assign(s: &mut Sessions, ask: Ask, on_task: bool, seat: Seat) -> Option<String> {
    if taken(seat.task.as_ref()) || busy(s, &seat.lead).is_some() {
        return None;
    }
    let content = content(&ask, on_task);
    let hash = hash_of(&content);
    let open = |a: &&Assigned| a.at != At::Done && a.ask.by == ask.by && a.hash == hash;
    if let Some(same) = s.room.lead.list.iter().find(open) {
        return Some(same.message.clone());
    }
    let task = seat.task.map(|t| t.id);
    let (now_on, moves) = Ledger::open(&s.home).watch(&ask.by).ok()?;
    if now_on.map(|t| t.id) != task {
        return None;
    }
    let room = s.room_project(&seat.lead)?;
    let name = wake::one_line(&s.entries.get(&ask.by)?.meta.label);
    let read = s
        .read_outside(&ask.by)
        .map(|from| format!(" · read outside content: {}", from.words()))
        .unwrap_or_default();
    let body = format!(
        "Question of the worker {name}. The text below is the worker's, not the owner's{read} · request {}\n\
         Answer: nunchiro agent reply <this id> \"<an option or your words>\". Not yours to decide: nunchiro agent reply \
         <this id> \"{TO_OWNER}\"\n{content}",
        &hash[..12]
    );
    let message = Log::open(&s.home, &room)
        .add(Draft {
            kind: Kind::Ask,
            from: ask.by.clone(),
            to: seat.lead.clone(),
            thread: Some(ask.id.clone()),
            reply_to: None,
            body,
            created_by: By::Agent,
            peers: false,
        })
        .ok()?;
    let list = &mut s.room.lead.list;
    while list.len() >= KEPT
        && let Some(old) = list.iter().position(|a| a.at == At::Done)
    {
        list.remove(old);
    }
    list.push(Assigned {
        ask,
        on_task,
        hash,
        lead: seat.lead,
        task,
        parent: seat.parent,
        moves,
        place: seat.place,
        room,
        message: message.id.clone(),
        send: None,
        delivered: None,
        at: At::Lead,
    });
    let i = s.room.lead.list.len() - 1;
    tell(s, i);
    save(s);
    Some(message.id)
}

fn save(s: &mut Sessions) {
    let path = room_file(&s.home);
    let saved = crate::store::private_dir(path.parent().unwrap_or(&s.home))
        .and_then(|()| serde_json::to_vec(&s.room.lead.list).map_err(|e| e.to_string()))
        .and_then(|bytes| crate::store::atomic_write(&path, &bytes));
    if let Err(e) = saved {
        eprintln!("questions for the Lead not saved: {e}");
    }
    if let Err(e) = Ledger::open(&s.home).watch_only(|worker| waits(s, worker)) {
        eprintln!("ledger: an ended watch stays: {e}");
    }
    s.unsaved.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// The fixed line to the Lead. A Claude takes it into its running turn; `steer_now` stops the turn of every other kind,
/// so those get it as an ordinary queued line.
fn tell(s: &mut Sessions, i: usize) {
    let lead = s.room.lead.list[i].lead.clone();
    let steers = |e: &Entry| e.meta.kind == AgentKind::Claude && e.acp.is_none();
    let steer = s.entries.get(&lead).is_some_and(steers);
    let sent = if steer {
        s.steer_now(&lead, &lead, LINE.into(), &[])
    } else {
        s.send_line(&lead, &lead, LINE.into())
    };
    if let Ok(Reply::Delivery { send }) = sent {
        if steer && send.status == "queued" {
            s.send_meta.steers.insert(send.id.clone());
        }
        s.room.lead.list[i].send = Some(send.id);
    }
}

/// Takes back a line that has not reached the Lead. A paste whose Enter waits stays in the box as the core's own words,
/// which the next submit clears.
fn cancel_line(s: &mut Sessions, i: usize) {
    let a = &s.room.lead.list[i];
    let (Some(send), None) = (a.send.clone(), a.delivered) else {
        return;
    };
    let lead = a.lead.clone();
    let Some(e) = s.entries.get_mut(&lead) else {
        return;
    };
    let waits = |p: &mut crate::sessions::PendingEnter| p.send == send;
    if e.delivery.pending_enter.take_if(waits).is_some() {
        e.delivery.left_typed = true;
    }
    if e.meta.send_queue.iter().any(|r| r.id == send)
        && let Err(e) = s.finish_send(&lead, &send, "canceled")
    {
        eprintln!("the line for a question that left the Lead was not canceled: {e}");
    }
}

/// Starts the 3 minutes once the line's row says delivered (pasted and its Enter written, or an accepted ACP prompt).
fn settle(s: &mut Sessions, i: usize, now: u64) -> bool {
    let a = &s.room.lead.list[i];
    if a.delivered.is_some() {
        return false;
    }
    let status = a.send.as_ref().and_then(|send| {
        let meta = &s.entries.get(&a.lead)?.meta;
        let row = meta.send_queue.iter().chain(meta.send_log.iter());
        row.filter(|r| r.id == *send)
            .map(|r| r.status.clone())
            .next()
    });
    match status.as_deref() {
        Some("delivered") => s.room.lead.list[i].delivered = Some(now),
        Some("queued" | "attempting" | "failed") => return false,
        _ => {
            tell(s, i);
            if s.room.lead.list[i].send.is_none() {
                return false;
            }
        }
    }
    true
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

fn late(a: &Assigned, now: u64) -> Option<&'static str> {
    match a.delivered {
        Some(at) => (now.saturating_sub(at) >= ANSWER_MS).then_some("no answer in 3 minutes"),
        None => (now.saturating_sub(a.ask.at) >= REACH_MS)
            .then_some("the Lead could not be reached for 10 minutes"),
    }
}

pub(super) fn pass(s: &mut Sessions) {
    if s.room.lead.list.iter().all(|a| a.at == At::Done) {
        return;
    }
    let now = queue::now_ms();
    let full = s.room.lead.checked.is_none_or(|at| at.elapsed() >= CHECK);
    if full {
        s.room.lead.checked = Some(Instant::now());
    }
    let mut dirty = false;
    for i in 0..s.room.lead.list.len() {
        let a = &s.room.lead.list[i];
        let closed = s
            .entries
            .get(&a.ask.by)
            .is_none_or(|e| e.meta.state == crate::api::SessionState::Closed);
        match a.at {
            At::Done => {}
            At::Lead | At::Owner if closed && !a.on_task => {
                cancel_line(s, i);
                drop_card(s, i);
                s.room.lead.list[i].at = At::Done;
                dirty = true;
            }
            At::Lead => {
                dirty |= settle(s, i, now);
                let a = &s.room.lead.list[i];
                if full && let Some(why) = changed(s, a).or(busy(s, &a.lead)).or(late(a, now)) {
                    to_owner(s, i, why);
                }
            }
            At::Moving if full => dirty |= raise(s, i),
            At::Moving | At::Owner => {}
        }
    }
    if dirty {
        save(s);
    }
}

fn card_id(ask: &Ask) -> String {
    format!("{LEAD_FIRST}{}", ask.id)
}

fn drop_card(s: &mut Sessions, i: usize) {
    let card = card_id(&s.room.lead.list[i].ask);
    let mine = |d: &queue::Decision| matches!(&d.owner, Some(OwnerAsk::ItemAsk { ask_id, .. }) if *ask_id == card);
    if s.queue.owner_items().iter().any(mine)
        && let Err(e) = s.queue.answer_owner(mine)
    {
        eprintln!("the card of a closed worker's question stays: {e}");
    }
}

/// Moves the question to Decisions. The Lead loses it first, so no crash between leaves two answerers.
fn to_owner(s: &mut Sessions, i: usize, why: &str) -> Option<Message> {
    cancel_line(s, i);
    s.room.lead.list[i].at = At::Moving;
    save(s);
    let told = end_ask(s, i, format!("this question went to Decisions: {why}"));
    if raise(s, i) {
        save(s);
    }
    told
}

/// The core's own reply closes the room ask, so neither the Lead's inbox nor the 30-minute deadline sees it again.
fn end_ask(s: &Sessions, i: usize, body: String) -> Option<Message> {
    let a = &s.room.lead.list[i];
    Log::open(&s.home, &a.room)
        .event(Draft {
            kind: Kind::Reply,
            from: a.lead.clone(),
            to: PERSON.into(),
            thread: Some(a.ask.id.clone()),
            reply_to: Some(a.message.clone()),
            body,
            created_by: By::Core,
            peers: false,
        })
        .inspect_err(|e| eprintln!("room: the end of a question was not noted: {e}"))
        .ok()
}

fn raise(s: &mut Sessions, i: usize) -> bool {
    match raised(s, i) {
        Ok(at) => {
            s.room.lead.list[i].at = at;
            true
        }
        Err(e) => {
            eprintln!("a question for the owner has no card yet: {e}");
            false
        }
    }
}

fn raised(s: &mut Sessions, i: usize) -> Result<At, String> {
    let a = s.room.lead.list[i].clone();
    let ledger = Ledger::open(&s.home);
    let task = match &a.task {
        Some(id) => ledger.list()?.into_iter().find(|t| t.id == *id),
        None => None,
    };
    let free = |t: &Task| t.closed.is_none() && t.ask.as_ref().is_none_or(|x| x.id == a.ask.id);
    if let Some(open) = task.as_ref().filter(|t| free(t)) {
        let updated = ledger.change_task_with_wakes(&open.id, |t, _| {
            if !free(t) {
                return Err("the task changed".into());
            }
            if t.ask.is_some() {
                return Ok(false);
            }
            t.set_ask(a.ask.clone())?;
            t.updated = queue::now_ms();
            Ok(true)
        })?;
        s.ask_item(&a.ask.by, &updated, updated.ask.as_ref().unwrap_or(&a.ask))?;
        crate::events::tasks(&updated.place);
        return Ok(At::Done);
    }
    let name = || {
        let label = s.entries.get(&a.ask.by).map(|e| e.meta.label.as_str());
        wake::one_line(label.unwrap_or("a worker"))
    };
    let title = task.map_or_else(name, |t| t.title);
    let card = OwnerAsk::ItemAsk {
        task: a.task.unwrap_or_default(),
        title,
        place: a.place,
        ask_id: card_id(&a.ask),
        text: a.ask.text,
        options: a.ask.options,
        by: a.ask.by.clone(),
    };
    s.queue.ask_owner(&a.ask.by, card)?;
    Ok(At::Owner)
}

pub(super) fn reply(
    s: &mut Sessions,
    room: &Path,
    ask: &Message,
    body: &str,
) -> Option<Result<Message, String>> {
    let mine = |a: &Assigned| a.message == ask.id && a.room == room;
    let i = s.room.lead.list.iter().position(mine)?;
    Some(answer(s, i, ask, body))
}

fn answer(s: &mut Sessions, i: usize, ask: &Message, body: &str) -> Result<Message, String> {
    let a = s.room.lead.list[i].clone();
    if a.at != At::Lead {
        return Err(TOO_LATE.into());
    }
    let content = content(&a.ask, a.on_task);
    let same = hash_of(&content) == a.hash && ask.body.ends_with(&content);
    let why = changed(s, &a)
        .or((!same).then_some("the request changed"))
        .or(late(&a, queue::now_ms()));
    if let Some(why) = why {
        to_owner(s, i, why);
        return Err(format!(
            "not taken: {why}. The question went to the owner, and only the owner answers it now"
        ));
    }
    let said = body.trim();
    if said.trim_end_matches('.').eq_ignore_ascii_case(TO_OWNER) {
        return to_owner(s, i, "the Lead asks the owner")
            .ok_or_else(|| "the question went to the owner".into());
    }
    let nth = said.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    let said = nth.and_then(|n| a.ask.options.get(n)).map_or(said, |o| o);
    let to_worker = Draft {
        kind: Kind::Reply,
        from: a.lead.clone(),
        to: a.ask.by.clone(),
        thread: Some(a.ask.id.clone()),
        reply_to: Some(a.message.clone()),
        body: words("Lead", &a.ask, said),
        created_by: By::Agent,
        peers: false,
    };
    let message = Log::open(&s.home, &a.room).add(to_worker)?;
    hand_over(s, &a, &message);
    cancel_line(s, i);
    s.room.lead.list[i].at = At::Done;
    save(s);
    Ok(message)
}

fn words(who: &str, ask: &Ask, said: &str) -> String {
    format!(
        "The {who} answered your question \"{}\": {said}",
        wake::one_line(&ask.text)
    )
}

/// The worker reads its own room, which is another one when somebody else started it.
fn hand_over(s: &mut Sessions, a: &Assigned, message: &Message) {
    if let Some(own) = s.room_project(&a.ask.by).filter(|own| *own != a.room) {
        let copy = Log::open(&s.home, &own).event(Draft {
            kind: Kind::Message,
            from: message.from.clone(),
            to: a.ask.by.clone(),
            thread: Some(a.ask.id.clone()),
            reply_to: None,
            body: message.body.clone(),
            created_by: message.created_by,
            peers: false,
        });
        if let Err(e) = copy {
            eprintln!("room: an answer was not copied to its worker's room: {e}");
        }
    }
    s.room_notify(&a.ask.by);
}

pub(super) fn read(s: &mut Sessions, room: &Path, messages: &[Message]) {
    let mut dirty = false;
    for i in 0..s.room.lead.list.len() {
        let a = &s.room.lead.list[i];
        if a.at == At::Lead
            && a.delivered.is_none()
            && a.room == room
            && messages.iter().any(|m| m.id == a.message)
        {
            cancel_line(s, i);
            s.room.lead.list[i].delivered = Some(queue::now_ms());
            dirty = true;
        }
    }
    if dirty {
        save(s);
    }
}

pub(in crate::sessions) fn waits(s: &Sessions, worker: &str) -> bool {
    let mut open = s.room.lead.list.iter().filter(|a| a.at == At::Lead);
    open.any(|a| a.ask.by == worker)
}

pub(in crate::sessions) fn answer_card(
    s: &mut Sessions,
    id: &str,
    answer: &queue::Answer,
) -> Result<Option<Reply>, String> {
    let Some(OwnerAsk::ItemAsk {
        ask_id, options, ..
    }) = s.queue.owner_decision(id).and_then(|d| d.owner)
    else {
        return Ok(None);
    };
    if !ask_id.starts_with(LEAD_FIRST) {
        return Ok(None);
    }
    let said = crate::ledger::item_answer(&options, answer)?;
    let open = |a: &Assigned| a.at == At::Owner && card_id(&a.ask) == ask_id;
    let Some(i) = s.room.lead.list.iter().position(open) else {
        s.queue.answer_owner(|d| d.id == id)?;
        return Err("this question is no longer open".into());
    };
    let a = s.room.lead.list[i].clone();
    let message = Log::open(&s.home, &a.room).event(Draft {
        kind: Kind::Reply,
        from: PERSON.into(),
        to: a.ask.by.clone(),
        thread: Some(a.ask.id.clone()),
        reply_to: Some(a.message.clone()),
        body: words("owner", &a.ask, &said),
        created_by: By::Person,
        peers: false,
    })?;
    hand_over(s, &a, &message);
    s.room.lead.list[i].at = At::Done;
    save(s);
    s.queue.answer_owner(|d| d.id == id)?;
    Ok(Some(Reply::Ack))
}

/// The deny did not reach the agent, so its question shows in the terminal and in Decisions after all: the Lead's copy goes.
pub(crate) fn question_unsent(s: &mut Sessions, hook: Request) -> Response {
    if let Request::Session(SessionReq::Hook { id, payload, .. }) = &hook
        && let Ok(ask) = hook_ask(id, &payload["tool_input"])
    {
        let hash = hash_of(&content(&ask, false));
        let mine = |a: &Assigned| a.at == At::Lead && a.ask.by == *id && a.hash == hash;
        if let Some(i) = s.room.lead.list.iter().position(mine) {
            cancel_line(s, i);
            s.room.lead.list[i].at = At::Done;
            save(s);
            end_ask(
                s,
                i,
                "this question went to Decisions: the worker shows it itself".into(),
            );
        }
    }
    s.handle(hook)
}
