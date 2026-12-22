//! An answer: saved first, then written to each room that needs it.
use super::{
    Assigned, At, Who, blocked, commit, content, drop_card, ending, hash_of, let_go, line, moves,
    put, ready, retry, text, tidy, wrote,
};
use crate::api::Reply;
use crate::ledger::{Ask, Ledger};
use crate::queue::{self, OwnerAsk};
use crate::room::{By, Draft, Kind, LEAD_FIRST, Log, Message, Outcome, PERSON, QuestionNote};
use crate::sessions::Sessions;
use std::path::Path;

const TO_OWNER: &str = "ask the owner";
const TOO_LATE: &str = "too late: this question was answered already or went to the owner, and then only the owner answers it";

pub(in crate::sessions::room) fn reply(
    s: &mut Sessions,
    room: &Path,
    to: &Message,
    body: &str,
) -> Option<Result<Message, String>> {
    to.asked_first().then(|| by_lead(s, room, to, body))
}

fn by_lead(s: &mut Sessions, room: &Path, to: &Message, body: &str) -> Result<Message, String> {
    if !ready(s) {
        return Err("the question cannot be read now: try again in a moment".into());
    }
    let mine = |a: &&Assigned| a.at == At::Lead && a.room == room && a.message == to.id;
    let a = s.room.lead.get(&to.thread).filter(mine).cloned();
    let a = a.ok_or(TOO_LATE)?;
    let id = a.ask.id.as_str();
    if !a.refused() {
        return Err("the worker is not told to wait yet: try again in a moment".into());
    }
    if body.len() > crate::room::BODY_MAX {
        return Err("body over 8 KB: write it to a file and send the path".into());
    }
    let said = Ask::clean(body);
    if said.is_empty() {
        return Err("empty answer".into());
    }
    let to_owner = said.trim_end_matches('.').eq_ignore_ascii_case(TO_OWNER);
    let nth = said.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    let text = match nth.and_then(|n| a.ask.options.get(n)) {
        Some(option) => option.clone(),
        None => said,
    };
    let content = content(&a.ask, a.tool);
    let same = hash_of(&content) == a.hash && to.body.ends_with(&text::quote(&content));
    // Under the ledger's lock: nobody takes or moves the task between the check and the save.
    let why = Ledger::open(&s.home).hold_still(|| {
        let why = blocked(s, &a).or((!same).then_some("the request changed"));
        if why.is_some() || to_owner {
            return Ok(why);
        }
        let who = Who::Lead;
        put(s, id, At::Answering { who, text }).map(|()| None)
    })??;
    if why.is_none() && !to_owner {
        return finish(s, id)
            .map_err(|e| format!("your answer is saved and reaches the worker later: {e}"));
    }
    moves::to_owner(s, id, why.unwrap_or("the Lead asks the owner"))?;
    match why {
        Some(why) => Err(format!(
            "not taken: {why}. The question went to the owner, and only the owner answers it now"
        )),
        None => ending(s, &a, Outcome::Moved)?.ok_or("the question goes to the owner".into()),
    }
}

/// May run again after any stop.
pub(super) fn finish(s: &mut Sessions, id: &str) -> Result<Message, String> {
    let a = s.room.lead.get(id).cloned().ok_or(TOO_LATE)?;
    let At::Answering { who, text } = &a.at else {
        return Err(TOO_LATE.into());
    };
    let answered = match ending(s, &a, Outcome::Answered)? {
        Some(message) => message,
        None => write_answer(s, &a, *who, text)?,
    };
    hand_over(s, &answered)?;
    drop_card(s, id);
    line::cancel(s, &a);
    retry(commit(s, |list| list.retain(|a| a.ask.id != id)));
    let_go(s, &a, false);
    tidy(s);
    Ok(answered)
}
fn write_answer(s: &Sessions, a: &Assigned, who: Who, text: &str) -> Result<Message, String> {
    let (name, from, created_by) = match who {
        Who::Lead => ("Lead", a.lead.as_str(), By::Agent),
        Who::Owner => ("owner", PERSON, By::Person),
    };
    let asked = text::flat(&a.ask.text);
    let draft = Draft {
        kind: Kind::Reply,
        from: from.into(),
        to: a.ask.by.clone(),
        thread: Some(a.ask.id.clone()),
        reply_to: Some(a.message.clone()),
        body: format!(
            "The {name} answered your question: {asked}\n{}",
            text::quote(text)
        ),
        created_by,
        peers: false,
    };
    let note = QuestionNote {
        outcome: Some(Outcome::Answered),
        hooks: a.events(),
        copy: s.room_project(&a.ask.by).filter(|own| *own != a.room),
    };
    let message = Log::open(&s.home, &a.room).end_first(draft, note)?;
    wrote();
    Ok(message)
}
pub(super) fn hand_over(s: &mut Sessions, answered: &Message) -> Result<(), String> {
    let own = answered.question.as_ref().and_then(|q| q.copy.as_ref());
    if let Some(own) = own {
        let log = Log::open(&s.home, own);
        let there =
            |m: &Message| m.thread == answered.thread && m.outcome() == Some(Outcome::Answered);
        if log.find(there)?.is_empty() {
            let draft = Draft {
                kind: Kind::Message,
                from: answered.from.clone(),
                to: answered.to.clone(),
                thread: Some(answered.thread.clone()),
                reply_to: None,
                body: answered.body.clone(),
                created_by: answered.created_by,
                peers: false,
            };
            let note = QuestionNote {
                outcome: Some(Outcome::Answered),
                ..QuestionNote::default()
            };
            log.end_first(draft, note)?;
            wrote();
        }
    }
    s.room_notify(&answered.to);
    Ok(())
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
    if !ready(s) {
        return Err("the question cannot be read now: try again in a moment".into());
    }
    let text = Ask::clean(&crate::ledger::item_answer(&options, answer)?);
    if text.is_empty() {
        return Err("an answer requires non-empty text".into());
    }
    match s.room.lead.get(&ask_id).cloned() {
        Some(a) if matches!(a.at, At::Moving { .. } | At::Owner) => {
            if !a.refused() {
                moves::unsure(s, &a)?;
            }
            if s.room.lead.get(&ask_id).is_none() {
                return Err("the worker shows this question itself now: answer it there".into());
            }
            let who = Who::Owner;
            put(s, &ask_id, At::Answering { who, text })?;
            retry(finish(s, &ask_id));
            Ok(Some(Reply::Ack))
        }
        Some(_) => Err("this question was answered already".into()),
        None => {
            drop_card(s, &ask_id);
            Err("this question is no longer open".into())
        }
    }
}
