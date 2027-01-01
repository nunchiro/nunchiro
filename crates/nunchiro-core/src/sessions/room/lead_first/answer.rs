//! An answer: its line in the log is the moment it counts; what follows from it may run again after any stop.
use super::{Next, Question, act, closed, flat, judge, quote, record, retry};
use crate::api::Reply;
use crate::ledger::{Ask, Ledger};
use crate::queue::{self, OwnerAsk};
use crate::room::{By, Draft, Kind, LEAD_FIRST, Log, Message, PERSON, QuestionNote};
use crate::sessions::Sessions;
use record::{At, End};
use std::path::Path;

const TO_OWNER: &str = "ask the owner";
const LATER: &str = "the question cannot be answered now: try again in a moment";

pub(in crate::sessions::room) fn reply(
    s: &mut Sessions,
    room: &Path,
    to: &Message,
    body: &str,
) -> Option<Result<Message, String>> {
    to.asked_first().then(|| by_lead(s, room, to, body))
}

fn refusal(log: &Log, to: &Message) -> String {
    let thread = match log.thread(&to.thread) {
        Ok(thread) => thread,
        Err(_) => return LATER.into(),
    };
    let why = match (&thread.end, &thread.ask) {
        (Some(end), _) if matches!(end.question, Some(QuestionNote::Withdrawn)) => {
            "this question was withdrawn".into()
        }
        (Some(_), _) => "this question was answered already".into(),
        _ if thread.moved => {
            "this question went to the owner, and only the owner answers it".into()
        }
        (_, Some((ask, _))) if ask.id != to.id => {
            format!(
                "this question was asked again as {}: answer that one",
                ask.id
            )
        }
        _ => return LATER.into(),
    };
    format!("too late: {why}")
}

fn by_lead(s: &mut Sessions, room: &Path, to: &Message, body: &str) -> Result<Message, String> {
    let log = Log::open(&s.home, room);
    let mine =
        |q: &&Question| q.message == to.id && q.dir == log.dir() && matches!(q.at, At::Lead(_));
    let Some(q) = s.room.lead.get(&to.thread).filter(mine).cloned() else {
        return Err(refusal(&log, to));
    };
    if body.len() > crate::room::BODY_MAX {
        return Err("body over 8 KB: write it to a file and send the path".into());
    }
    let said = Ask::clean(body);
    if said.is_empty() {
        return Err("empty answer".into());
    }
    let to_owner = said.trim_end_matches('.').eq_ignore_ascii_case(TO_OWNER);
    let nth = said.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    let text = nth.and_then(|n| q.asked.options.get(n)).unwrap_or(&said);
    q.log().mend()?;
    // Under both locks: neither the Lead nor the task changes between the check and the line.
    let checked = crate::team::Team::open(&s.home).hold_still(|| {
        Ledger::open(&s.home).hold_still(|| match judge(s, &q) {
            Next::Stay if !to_owner => Ok(write(&q, By::Agent, text)),
            next => Err(next),
        })
    })??;
    match checked {
        Ok(done) => ended(s, &q, done),
        Err(Next::Stay) => record::leave(s, &q.id, End::Owner("the Lead asks the owner".into())),
        Err(next) => {
            let why = match &next {
                Next::End(End::Owner(why) | End::Withdrawn(why)) => why.clone(),
                Next::Again(_) => "the project's Lead changed".into(),
                _ => return Err(LATER.into()),
            };
            act(s, &q.id, next)?;
            Err(format!("not taken: {why}. {}", refusal(&log, to)))
        }
    }
}

fn write(q: &Question, by: By, text: &str) -> Result<Message, String> {
    let (name, from) = match by {
        By::Person => ("owner", PERSON),
        _ => ("Lead", q.lead.as_str()),
    };
    let draft = Draft {
        kind: Kind::Reply,
        from: from.into(),
        to: q.worker.clone(),
        thread: Some(q.id.clone()),
        reply_to: Some(q.message.clone()),
        body: format!(
            "The {name} answered your question: {}\n{}",
            flat(&q.asked.text),
            quote(text)
        ),
        created_by: by,
        peers: false,
    };
    let answer = text.into();
    Log::at(&q.dir, &q.project)
        .with_task(q.asked.task.clone())
        .question(draft, QuestionNote::Answered { answer })
}
fn ended(s: &mut Sessions, q: &Question, done: Result<Message, String>) -> Result<Message, String> {
    let answer = record::written(s, q, done)?;
    record::end_right(s, &q.id);
    record::set(s, &q.id, At::Ended(Some(Box::new(answer.clone()))));
    record::step_effect(s, &q.id);
    Ok(answer)
}

pub(in crate::sessions) fn answer_card(
    s: &mut Sessions,
    item: &str,
    answer: &queue::Answer,
) -> Result<Option<Reply>, String> {
    let Some(OwnerAsk::ItemAsk {
        ask_id, options, ..
    }) = s.queue.owner_decision(item).and_then(|d| d.owner)
    else {
        return Ok(None);
    };
    if !ask_id.starts_with(LEAD_FIRST) {
        return Ok(None);
    }
    let text = Ask::clean(&crate::ledger::item_answer(&options, answer)?);
    if text.is_empty() {
        return Err("an answer requires non-empty text".into());
    }
    if let Some(q) = s.room.lead.get(&ask_id).filter(|q| q.at.waits()).cloned() {
        record::step(s, &ask_id);
        // Also while its close can still be undone: the card stays then.
        if closed(s, &q).is_some() {
            return Err("the worker that asked is closed: your answer was not given".into());
        }
    }
    match s.room.lead.get(&ask_id).cloned() {
        Some(q) if matches!(q.at, At::Owner) => {
            let done = write(&q, By::Person, &text);
            ended(s, &q, done).map(|_| Some(Reply::Ack))
        }
        Some(q) if q.at.open() => Err(LATER.into()),
        Some(_) => Err("this question was answered already".into()),
        None if !s.room.lead.unread.is_empty() => Err(LATER.into()),
        None => {
            retry(record::drop_card(s, &ask_id));
            Err("this question is no longer open".into())
        }
    }
}
