//! The open questions in memory: folded from the logs at a start, then kept with the core's own writes.
use super::{
    Asked, By, Draft, Kind, Ledger, Log, Message, Next, PERSON, QuestionNote, REACH_MS, ask_again,
    closed, judge, line, now, queue, retry, say, wrote,
};
use crate::queue::OwnerAsk;
use crate::room::NO_QUESTION;
use crate::sessions::Sessions;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const CHECK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub(in crate::sessions::room) struct Right {
    pub(super) number: u64,
    pub(in crate::sessions::room) asked: i64,
    pub(in crate::sessions::room) delivered: Option<i64>,
    pub(super) send: Option<String>,
}
#[derive(Debug, Clone)]
pub(in crate::sessions::room) enum End {
    Owner(String),
    Withdrawn(String),
}
#[derive(Debug, Clone)]
pub(in crate::sessions::room) enum At {
    Lead(Right),
    /// Nobody may answer: it is asked again, or `end` is written as soon as the log takes a line.
    Open {
        since: i64,
        end: Option<End>,
    },
    Owner,
    /// An effect of its last line is missing: an answer to hand over, or the end of its card.
    Ended(Option<Box<Message>>),
}
impl At {
    pub(super) fn open_now(end: Option<End>) -> Self {
        Self::Open { since: now(), end }
    }
    pub(super) fn open(&self) -> bool {
        matches!(self, Self::Lead(_) | Self::Open { .. })
    }
    pub(super) fn waits(&self) -> bool {
        !matches!(self, Self::Ended(_))
    }
}

#[derive(Debug, Clone)]
pub(in crate::sessions::room) struct Question {
    pub(in crate::sessions::room) id: String,
    pub(super) dir: PathBuf,
    pub(super) project: PathBuf,
    pub(super) worker: String,
    pub(in crate::sessions::room) lead: String,
    /// The newest message that asks: only its id takes an answer.
    pub(in crate::sessions::room) message: String,
    pub(in crate::sessions::room) asked: Asked,
    pub(super) moves: u64,
    pub(super) call: Option<String>,
    /// The worker shows it itself: it is withdrawn as soon as the log takes a line.
    pub(super) own: bool,
    /// Since when a failed line cannot be cut off its log.
    pub(in crate::sessions::room) stuck: Option<i64>,
    pub(in crate::sessions::room) at: At,
}
impl Question {
    pub(super) fn log(&self) -> Log {
        Log::at(&self.dir, &self.project)
    }
}

#[derive(Default)]
pub(in crate::sessions::room) struct State {
    pub(in crate::sessions::room) list: Vec<Question>,
    /// Logs that could not be read yet; the room folder itself stands for all of them.
    pub(in crate::sessions::room) unread: Vec<PathBuf>,
    pub(in crate::sessions::room) checked: Option<Instant>,
    /// The ledger's newest number when this core started: a worker with a higher one changed its task since.
    began: u64,
}
impl State {
    pub(super) fn get(&self, id: &str) -> Option<&Question> {
        self.list.iter().find(|q| q.id == id)
    }
}
pub(super) fn set(s: &mut Sessions, id: &str, at: At) {
    if let Some(q) = s.room.lead.list.iter_mut().find(|q| q.id == id) {
        q.at = at;
        s.unsaved.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Runs before the first request.
pub(in crate::sessions) fn start(s: &mut Sessions) {
    s.room.lead.began = Ledger::newest_number();
    s.room.lead.unread = vec![s.home.join("room")];
    read_logs(s);
}
fn read_logs(s: &mut Sessions) {
    let root = s.home.join("room");
    let mut left = std::mem::take(&mut s.room.lead.unread);
    if left.contains(&root) {
        match Log::folders(&s.home) {
            Ok(rooms) => left = rooms,
            Err(e) => say(format!("the rooms cannot be read for questions: {e}")),
        }
    }
    left.retain(|dir| match fold(s, dir) {
        Ok(()) => *dir == root,
        Err(e) => {
            say(format!("a room cannot be read for questions: {e}"));
            true
        }
    });
    s.room.lead.unread = left;
}
fn fold(s: &mut Sessions, dir: &Path) -> Result<(), String> {
    let log = Log::at(dir, Path::new(""));
    let threads = log.threads()?;
    let is = |project: &PathBuf| Log::open(&s.home, project).dir() == dir;
    let mut rooms = s.entries.keys().filter_map(|id| s.room_project(id));
    let known = rooms.find(is);
    let mut found = vec![];
    for (id, thread) in threads {
        let Some((ask, asked)) = thread.ask else {
            continue; // an answer from another room
        };
        if s.room.lead.get(&id).is_some() {
            continue; // asked since the log can be read again
        }
        let task = asked.task.as_deref().unwrap_or_default();
        let card = s.queue.card_of_ask(task, &id).is_some();
        let at = match thread.end {
            Some(end) => {
                let answer = matches!(end.question, Some(QuestionNote::Answered { .. }));
                let owed = answer && s.entries.contains_key(&end.to) && !log.has_read(&end);
                if !owed && !card {
                    continue;
                }
                At::Ended(owed.then_some(Box::new(end)))
            }
            None if thread.moved => At::Owner,
            None => At::open_now(card.then(|| End::Owner("it has a card already".into()))),
        };
        let project = known.clone().or(Some(asked.place.clone()).filter(is));
        found.push(Question {
            id,
            dir: dir.into(),
            project: project.unwrap_or_default(),
            // A log that is read late: what changed since the start counts.
            moves: (Ledger::open(&s.home).number(&ask.from)).min(s.room.lead.began),
            worker: ask.from,
            lead: ask.to,
            message: ask.id,
            asked,
            call: None,
            own: false,
            stuck: None,
            at,
        });
    }
    for q in found {
        let (id, asks) = (q.id.clone(), matches!(q.at, At::Open { end: None, .. }));
        s.room.lead.list.push(q);
        if !asks {
            step(s, &id);
        }
    }
    Ok(())
}
pub(in crate::sessions) fn located(s: &mut Sessions, from: &Path, to: &Path) {
    let [old, new] = [from, to].map(|p| Log::open(&s.home, p).dir().to_path_buf());
    let lead = &mut s.room.lead;
    for q in &mut lead.list {
        if let Some(place) = crate::tree::moved_path(&q.asked.place, from, to) {
            q.asked.place = place;
        }
        if q.dir == old && !old.exists() {
            (q.dir, q.project) = (new.clone(), to.into());
        }
    }
    let unread = lead.unread.iter_mut();
    unread
        .filter(|dir| **dir == old && !old.exists())
        .for_each(|dir| *dir = new.clone());
}

pub(in crate::sessions::room) fn pass(s: &mut Sessions) {
    let ids: Vec<String> = s.room.lead.list.iter().map(|q| q.id.clone()).collect();
    for id in ids {
        line::note_delivery(s, &id);
    }
    let lead = &mut s.room.lead;
    if lead.list.is_empty() && lead.unread.is_empty()
        || lead.checked.is_some_and(|at| at.elapsed() < CHECK)
    {
        return;
    }
    lead.checked = Some(Instant::now());
    if !lead.unread.is_empty() {
        read_logs(s);
    }
    let ids: Vec<String> = s.room.lead.list.iter().map(|q| q.id.clone()).collect();
    for id in ids {
        step(s, &id);
    }
}
/// Nothing happens to a question while a failed line cannot be cut off its log.
pub(super) fn step(s: &mut Sessions, id: &str) {
    let Some(q) = s.room.lead.get(id).cloned() else {
        return;
    };
    let mended = q.log().mend();
    let stuck = mended.is_err().then(|| q.stuck.unwrap_or_else(now));
    if let Some(q) = s.room.lead.list.iter_mut().find(|q| q.id == id) {
        q.stuck = stuck;
    }
    if let (Some(since), At::Lead(right)) = (stuck, &q.at)
        && now() - since >= REACH_MS
    {
        line::take_back(s, &q.lead, right); // a queued line would block a planned restart by itself
    }
    if mended.is_err() {
        return retry(mended);
    }
    let done = match &q.at {
        At::Open { end: Some(end), .. } if !q.own => leave(s, id, end.clone()).map(|_| ()),
        At::Open { since, .. } if !q.own && now() - since >= REACH_MS => {
            let why = "it could not be asked again for 10 minutes";
            leave(s, id, End::Owner(why.into())).map(|_| ())
        }
        At::Lead(_) | At::Open { .. } => {
            let next = judge(s, &q);
            act(s, id, next)
        }
        At::Owner => match closed(s, &q) {
            Some(Next::End(end @ End::Withdrawn(_))) => leave(s, id, end).map(|_| ()),
            _ => show_card(s, &q),
        },
        At::Ended(answer) => finish(s, &q, answer.as_deref()),
    };
    retry(done);
}
pub(super) fn act(s: &mut Sessions, id: &str, next: Next) -> Result<(), String> {
    match next {
        Next::Stay => line::follow(s, id),
        Next::Wait => {}
        Next::Again(seat) => return ask_again(s, id, seat),
        Next::End(end) => return leave(s, id, end).map(|_| ()),
    }
    Ok(())
}
pub(super) fn end_right(s: &mut Sessions, id: &str) {
    if let Some(q) = s.room.lead.get(id).cloned()
        && let At::Lead(right) = &q.at
    {
        line::take_back(s, &q.lead, right);
        set(s, id, At::open_now(None));
    }
}
pub(super) fn leave(s: &mut Sessions, id: &str, end: End) -> Result<Message, String> {
    end_right(s, id);
    let mut q = s.room.lead.get(id).cloned().ok_or(NO_QUESTION)?;
    if let At::Open { end: last, .. } = &mut q.at {
        *last = Some(end.clone());
        set(s, id, q.at.clone());
    }
    let (note, body, at) = match &end {
        End::Owner(why) => (
            QuestionNote::Moved,
            format!("this question went to Decisions: {why}"),
            At::Owner,
        ),
        End::Withdrawn(why) => (
            QuestionNote::Withdrawn,
            format!("this question was withdrawn: {why}"),
            At::Ended(None),
        ),
    };
    let draft = Draft {
        kind: Kind::Reply,
        from: q.lead.clone(),
        to: PERSON.into(),
        thread: Some(q.id.clone()),
        reply_to: Some(q.message.clone()),
        body,
        created_by: By::Core,
        peers: false,
    };
    let done = q.log().question(draft, note);
    let message = written(s, &q, done)?;
    set(s, id, at);
    step_effect(s, id);
    Ok(message)
}
/// A question whose thread is gone ends: nobody can answer it.
pub(super) fn written(
    s: &mut Sessions,
    q: &Question,
    done: Result<Message, String>,
) -> Result<Message, String> {
    match &done {
        Ok(message) => {
            q.log().announce(message);
        }
        Err(e) if e == NO_QUESTION => {
            end_right(s, &q.id);
            set(s, &q.id, At::Ended(None));
            step_effect(s, &q.id);
        }
        Err(_) => {}
    }
    done
}
pub(super) fn step_effect(s: &mut Sessions, id: &str) {
    if let Some(q) = s.room.lead.get(id).cloned() {
        retry(match &q.at {
            At::Owner => show_card(s, &q),
            At::Ended(answer) => finish(s, &q, answer.as_deref()),
            _ => Ok(()),
        });
    }
}

pub(super) fn card(q: &Question) -> OwnerAsk {
    OwnerAsk::ItemAsk {
        task: q.asked.task.clone().unwrap_or_default(),
        title: q.asked.title.clone(),
        place: q.asked.place.clone(),
        ask_id: q.id.clone(),
        text: q.asked.text.clone(),
        options: q.asked.options.clone(),
        by: q.worker.clone(),
    }
}
fn show_card(s: &mut Sessions, q: &Question) -> Result<(), String> {
    let task = q.asked.task.as_deref().unwrap_or_default();
    if s.queue.card_of_ask(task, &q.id).is_none() {
        s.queue.ask_owner(&q.worker, card(q))?;
        wrote();
    }
    Ok(())
}
pub(super) fn drop_card(s: &mut Sessions, id: &str) -> Result<(), String> {
    let mine = |d: &queue::Decision| matches!(&d.owner, Some(OwnerAsk::ItemAsk { ask_id, .. }) if ask_id == id);
    if s.queue.owner_items().iter().any(mine) {
        s.queue.answer_owner(mine)?;
        wrote();
    }
    Ok(())
}
fn finish(s: &mut Sessions, q: &Question, answer: Option<&Message>) -> Result<(), String> {
    let dropped = drop_card(s, &q.id);
    if let Some(answer) = answer {
        copy(s, q, answer)?;
        s.room.due.insert(answer.to.clone());
    }
    dropped?;
    s.room.lead.list.retain(|open| open.id != q.id);
    s.unsaved.store(true, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}
fn copy(s: &Sessions, q: &Question, answer: &Message) -> Result<(), String> {
    let Some(own) = s.room_project(&answer.to) else {
        return Ok(());
    };
    let log = Log::open(&s.home, &own);
    let (Some(note), true) = (&answer.question, log.dir() != q.dir) else {
        return Ok(());
    };
    if log.thread(&q.id)?.end.is_none() {
        let draft = Draft {
            kind: Kind::Message,
            from: answer.from.clone(),
            to: answer.to.clone(),
            thread: Some(q.id.clone()),
            reply_to: None,
            body: answer.body.clone(),
            created_by: answer.created_by,
            peers: false,
        };
        let copy = log.question(draft, note.clone())?;
        log.announce(&copy);
    }
    Ok(())
}

fn any(s: &Sessions, worker: &str, at: impl Fn(&At) -> bool) -> bool {
    let mut list = s.room.lead.list.iter();
    list.any(|q| q.worker == worker && at(&q.at))
}
pub(in crate::sessions) fn waits(s: &Sessions, worker: &str) -> bool {
    any(s, worker, At::open)
}
pub(in crate::sessions) fn waits_for_owner(s: &Sessions, worker: &str) -> bool {
    any(s, worker, |at| matches!(at, At::Owner))
}
/// A planned restart waits for these, but not for a log that takes no line.
pub(in crate::sessions) fn with_lead(s: &Sessions) -> usize {
    let lately = |since: i64| now() - since < REACH_MS;
    let waits = |q: &&Question| match q.at {
        At::Lead(_) => q.stuck.is_none_or(lately),
        At::Open { since, .. } => lately(since) && q.stuck.is_none_or(lately),
        _ => false,
    };
    s.room.lead.list.iter().filter(waits).count()
}
