//! V2.5-35 (ticket 183, needs 154 items 3, 9, 13): who may write which board card. Every board request,
//! from the window, the owner's CLI and session callers alike, goes through `serve`, and every write there
//! through `check`.
//!
//! - The owner (the window, or the CLI outside every session) writes every card; no receipt needed.
//! - The coordinator of a project, a live session that is the `parent` of at least one live session in that
//!   project, writes every card of that project, Done included. Computed from the registry on every write,
//!   never from a request field; the caller is the session the core resolved from the token and peer check.
//! - Any other session moves only a card it is attached to.
//! - An agent's move into a `proof` column without a receipt lands in Review instead (`RECEIPT_NEEDED`).
//!
//! Writes and refusals land in the card history under the caller's label.
use super::{
    CODE_ITEM_MOVE_REFUSED, Column, Receipt, Snapshot, Source, State, handle_as_merging,
    handle_task_merging, items, record_refusal,
};
use crate::api::{BoardReq, BoardTaskRequest, Reply, Request, Response, Session, SessionState};
use crate::ledger::work::Named;
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

pub const RECEIPT_NEEDED: &str = "receipt needed (sha, command, result)";
/// One receipt field (sha, command, result) at most, as the store caps it (ticket 184).
pub const RECEIPT_FIELD_MAX: usize = 4096;

/// Who writes: the owner, or a session by the id the core resolved from its token and the peer check.
#[derive(Clone, Copy, Debug)]
pub enum Writer<'a> {
    Owner,
    Session(&'a str),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// Do the write, but into this column (Review) instead of the `proof` column it asked for.
    Review(String),
    Refuse(String),
}

/// One board write, as the rights check sees it.
pub struct Write<'a> {
    /// The card before the write (snapshot JSON); `None` creates one.
    pub card: Option<&'a Value>,
    /// The sessions linked to the card after the write: `session_id`, then the attachments.
    pub links: Vec<String>,
    /// The column the write puts the card in, when that changes it (or on create).
    pub to: Option<&'a str>,
    /// The card carries a receipt after the write.
    pub receipt: bool,
    /// The write only moves the card (the one write an attached session may make).
    pub move_only: bool,
}

/// The rights rule; pure, so the window and the CLI share it.
pub fn check(sessions: &[Session], columns: &[Column], writer: Writer, write: &Write) -> Verdict {
    check_as(sessions, columns, writer, write, false)
}
/// `check`, with `lead`: the caller is the seat of its place's lead (ticket 990). A lead is the coordinator of its own
/// project whether or not a worker of its is live now: in a real run it closed its workers after the merge and could
/// not move their cards to Done.
pub fn check_as(
    sessions: &[Session],
    columns: &[Column],
    writer: Writer,
    write: &Write,
    lead: bool,
) -> Verdict {
    let Writer::Session(caller) = writer else {
        return Verdict::Allow;
    };
    let live = |id: &str| {
        sessions
            .iter()
            .find(|s| s.id == id && s.state == SessionState::Running)
    };
    let refuse = |why: &str| Verdict::Refuse(why.into());
    if live(caller).is_none() {
        return refuse("caller session is not live");
    }
    let projects: BTreeSet<&Path> = sessions
        .iter()
        .filter(|s| s.state == SessionState::Running && s.parent.as_deref() == Some(caller))
        .chain(live(caller).filter(|_| lead))
        .map(|s| s.project.as_path())
        .collect();
    if projects.is_empty() {
        let attached = write.card.is_some_and(|c| {
            c["attachments"]
                .as_array()
                .is_some_and(|a| a.iter().any(|a| a["session_id"] == caller))
        });
        if !write.move_only {
            return refuse(
                "not the coordinator (no live child sessions): only the coordinator adds or edits cards",
            );
        }
        if !attached {
            return refuse("not attached to this card: a session moves only its own card");
        }
    } else {
        if let Some(card) = write.card
            && !card["project"]
                .as_str()
                .is_some_and(|p| projects.contains(Path::new(p)))
        {
            return refuse("card is in another project than your child sessions");
        }
        // Every linked session the registry knows (live or not) is in those projects, and one is live.
        let linked: Vec<&Session> = write
            .links
            .iter()
            .filter_map(|id| sessions.iter().find(|s| s.id == *id))
            .collect();
        // A lead's card may hold only sessions that ended (its workers after the merge).
        if !(lead || linked.iter().any(|s| live(&s.id).is_some()))
            || linked
                .iter()
                .any(|s| !projects.contains(s.project.as_path()))
        {
            return refuse("the card would link a session outside your child sessions' projects");
        }
    }
    if let Some(to) = write.to
        && columns.iter().any(|c| c.id == to && c.proof)
        && !write.receipt
    {
        return match review_column(columns) {
            Some(review) => Verdict::Review(review.into()),
            None => Verdict::Refuse(format!("{RECEIPT_NEEDED}; the board has no Review column")),
        };
    }
    Verdict::Allow
}

fn review_column(columns: &[Column]) -> Option<&str> {
    columns
        .iter()
        .find(|c| c.states.contains(&State::Review))
        .or_else(|| columns.iter().find(|c| c.id == "review"))
        .map(|c| c.id.as_str())
}

/// The column `board_done` moves into: the first `proof` column, else the one claiming `done`.
fn done_column(columns: &[Column]) -> Option<&str> {
    columns
        .iter()
        .find(|c| c.proof)
        .or_else(|| columns.iter().find(|c| c.states.contains(&State::Done)))
        .map(|c| c.id.as_str())
}

/// The one shared hidden-character set: bidi overrides, isolates and the Arabic letter mark, zero-width and
/// line-separator marks (Unicode Cf/Zl/Zp) reorder or hide what a reader sees (Trojan Source); tag characters are an
/// invisible text channel a model reads as ASCII. Used by board text, the wake line, the nudge line and deny notes.
pub fn hidden(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}')
}

/// A receipt is plain text: no control or hidden characters, each field 1 to `RECEIPT_FIELD_MAX` bytes.
pub fn check_receipt(receipt: &Receipt) -> Result<(), String> {
    for field in [&receipt.sha, &receipt.command, &receipt.result] {
        if field.trim().is_empty() || field.len() > RECEIPT_FIELD_MAX {
            return Err(format!(
                "receipt fields (sha, command, result) need 1 to {RECEIPT_FIELD_MAX} bytes each"
            ));
        }
        if field.chars().any(|c| c.is_control() || hidden(c)) {
            return Err("receipt must be plain text: no control characters".into());
        }
    }
    Ok(())
}

fn check_work(writer: Writer, request: &Request) -> Result<(), String> {
    let (work, new) = match request {
        Request::Board(BoardReq::BoardPut { id, work, .. }) => (work, id.is_none()),
        Request::Board(BoardReq::BoardAdd { work, .. }) => (work, true),
        _ => return Ok(()),
    };
    let named = Named {
        word: work.as_deref(),
        owner: matches!(writer, Writer::Owner),
    };
    if new {
        return named.for_new(None).map(drop);
    }
    if named.word.is_some_and(|word| !word.is_empty()) {
        return Err(
            "`nunchiro task work <id> <kind>` changes the kind of work of a card that exists"
                .into(),
        );
    }
    Ok(())
}

/// Agent-written card text (title, note, group, ref, role) has no control or hidden characters; a note keeps `\n`
/// and `\t`.
fn check_text(request: &Request) -> Result<(), String> {
    let plain = |text: &str| !text.chars().any(|c| c.is_control() || hidden(c));
    let roles =
        |list: &Option<Vec<super::Attachment>>| list.iter().flatten().all(|a| plain(&a.role));
    let ok = match request {
        Request::Board(BoardReq::BoardPut { title, note, .. }) => {
            plain(title)
                && !note
                    .chars()
                    .any(|c| (c.is_control() && c != '\n' && c != '\t') || hidden(c))
        }
        Request::Board(BoardReq::BoardAdd {
            title,
            group,
            reference,
            attachments,
            ..
        }) => {
            plain(title)
                && group.as_deref().is_none_or(plain)
                && reference.as_deref().is_none_or(plain)
                && roles(attachments)
        }
        Request::Board(BoardReq::BoardTaskPut {
            group,
            reference,
            attachments,
            ..
        }) => {
            group.as_deref().is_none_or(plain)
                && reference.as_deref().is_none_or(plain)
                && roles(attachments)
        }
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err("board text must be plain: no control characters".into())
    }
}

/// The history name of a writer: `owner`, or the session's label (its id when the label is empty, has
/// control or hidden characters or reads as the owner's).
pub(super) fn actor(sessions: &[Session], writer: Writer) -> String {
    match writer {
        Writer::Owner => "owner".into(),
        Writer::Session(id) => sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.label.trim())
            .filter(|l| {
                !l.is_empty()
                    && l.len() <= 256
                    && !l.chars().any(|c| c.is_control() || hidden(c))
                    && !["owner", "window", "user"].contains(&l.to_ascii_lowercase().as_str())
            })
            .unwrap_or(id)
            .into(),
    }
}

fn snapshot(home: &Path, sessions: &[Session], merging: &[String]) -> Result<Snapshot, String> {
    match handle_as_merging(
        home,
        sessions,
        Request::Board(BoardReq::BoardSnapshot),
        "owner",
        merging,
    )? {
        Reply::BoardSnapshot { board } => Ok(board),
        _ => Err("board snapshot expected".into()),
    }
}

fn attached(card: &Value) -> Vec<String> {
    card["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["session_id"].as_str().map(String::from))
        .collect()
}

/// The card's linked sessions: `session_id`, then the attachments.
fn links(card: &Value) -> Vec<String> {
    let mut links: Vec<String> = card["session_id"]
        .as_str()
        .map(String::from)
        .into_iter()
        .collect();
    links.extend(attached(card));
    links
}

/// Does an allowed write, into the column the verdict picked when it is `Some`.
type Perform<'a> = Box<dyn Fn(Option<String>) -> Response + 'a>;

/// Every board request; `handle_as` / `handle_task` do the write after `check` allowed it.
pub fn serve(home: &Path, sessions: &[Session], writer: Writer, request: Request) -> Response {
    serve_with_merging(home, sessions, writer, request, &[])
}

/// `serve` with active merge-card task ids so `Source::Item` derives `needs_you` accurately.
pub(crate) fn serve_with_merging(
    home: &Path,
    sessions: &[Session],
    writer: Writer,
    request: Request,
    merging: &[String],
) -> Response {
    let kind = check_work(writer, &request);
    let actor = actor(sessions, writer);
    let session = matches!(writer, Writer::Session(_));
    if !session {
        kind.clone()?;
    }
    let request = match serve_fast_path(home, sessions, writer, &actor, request, merging)? {
        Ok(reply) => return Ok(reply),
        Err(request) => request,
    };
    if session {
        check_text(&request)?;
    }
    let board = snapshot(home, sessions, merging)?;
    let (write, op) = plan_write(home, sessions, &board, writer, &actor, request, merging)?;
    let card = write
        .card
        .filter(|c| matches!(c["source"].as_str(), Some("manual" | "item")));
    let record = |to: Option<&str>, why: &str| {
        if let Some(card) = card {
            let id = card["id"].as_str().unwrap_or_default();
            let from = card["column"].as_str().unwrap_or_default();
            let to = to.unwrap_or(from);
            let res = if card["source"] == "item" {
                items::record_item_refusal(home, id, &actor, from, to, why)
            } else {
                record_refusal(home, id, &actor, to, why)
            };
            if let Err(e) = res {
                eprintln!("board: refusal not recorded: {e}");
            }
        }
    };
    let lead = is_lead_writer(home, sessions, writer);
    let verdict = check_as(sessions, &board.columns, writer, &write, lead);
    if !matches!(verdict, Verdict::Refuse(_)) {
        kind?;
    }
    match verdict {
        Verdict::Allow => op(None),
        Verdict::Review(review) => {
            record(write.to, RECEIPT_NEEDED);
            op(Some(review))
        }
        Verdict::Refuse(why) => {
            record(write.to, &why);
            Err(why)
        }
    }
}

fn is_lead_writer(home: &Path, sessions: &[Session], writer: Writer) -> bool {
    match writer {
        Writer::Session(caller) => sessions
            .iter()
            .find(|s| s.id == caller)
            .and_then(|s| s.teammate.as_deref())
            .is_some_and(|mate| {
                crate::team::Team::open(home)
                    .list()
                    .is_ok_and(|all| all.iter().any(|t| t.lead && t.id == mate))
            }),
        Writer::Owner => false,
    }
}

fn serve_fast_path(
    home: &Path,
    sessions: &[Session],
    writer: Writer,
    actor: &str,
    request: Request,
    merging: &[String],
) -> Result<Result<Reply, Request>, String> {
    let session = matches!(writer, Writer::Session(_));
    match request {
        Request::Board(BoardReq::BoardBrief { .. } | BoardReq::BoardPin { .. }) if session => {
            return Err("operation not granted".into());
        }
        Request::Board(BoardReq::BoardBrief { id }) => {
            return super::brief::serve(home, sessions, &id, None).map(Ok);
        }
        Request::Board(BoardReq::BoardPin { id, kind, expected }) => {
            return super::brief::serve(home, sessions, &id, Some((kind, expected))).map(Ok);
        }
        Request::Board(BoardReq::BoardSnapshot) => {
            return handle_as_merging(home, sessions, request, actor, merging).map(Ok);
        }
        Request::Board(BoardReq::BoardSelf) => {
            let Writer::Session(caller) = writer else {
                return Err("board self runs inside a session".into());
            };
            let mut board = snapshot(home, sessions, merging)?;
            let mine = board
                .cards
                .iter()
                .filter(|c| matches!(c["source"].as_str(), Some("manual" | "item")))
                .filter(|c| {
                    c["attachments"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|a| a["session_id"] == caller))
                })
                .max_by_key(|c| c["updated_at"].as_u64())
                .cloned();
            board.cards = mine.into_iter().collect();
            return Ok(Ok(Reply::BoardSnapshot { board }));
        }
        Request::Board(BoardReq::BoardSeen { .. })
        | Request::Board(BoardReq::BoardDelete { .. })
        | Request::Board(BoardReq::BoardColumnsPut { .. })
        | Request::Board(BoardReq::BoardSettingsPut { .. })
        | Request::Board(BoardReq::BoardUndo { .. })
            if session =>
        {
            return Err("operation not granted".into());
        }
        Request::Board(BoardReq::BoardUndo { id }) => {
            return handle_task_merging(
                home,
                sessions,
                BoardTaskRequest::BoardUndo { id },
                actor,
                merging,
            )
            .map(Ok);
        }
        Request::Board(BoardReq::BoardSeen { .. })
        | Request::Board(BoardReq::BoardDelete { .. })
        | Request::Board(BoardReq::BoardColumnsPut { .. })
        | Request::Board(BoardReq::BoardSettingsPut { .. }) => {
            return handle_as_merging(home, sessions, request, actor, merging).map(Ok);
        }
        Request::Board(BoardReq::BoardTaskPut {
            receipt: Some(Some(ref r)),
            ..
        })
        | Request::Board(BoardReq::BoardDone {
            receipt: Some(ref r),
            ..
        }) => check_receipt(r)?,
        _ => {}
    }
    if !session {
        match request {
            Request::Board(BoardReq::BoardTaskPut {
                id,
                group,
                reference,
                receipt,
                waits_on,
                attachments,
            }) => {
                let task = BoardTaskRequest::BoardTaskPut {
                    id,
                    group,
                    reference,
                    receipt,
                    waits_on,
                    attachments,
                };
                return handle_task_merging(home, sessions, task, actor, merging).map(Ok);
            }
            Request::Board(BoardReq::BoardPut { .. })
            | Request::Board(BoardReq::BoardMove { .. }) => {
                return handle_as_merging(home, sessions, request, actor, merging).map(Ok);
            }
            other => return Ok(Err(other)),
        }
    }
    Ok(Err(request))
}

fn plan_write<'a>(
    home: &'a Path,
    sessions: &'a [Session],
    board: &'a Snapshot,
    writer: Writer<'a>,
    actor: &'a str,
    request: Request,
    merging: &'a [String],
) -> Result<(Write<'a>, Perform<'a>), String> {
    let manual = |id: &str| {
        board
            .cards
            .iter()
            .find(|c| c["source"] == "manual" && c["id"] == id)
            .ok_or_else(|| format!("board card not found: {id}"))
    };
    let has_receipt = |card: &Value| !card["receipt"].is_null();
    match request {
        Request::Board(BoardReq::BoardPut {
            id,
            title,
            note,
            session_id,
            column,
            work,
        }) => plan_put(
            home, sessions, board, writer, actor, merging, id, title, note, session_id, column,
            work,
        ),
        Request::Board(BoardReq::BoardAdd {
            title,
            group,
            reference,
            waits_on,
            attachments,
            work,
        }) => Ok(plan_add(
            home,
            sessions,
            board,
            writer,
            actor,
            merging,
            title,
            group,
            reference,
            waits_on,
            attachments,
            work,
        )),
        Request::Board(BoardReq::BoardMove { source, id, column }) => plan_move(
            home, sessions, board, writer, actor, merging, source, id, column,
        ),
        Request::Board(BoardReq::BoardTaskPut {
            id,
            group,
            reference,
            receipt,
            waits_on,
            attachments,
        }) => {
            let card = manual(&id)?;
            let mut linked: Vec<String> = card["session_id"]
                .as_str()
                .map(String::from)
                .into_iter()
                .collect();
            match &attachments {
                Some(list) => linked.extend(list.iter().map(|a| a.session_id.clone())),
                None => linked.extend(attached(card)),
            }
            let task = BoardTaskRequest::BoardTaskPut {
                id,
                group,
                reference,
                receipt,
                waits_on,
                attachments,
            };
            Ok((
                Write {
                    card: Some(card),
                    links: linked,
                    to: None,
                    receipt: has_receipt(card),
                    move_only: false,
                },
                Box::new(move |_| {
                    handle_task_merging(home, sessions, task.clone(), actor, merging)
                }),
            ))
        }
        Request::Board(BoardReq::BoardDone { id, receipt }) => {
            plan_done(home, sessions, board, writer, actor, merging, id, receipt)
        }
        _ => Err("not a board request".into()),
    }
}

#[allow(clippy::too_many_arguments)]
fn plan_put<'a>(
    home: &'a Path,
    sessions: &'a [Session],
    board: &'a Snapshot,
    writer: Writer<'a>,
    actor: &'a str,
    merging: &'a [String],
    id: Option<String>,
    title: String,
    note: String,
    session_id: Option<String>,
    column: Option<String>,
    work: Option<String>,
) -> Result<(Write<'a>, Perform<'a>), String> {
    let card = id
        .as_deref()
        .map(|id| {
            board
                .cards
                .iter()
                .find(|c| c["source"] == "manual" && c["id"] == id)
                .ok_or_else(|| format!("board card not found: {id}"))
        })
        .transpose()?;
    let session_id = match writer {
        Writer::Session(caller) if id.is_none() && session_id.is_none() => Some(caller.to_string()),
        _ => session_id,
    };
    let mut linked: Vec<String> = session_id.iter().cloned().collect();
    linked.extend(card.map(attached).unwrap_or_default());
    let target = column
        .clone()
        .unwrap_or_else(|| board.columns[0].id.clone());
    let changes = card.is_none_or(|c| c["column"] != target.as_str());
    let to = changes
        .then(|| board.columns.iter().find(|c| c.id == target))
        .flatten();
    Ok((
        Write {
            card,
            links: linked,
            to: to.map(|c| c.id.as_str()),
            receipt: card.is_some_and(|c| !c["receipt"].is_null()),
            move_only: false,
        },
        Box::new(move |over: Option<String>| {
            handle_as_merging(
                home,
                sessions,
                Request::Board(BoardReq::BoardPut {
                    id: id.clone(),
                    title: title.clone(),
                    note: note.clone(),
                    session_id: session_id.clone(),
                    column: over.or_else(|| column.clone()),
                    work: work.clone(),
                }),
                actor,
                merging,
            )
        }),
    ))
}

#[allow(clippy::too_many_arguments)]
fn plan_add<'a>(
    home: &'a Path,
    sessions: &'a [Session],
    board: &'a Snapshot,
    writer: Writer<'a>,
    actor: &'a str,
    merging: &'a [String],
    title: String,
    group: Option<String>,
    reference: Option<String>,
    waits_on: Option<Vec<String>>,
    attachments: Option<Vec<super::Attachment>>,
    work: Option<String>,
) -> (Write<'a>, Perform<'a>) {
    let session_id = match writer {
        Writer::Session(caller) => Some(caller.to_string()),
        Writer::Owner => None,
    };
    let mut linked: Vec<String> = session_id.iter().cloned().collect();
    linked.extend(attachments.iter().flatten().map(|a| a.session_id.clone()));
    let before: BTreeSet<String> = board
        .cards
        .iter()
        .filter(|c| c["source"] == "manual")
        .filter_map(|c| c["id"].as_str().map(String::from))
        .collect();
    let has_task =
        group.is_some() || reference.is_some() || waits_on.is_some() || attachments.is_some();
    (
        Write {
            card: None,
            links: linked,
            to: Some(board.columns[0].id.as_str()),
            receipt: false,
            move_only: false,
        },
        Box::new(move |_| {
            let put = Request::Board(BoardReq::BoardPut {
                id: None,
                title: title.clone(),
                note: String::new(),
                session_id: session_id.clone(),
                column: None,
                work: work.clone(),
            });
            let reply = handle_as_merging(home, sessions, put, actor, merging)?;
            if !has_task {
                return Ok(reply);
            }
            let Reply::BoardSnapshot { board } = &reply else {
                return Err("board snapshot expected".into());
            };
            let id = board
                .cards
                .iter()
                .filter(|c| c["source"] == "manual" && c["title"] == title.as_str())
                .filter_map(|c| c["id"].as_str())
                .find(|id| !before.contains(*id))
                .ok_or("new board card not found")?
                .to_string();
            let task = BoardTaskRequest::BoardTaskPut {
                id: id.clone(),
                group: group.clone(),
                reference: reference.clone(),
                receipt: None,
                waits_on: waits_on.clone(),
                attachments: attachments.clone(),
            };
            handle_task_merging(home, sessions, task, actor, merging).inspect_err(|_| {
                if let Err(e) = handle_as_merging(
                    home,
                    sessions,
                    Request::Board(BoardReq::BoardDelete { id }),
                    actor,
                    merging,
                ) {
                    eprintln!("board: refused add not taken back: {e}");
                }
            })
        }),
    )
}

#[allow(clippy::too_many_arguments)]
fn plan_move<'a>(
    home: &'a Path,
    sessions: &'a [Session],
    board: &'a Snapshot,
    writer: Writer<'a>,
    actor: &'a str,
    merging: &'a [String],
    source: Source,
    id: String,
    column: String,
) -> Result<(Write<'a>, Perform<'a>), String> {
    let kind = match source {
        Source::Manual => "manual",
        Source::Session => "session",
        Source::Item => "item",
    };
    let card = board
        .cards
        .iter()
        .find(|c| c["source"] == kind && c["id"] == id.as_str())
        .or_else(|| {
            (source == Source::Manual).then(|| {
                board
                    .cards
                    .iter()
                    .find(|c| c["source"] == "item" && c["id"] == id.as_str())
            })?
        })
        .ok_or_else(|| format!("board card not found: {id}"))?;
    let actual_source = if card["source"] == "item" {
        Source::Item
    } else {
        source
    };
    if matches!(writer, Writer::Session(_))
        && card["source"] == "item"
        && card["is_code_item"] == true
    {
        let from = card["column"].as_str().unwrap_or_default();
        let _ = items::record_item_refusal(home, &id, actor, from, &column, CODE_ITEM_MOVE_REFUSED);
        return Err(
            "cannot move a code item: its column is derived from live state; use task settle, task wait, or task done"
                .into(),
        );
    }
    let to = board
        .columns
        .iter()
        .find(|c| c.id == column)
        .map(|c| c.id.as_str());
    Ok((
        Write {
            card: Some(card),
            links: links(card),
            to,
            receipt: !card["receipt"].is_null(),
            move_only: true,
        },
        Box::new(move |over: Option<String>| {
            handle_as_merging(
                home,
                sessions,
                Request::Board(BoardReq::BoardMove {
                    source: actual_source,
                    id: id.clone(),
                    column: over.unwrap_or_else(|| column.clone()),
                }),
                actor,
                merging,
            )
        }),
    ))
}

#[allow(clippy::too_many_arguments)]
fn plan_done<'a>(
    home: &'a Path,
    sessions: &'a [Session],
    board: &'a Snapshot,
    writer: Writer<'a>,
    actor: &'a str,
    merging: &'a [String],
    id: String,
    receipt: Option<Receipt>,
) -> Result<(Write<'a>, Perform<'a>), String> {
    let card = board
        .cards
        .iter()
        .find(|c| matches!(c["source"].as_str(), Some("manual" | "item")) && c["id"] == id.as_str())
        .ok_or_else(|| format!("board card not found: {id}"))?;
    let is_item = card["source"] == "item";
    let is_code = card["is_code_item"] == true;
    let to = done_column(&board.columns).ok_or("the board has no Done column")?;
    if matches!(writer, Writer::Session(_)) && is_item && is_code {
        let from = card["column"].as_str().unwrap_or_default();
        let _ = items::record_item_refusal(home, &id, actor, from, to, CODE_ITEM_MOVE_REFUSED);
        return Err(CODE_ITEM_MOVE_REFUSED.into());
    }
    let done = to.to_string();
    Ok((
        Write {
            card: Some(card),
            links: links(card),
            to: Some(to),
            receipt: receipt.is_some() || !card["receipt"].is_null(),
            move_only: true,
        },
        Box::new(move |over: Option<String>| {
            if is_item {
                if let Some(col) = over {
                    if is_code {
                        return handle_as_merging(
                            home,
                            sessions,
                            Request::Board(BoardReq::BoardSnapshot),
                            actor,
                            merging,
                        );
                    }
                    return handle_as_merging(
                        home,
                        sessions,
                        Request::Board(BoardReq::BoardMove {
                            source: Source::Item,
                            id: id.clone(),
                            column: col,
                        }),
                        actor,
                        merging,
                    );
                }
                return handle_as_merging(
                    home,
                    sessions,
                    Request::Board(BoardReq::BoardDone {
                        id: id.clone(),
                        receipt: receipt.clone(),
                    }),
                    actor,
                    merging,
                );
            }
            if over.is_none()
                && let Some(receipt) = &receipt
            {
                let put = BoardTaskRequest::BoardTaskPut {
                    id: id.clone(),
                    group: None,
                    reference: None,
                    receipt: Some(Some(receipt.clone())),
                    waits_on: None,
                    attachments: None,
                };
                handle_task_merging(home, sessions, put, actor, merging)?;
            }
            let column = over.unwrap_or_else(|| done.clone());
            handle_as_merging(
                home,
                sessions,
                Request::Board(BoardReq::BoardMove {
                    source: Source::Manual,
                    id: id.clone(),
                    column,
                }),
                actor,
                merging,
            )
        }),
    ))
}

/// Ticket 990: the caller is the seat of a lead teammate (the mark the core put on the session when it opened it).
fn is_lead(home: &Path, sessions: &[Session], writer: Writer) -> bool {
    match writer {
        Writer::Session(caller) => sessions
            .iter()
            .find(|s| s.id == caller)
            .and_then(|s| s.teammate.as_deref())
            .is_some_and(|mate| {
                crate::team::Team::open(home)
                    .list()
                    .is_ok_and(|all| all.iter().any(|t| t.lead && t.id == mate))
            }),
        Writer::Owner => false,
    }
}

/// O2-08 MF-1: an agent's board write that lands a card in a done column, with the verdict `serve` will give it.
pub(crate) struct CloseWrite {
    pub verdict: Verdict,
    pub card: Value,
}

/// O2-08 MF-1: judges `BoardDone`, `BoardMove` and `BoardPut { id, column }` the way `serve` does, so the K9 close
/// guard closes a ledger item only for a write `serve` will allow as asked. A `Review` redirect or a refusal must
/// leave the ledger alone, or the item closes while the card stays out of Done. `None`: not a write into a done
/// column, or no such card (`serve` refuses that on its own).
pub(crate) fn close_write(
    home: &Path,
    sessions: &[Session],
    caller: &str,
    request: &Request,
) -> Result<Option<CloseWrite>, String> {
    let board = snapshot(home, sessions, &[])?;
    let find = |kind: &str, id: &str| {
        board
            .cards
            .iter()
            .find(|c| c["source"] == kind && c["id"] == id)
    };
    let has_receipt = |card: &Value| !card["receipt"].is_null();
    let (card, to, links, receipt, move_only) = match request {
        Request::Board(BoardReq::BoardDone { id, receipt }) => {
            let (Some(card), Some(to)) = (
                find("manual", id).or_else(|| find("item", id)),
                done_column(&board.columns),
            ) else {
                return Ok(None);
            };
            // Agents cannot close code items via `BoardDone` (`board::handle_as` refuses with `CODE_ITEM_MOVE_REFUSED`).
            if card["source"] == "item" && card["is_code_item"] == true {
                return Ok(None);
            }
            let receipt = receipt.is_some() || has_receipt(card);
            (card, to.to_string(), links(card), receipt, true)
        }
        Request::Board(BoardReq::BoardMove { source, id, column }) => {
            let kind = match source {
                Source::Manual => "manual",
                Source::Session => "session",
                Source::Item => "item",
            };
            let Some(card) = find(kind, id).or_else(|| {
                (*source == Source::Manual)
                    .then(|| find("item", id))
                    .flatten()
            }) else {
                return Ok(None);
            };
            // Agents cannot move code items directly (`plan_move` refuses and records `CODE_ITEM_MOVE_REFUSED`).
            if card["source"] == "item" && card["is_code_item"] == true {
                return Ok(None);
            }
            (card, column.clone(), links(card), has_receipt(card), true)
        }
        Request::Board(BoardReq::BoardPut {
            id: Some(id),
            title,
            note,
            session_id,
            column: Some(column),
            work: _,
        }) => {
            check_work(Writer::Session(caller), request)?;
            // R2-NIT-1 / R3-NIT-1 / R4-MF-1: reject malformed text or a newly supplied unknown
            // session_id before the guard closes the ledger, preserving Ticket 621's `!had(sid)`
            // exemption when the card already holds a pruned/resumed creator session_id.
            check_text(request)?;
            super::validate_text(title, note)?;
            let Some(card) = find("manual", id) else {
                return Ok(None);
            };
            if let Some(sid) = session_id
                && card["session_id"].as_str() != Some(sid.as_str())
                && !sessions.iter().any(|s| s.id == *sid)
            {
                return Err("linked board session not found".into());
            }
            let mut linked: Vec<String> = session_id.iter().cloned().collect();
            linked.extend(attached(card));
            (card, column.clone(), linked, has_receipt(card), false)
        }
        _ => return Ok(None),
    };
    if !board
        .columns
        .iter()
        .any(|c| c.id == to && super::is_done(c))
    {
        return Ok(None);
    }
    let writer = Writer::Session(caller);
    let write = Write {
        card: Some(card),
        links,
        to: Some(&to),
        receipt,
        move_only,
    };
    let verdict = check_as(
        sessions,
        &board.columns,
        writer,
        &write,
        is_lead(home, sessions, writer),
    );
    Ok(Some(CloseWrite {
        verdict,
        card: card.clone(),
    }))
}
