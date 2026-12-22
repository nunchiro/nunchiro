//! The ways a question leaves the Lead without an answer: to the owner's Decisions, or back to its worker.
use super::{Assigned, At, Call, commit, hash_of, let_go, line, put, say, text, tidy, wrote};
use crate::ledger::Ask;
use crate::queue::{self, OwnerAsk};
use crate::room::{By, Draft, Kind, LEAD_FIRST, Log, Message, Outcome, PERSON, QuestionNote};
use crate::sessions::Sessions;
use std::collections::BTreeSet;
use std::path::Path;

fn asked_with(d: &queue::Decision) -> Option<&str> {
    match &d.owner {
        Some(OwnerAsk::ItemAsk { ask_id, .. }) if ask_id.starts_with(LEAD_FIRST) => Some(ask_id),
        _ => None,
    }
}
pub(super) fn card_ids(s: &Sessions) -> BTreeSet<String> {
    let items = s.queue.owner_items();
    let ids = items.iter().filter_map(asked_with);
    ids.map(String::from).collect()
}
pub(super) fn drop_card(s: &mut Sessions, id: &str) {
    if card_ids(s).contains(id) {
        if let Err(e) = s.queue.answer_owner(|d| asked_with(d) == Some(id)) {
            say(format!("the card of a question that ended stays: {e}"));
        }
        wrote();
    }
}
pub(super) fn card(a: &Assigned) -> OwnerAsk {
    OwnerAsk::ItemAsk {
        task: a.task.clone().unwrap_or_default(),
        title: a.title.clone(),
        place: a.place.clone(),
        ask_id: a.ask.id.clone(),
        text: a.ask.text.clone(),
        options: a.ask.options.clone(),
        by: a.ask.by.clone(),
    }
}

pub(super) fn retry<T>(done: Result<T, String>) {
    if let Err(e) = done {
        say(format!("a question for the Lead is tried again: {e}"));
    }
}

/// Saved first: nothing after it leaves two answerers.
pub(super) fn to_owner(s: &mut Sessions, id: &str, why: &str) -> Result<(), String> {
    let Some(a) = s.room.lead.get(id).cloned() else {
        return Ok(());
    };
    put(s, id, At::Moving { why: why.into() })?;
    line::cancel(s, &a);
    tidy(s);
    retry(raise(s, id));
    Ok(())
}

pub(super) fn raise(s: &mut Sessions, id: &str) -> Result<(), String> {
    let Some(a) = s.room.lead.get(id).cloned() else {
        return Ok(());
    };
    let why = match &a.at {
        At::Moving { why } => why,
        _ => "the Lead does not have it any more",
    };
    if ending(s, &a, Outcome::Moved)?.is_none() {
        end(s, &a, Outcome::Moved, why)?;
    }
    if !card_ids(s).contains(id) {
        s.queue.ask_owner(&a.ask.by, card(&a))?;
        wrote();
    }
    if a.at != At::Owner {
        put(s, id, At::Owner)?;
    }
    Ok(())
}

pub(super) fn ending(s: &Sessions, a: &Assigned, how: Outcome) -> Result<Option<Message>, String> {
    let mine = |m: &Message| m.thread == a.ask.id && m.outcome() == Some(how);
    Ok(Log::open(&s.home, &a.room).find(mine)?.pop())
}
fn end(s: &Sessions, a: &Assigned, how: Outcome, why: &str) -> Result<(), String> {
    let where_to = match how {
        Outcome::Moved => "went to Decisions",
        _ => "was withdrawn",
    };
    let draft = Draft {
        kind: Kind::Reply,
        from: a.lead.clone(),
        to: PERSON.into(),
        thread: Some(a.ask.id.clone()),
        reply_to: Some(a.message.clone()),
        body: format!("this question {where_to}: {why}"),
        created_by: By::Core,
        peers: false,
    };
    let note = QuestionNote {
        outcome: Some(how),
        hooks: a.events(),
        copy: None,
    };
    Log::open(&s.home, &a.room).end_first(draft, note)?;
    wrote();
    Ok(())
}

pub(super) fn withdraw(s: &mut Sessions, id: &str, why: &str) -> Result<(), String> {
    let Some(mut a) = s.room.lead.get(id).cloned() else {
        return Ok(());
    };
    let asked = |m: &Message| m.thread == a.ask.id && m.kind == Kind::Ask;
    if let Some(ask) = Log::open(&s.home, &a.room).find(asked)?.pop()
        && ending(s, &a, Outcome::Withdrawn)?.is_none()
    {
        a.message = ask.id;
        end(s, &a, Outcome::Withdrawn, why)?;
    }
    drop_card(s, id);
    line::cancel(s, &a);
    if commit(s, |list| list.retain(|a| a.ask.id != id)).is_err() {
        // `recover` lets the room win before anybody answers.
        s.room.lead.reread();
    }
    tidy(s);
    Ok(())
}

pub(super) fn unsure(s: &mut Sessions, a: &Assigned) -> Result<(), String> {
    if shown(s, a) {
        withdraw(s, &a.ask.id, "the worker shows it itself")?;
        let_go(s, a, true);
        return Ok(());
    }
    match a.at {
        At::Lead => to_owner(s, &a.ask.id, "the worker may not have been told to wait"),
        _ => Ok(()),
    }
}
fn shown(s: &Sessions, a: &Assigned) -> bool {
    let kind = queue::Kind::Question;
    s.entries.get(&a.ask.by).is_some_and(|e| {
        let (screen, asked) = (&e.observer.screen, text::asked(&a.ask.text));
        e.agent_live()
            && screen.detect(e.meta.kind).is_some_and(|d| d.kind == kind)
            && queue::asked_on_screen(&kind, &asked, &screen.text())
    })
}

pub(super) fn release(s: &mut Sessions, event: &str, today: bool) {
    let Some(held) = s.room.lead.held.remove(event) else {
        return;
    };
    if today && let Err(e) = s.handle(held.hook) {
        eprintln!("a question event was not taken: {e}");
    }
    if let Some(file) = held.file
        && let Err(e) = std::fs::remove_file(file)
    {
        eprintln!("hook journal acknowledgement cleanup failed: {e}");
    }
}

/// From the room's text alone, so it is the owner's: a lost record gives the Lead no right.
pub(super) fn orphan(s: &Sessions, room: &Path, ask: &Message) -> Assigned {
    let text = text::unquote(&ask.body);
    let options = text::options(&text);
    let label = s.entries.get(&ask.from).map(|e| e.meta.label.as_str());
    let hooks = ask.question.iter().flat_map(|q| q.hooks.iter());
    let calls: Vec<Call> = hooks
        .map(|id| Call {
            id: id.clone(),
            refused: false,
        })
        .collect();
    let mut a = Assigned {
        hash: hash_of(&text),
        ask: Ask {
            id: ask.thread.clone(),
            text,
            options,
            by: ask.from.clone(),
            at: ask.ts,
        },
        tool: !calls.is_empty(),
        calls,
        lead: ask.to.clone(),
        task: None,
        title: text::flat(label.unwrap_or("a worker")),
        parent: None,
        moves: None,
        place: room.into(),
        room: room.into(),
        message: ask.id.clone(),
        delivered: None,
        at: At::Moving {
            why: "its record was lost".into(),
        },
    };
    while !queue::card_fits(&card(&a)) && a.ask.text.pop().is_some() {}
    a
}
