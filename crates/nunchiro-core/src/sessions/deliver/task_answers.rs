//! Private task answers. Writers take the session registry, the home file lock, then the ledger.
use self::State::*;
use super::{
    AgentKind, CORE, Entry, Path, PathBuf, Sessions, box_text, incarnation_of, queue, same_words,
    store,
};
use crate::delivery::Send;
use crate::ledger::{Ask, Ledger, Task, item_ops::take_stored_answer};
use crate::outbox::effect::{FileFlock, file_lock};
use queue::view::{AskView, Block, Shape, Tier, Who};
use serde::{Deserialize, Serialize};
const FILE: &str = "task-answers.json";
const BAD: &str = "cannot read task answers";
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum State {
    Waiting,
    Sent,
    Delivered,
    NotSure,
    /// The task closed or went while the answer waited or was not sure: nothing is sent or shown any more.
    Closed,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    task: String,
    place: PathBuf,
    ask: Ask,
    answer: String,
    state: State,
    send_id: Option<String>,
    incarnation: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    version: u8,
    rows: Vec<Row>,
}
/// Every writer holds it. A damaged file is kept under a new name first, so it stops no later answer.
pub(crate) fn lock(home: &Path) -> Result<FileFlock, String> {
    let held = file_lock(&home.join(".task-answers.lock"))?;
    if read(home).is_err_and(|e| e == BAD) {
        let path = home.join(FILE);
        let judged = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        store::set_aside(&path, &judged, 0)?;
    }
    Ok(held)
}
fn read(home: &Path) -> Result<Vec<Row>, String> {
    let data = match store::read_regular(&home.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        other => other.map_err(|e| e.to_string())?,
    };
    let b: Book = serde_json::from_slice(&data).map_err(|_| BAD)?;
    let mut keys = std::collections::HashSet::new();
    let damaged = |r: &Row| {
        !store::valid_id(&r.task)
            || !store::valid_id(&r.ask.id)
            || !keys.insert(r.key())
            || r.state != Closed && (r.state == Waiting) != r.send_id.is_none()
    };
    if b.version != 1 || b.rows.iter().any(damaged) {
        return Err(BAD.into());
    }
    Ok(b.rows)
}
fn write(home: &Path, rows: Vec<Row>) -> Result<(), String> {
    let data = serde_json::to_vec(&Book { version: 1, rows }).map_err(|_| BAD)?;
    store::write_capped(&home.join(FILE), &data, store::READ_MAX)
}
pub(crate) fn save(home: &Path, t: &Task, a: &Ask, answer: &str) -> Result<bool, String> {
    let by = a.by.as_str();
    if !a.id.starts_with("ask-") || matches!(by, "core" | "user") || by.starts_with("policy:") {
        return Ok(false);
    }
    if answer.chars().count() > queue::DENY_NOTE_MAX {
        return Err(
            "an answer holds at most 500 characters: write it to a file and send the path".into(),
        );
    }
    let mut rows = read(home)?;
    if let Some(r) = rows.iter().find(|r| r.task == t.id && r.ask.id == a.id) {
        return (r.answer == answer && r.ask == *a)
            .then_some(true)
            .ok_or_else(|| "this question is no longer open".into());
    }
    while rows.len() >= 256
        && let Some(old) = rows
            .iter()
            .position(|r| matches!(r.state, Delivered | Closed))
    {
        rows.remove(old);
    }
    rows.push(Row {
        task: t.id.clone(),
        place: t.place.clone(),
        ask: a.clone(),
        answer: answer.into(),
        state: Waiting,
        send_id: None,
        incarnation: None,
    });
    crate::delivery::check_text(AgentKind::Claude, &rows[rows.len() - 1].line())?;
    write(home, rows).map(|()| true)
}
fn retire(s: &mut Sessions, task: &str, ask: &str) -> Result<(), String> {
    if let Some(id) = s.queue.card_of_ask(task, ask).map(str::to_owned) {
        s.queue.answer_owner(|i| i.id == id)?;
    }
    Ok(())
}
/// The start goes on without it: a damaged file must cost no more than the answers in it. Gives the questions that have
/// an answer, by task and id. None: the file is damaged or cannot be read, so nobody knows them at this start.
pub(crate) fn recover(s: &mut Sessions) -> Option<Vec<(String, String)>> {
    // Read first: `recovered` sets a damaged file aside, and then it looks as if there were no answers.
    let rows = read(&s.home);
    if s.home.join(FILE).exists()
        && let Err(e) = recovered(s)
    {
        eprintln!("task answers not taken up: {e}");
    }
    Some(rows.ok()?.into_iter().map(|r| (r.task, r.ask.id)).collect())
}
fn recovered(s: &mut Sessions) -> Result<(), String> {
    let _lock = lock(&s.home)?;
    let mut rows = read(&s.home)?;
    // First, and whatever the ledger says: an answer that was on its way may have arrived.
    if rows.iter().any(|r| r.state == Sent) {
        for r in rows.iter_mut().filter(|r| r.state == Sent) {
            r.state = NotSure;
        }
        write(&s.home, rows)?;
        rows = read(&s.home)?;
    }
    for t in Ledger::open(&s.home).list()? {
        if let Some(a) = &t.ask
            && let Some(r) = rows.iter().find(|r| r.task == t.id && r.ask.id == a.id)
        {
            take_stored_answer(s, &t.id, a, &r.answer)?;
        }
    }
    for r in &rows {
        retire(s, &r.task, &r.ask.id)?;
    }
    Ok(())
}
impl Row {
    fn key(&self) -> String {
        format!("answer:{}:{}", self.task, self.ask.id)
    }
    fn line(&self) -> String {
        let quoted = serde_json::json!(self.answer);
        format!("Owner answer {} {}: {quoted}", self.task, self.ask.id)
    }
    fn reason(&self, e: Option<&Entry>) -> &'static str {
        // Asked before the core kept the conversation of a question: nothing can prove later which one it was.
        if self.ask.conversation.is_none() {
            return "unsent";
        }
        let Some(e) = e.filter(|e| e.agent_live() && e.meta.kind != AgentKind::Shell) else {
            return "ended";
        };
        match &e.meta.agent_session_id {
            Some(c) if !c.is_empty() && Some(c) == self.ask.conversation.as_ref() => "waiting",
            _ => "conversation",
        }
    }
}
/// Not "closed": a task can close and leave the ledger in one save.
fn is_open(tasks: &[Task], id: &str) -> bool {
    tasks.iter().any(|t| t.id == id && t.closed.is_none())
}
/// The rows, after the ones without an open task have ended. A row on its way ends by itself first.
fn after_closes(s: &Sessions) -> Result<Vec<Row>, String> {
    let rows = read(&s.home)?;
    if !rows.iter().any(|r| matches!(r.state, Waiting | NotSure)) {
        return Ok(rows);
    }
    let ends =
        |r: &Row, tasks: &[Task]| matches!(r.state, Waiting | NotSure) && !is_open(tasks, &r.task);
    let ledger = Ledger::open(&s.home);
    let tasks = ledger.list()?;
    if !rows.iter().any(|r| ends(r, &tasks)) {
        return Ok(rows);
    }
    let _lock = lock(&s.home)?;
    let mut rows = read(&s.home)?;
    // Read after the rows, so it holds the task of each row that came in meanwhile.
    let tasks = ledger.list()?;
    for r in &mut rows {
        if ends(r, &tasks) {
            r.state = Closed;
        }
    }
    write(&s.home, rows)?;
    s.changed();
    read(&s.home)
}
pub(crate) fn tick(s: &mut Sessions) {
    // An ACP agent that ended before it showed that it took the answer.
    let gone = |e: &Entry| {
        e.meta.kind == AgentKind::Acp && (e.acp.is_none() || e.delivery.answer.is_none())
    };
    let Ok(rows) = after_closes(s) else { return };
    for r in rows {
        let id = &r.ask.by;
        if r.state == Waiting && r.reason(s.entries.get(id)) == "waiting" {
            let _ = s.send_inner(&r.key(), id, r.line(), vec![], true, false);
        } else if r.state == Sent && s.entries.get(id).is_none_or(gone) {
            let _ = finish(s, &r.send_id.unwrap_or_default(), false);
        }
    }
}
pub(crate) fn start(s: &Sessions, id: &str, send: &mut Send) -> Result<(), String> {
    let _lock = lock(&s.home)?;
    let mut rows = read(&s.home)?;
    let e = s.entries.get(id);
    let by_key = |r: &&mut Row| r.key() == send.sender;
    let r = rows.iter_mut().find(by_key).ok_or(BAD)?;
    if r.state != Waiting || r.ask.by != id || r.line() != send.content || r.reason(e) != "waiting"
    {
        return Err(BAD.into());
    }
    send.sender = CORE.into();
    send.id.insert_str(0, "answer-");
    r.state = Sent;
    r.send_id = Some(send.id.clone());
    r.incarnation = e.and_then(incarnation_of);
    let (task, ledger) = (r.task.clone(), Ledger::open(&s.home));
    // No task closes between this look and the save.
    ledger.hold_still(|| match is_open(&ledger.list()?, &task) {
        true => write(&s.home, rows),
        false => Err(BAD.into()),
    })?
}
fn sent<'a>(rows: &'a mut [Row], id: &str) -> Option<&'a mut Row> {
    rows.iter_mut()
        .find(|r| r.state == Sent && r.send_id.as_deref() == Some(id))
}
pub(in crate::sessions) fn current(home: &Path, e: &Entry, id: &str) -> bool {
    !id.starts_with("answer-")
        || read(home).is_ok_and(|mut rows| {
            sent(&mut rows, id).is_some_and(|r| {
                r.reason(Some(e)) == "waiting" && r.incarnation == incarnation_of(e)
            })
        })
}
/// The one end of a row on its way, called by the send queue for each row that leaves it: the session that was asked,
/// the first time only.
pub(crate) fn end(home: &Path, send: &str, ok: bool) -> Result<Option<String>, String> {
    if !send.starts_with("answer-") {
        return Ok(None);
    }
    let _lock = lock(home)?;
    let mut rows = read(home)?;
    let Some(r) = sent(&mut rows, send) else {
        return Ok(None);
    };
    r.state = if ok { Delivered } else { NotSure };
    let by = r.ask.by.clone();
    write(home, rows).map(|()| Some(by))
}
/// `end` in a session that goes on. Words that no Enter sent are marked as the core's own, so the next send clears them;
/// a box with other words, or one that a hand touched, is the user's.
pub(crate) fn finish(s: &mut Sessions, send: &str, ok: bool) -> Result<(), String> {
    let Some(by) = end(&s.home, send, ok)? else {
        return Ok(());
    };
    s.changed();
    let ours = |e: &&mut Entry| e.agent_live() && e.acp.is_none() && !e.delivery.input.edited();
    if let Some(e) = s.entries.get_mut(&by).filter(|e| !ok && ours(e)) {
        let shown = box_text(&e.observer.screen.text(), e.meta.kind);
        let shown = shown.filter(|t| !t.trim().is_empty());
        let mut rows = e.meta.send_queue.iter().chain(e.meta.send_log.iter());
        // Not drawn is no proof that the box is empty.
        if rows.any(|r| r.id == send && shown.as_ref().is_none_or(|t| same_words(t, &r.content))) {
            (e.delivery.left_typed, e.delivery.uncleared) = (true, true);
        }
    }
    Ok(())
}
/// The project moved: its rows follow, as its tasks do.
pub(crate) fn locate(home: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let _lock = lock(home)?;
    let mut rows = read(home)?;
    let mut moved = false;
    for r in &mut rows {
        if let Some(place) = crate::tree::moved_path(&r.place, from, to) {
            (r.place, moved) = (place, true);
        }
    }
    if moved { write(home, rows) } else { Ok(()) }
}
/// What the user may still have to do something about. A delivered row stays in the file (an older ledger can bring its
/// question back, and `recover` closes it by this row), but it has no line. The words stand only where the user may
/// have to send them by hand.
pub(crate) fn views(s: &Sessions) -> Vec<AskView> {
    let mut views = vec![];
    for r in read(&s.home).unwrap_or_default() {
        let state = match r.state {
            Waiting => r.reason(s.entries.get(&r.ask.by)),
            Sent => "sent",
            NotSure => "unknown",
            Delivered | Closed => continue,
        };
        let by_hand = matches!(state, "unknown" | "unsent");
        views.push(AskView {
            v: 1,
            id: r.key(),
            shape: Shape::Receipt,
            tier: Tier::MacOnly,
            title: r.task,
            body: if by_hand {
                vec![Block::Text { text: r.answer }]
            } else {
                vec![]
            },
            says: Some(r.ask.text),
            taint: None,
            foreign: false,
            bound: state.into(),
            evidence: None,
            expires_ms: None,
            undo_ms: None,
            actions: vec![],
            blocks: None,
            who: Who {
                session: r.ask.by,
                place: Some(r.place),
            },
            kind: "task_answer".into(),
            mac: None,
        });
    }
    views
}
