//! Q10 / REMOTE-CHAT-01: the owner window's tab on a session of an SSH machine. One thread per window, started at its
//! first such frame: it runs the window's requests on remote rows in order (keys must not overtake each other), polls
//! watched PTY output over the machine's ControlMaster every `POLL` as binary frames, and relays structured remote
//! `ChatPage` updates, `SessionContext`, `Diff`, `SetMode`, and `HandoffPreview` over the same bounded channel.
use super::Lease;
use crate::{api::*, sessions::Sessions};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

// shortcut: a watched remote session is polled (one ssh request over the master per POLL); upgrade to output pushed
// on the relay stream when the relay protocol next changes.
const POLL: Duration = Duration::from_millis(250);
/// Independent remote chat polling cadence (>= 1000 ms), decoupled from PTY 250 ms / keystroke wakeups (Fable S3).
const CHAT_POLL: Duration = Duration::from_millis(1000);
/// Requests that may wait for the machine (each is an ssh round trip, run one at a time), by count and by bytes; a
/// request over either is refused, never queued (security look 11-17: the queue had no bound).
const INBOX: usize = 256;
const INBOX_BYTES: usize = 4 << 20;
/// Replies and output frames (each at most one replay) that may wait for the window. The thread stops reading the
/// machine while this many wait, so a noisy machine and a slow window never grow the core's memory.
const OUTBOX: usize = 16;
#[cfg(test)]
pub(super) const BUSY: &str = "too many requests wait for this machine";

pub(super) type Registry = Arc<Mutex<Sessions>>;

enum Msg {
    Watch {
        id: String,
        alias: String,
        after: u64,
    },
    Unwatch(String),
    UnwatchChat(String),
    Chat {
        frame: u64,
        id: String,
        alias: String,
        before: Option<u64>,
    },
    Call {
        frame: u64,
        alias: String,
        request: Box<Request>,
    },
}
/// What the window loop sends on: a reply or event (text), an output frame (binary), or an ended remote chat watch.
pub(super) enum Out {
    Text(String),
    Binary(Vec<u8>),
    ChatEnded(String, String),
}
pub(super) struct RemoteTab {
    tx: SyncSender<Msg>,
    rx: Receiver<Out>,
    /// The bytes of the requests in `tx`, counted in as they are queued and out as the thread takes them.
    queued: Arc<AtomicUsize>,
    /// What the window acked as parsed, per watched session (cumulative data bytes since its watch).
    acks: Acks,
}
type Acks = Arc<Mutex<BTreeMap<String, u64>>>;
/// A remote session is not read while the window has this much of it sent and not parsed (the local sessions' rule,
/// `UNACKED_MAX`): a machine that prints faster than the window draws never grows the window's memory. As for a local
/// session, only a window that acks is paced. The machine's replay keeps the newest output meanwhile.
pub(super) fn held(sent: u64, acked: Option<u64>) -> bool {
    acked.is_some_and(|acked| sent.saturating_sub(acked) > super::UNACKED_MAX)
}
fn weight(msg: &Msg) -> usize {
    match msg {
        Msg::Call { alias, request, .. } => {
            256 + alias.len() + crate::machines::chat_relay::request_weight(request)
        }
        Msg::Watch { id, alias, .. } | Msg::Chat { id, alias, .. } => 256 + id.len() + alias.len(),
        Msg::Unwatch(id) | Msg::UnwatchChat(id) => 256 + id.len(),
    }
}
impl RemoteTab {
    pub(super) fn start(
        registry: &Registry,
        home: &Path,
        stopping: &Arc<AtomicBool>,
        lease: Arc<Lease>,
    ) -> Self {
        let (tx, inbox) = sync_channel(INBOX);
        let (outbox, rx) = sync_channel(OUTBOX);
        let queued = Arc::new(AtomicUsize::new(0));
        let taken = queued.clone();
        let acks = Acks::default();
        let acked = acks.clone();
        let (registry, home, stopping) = (registry.clone(), home.to_path_buf(), stopping.clone());
        // The window loop drops `tx` when it ends; the thread ends at its next wait (its lease keeps the place till then).
        let _ = thread::Builder::new().spawn(move || {
            let _lease = lease;
            run(&registry, &home, &stopping, &inbox, &outbox, &taken, &acked);
        });
        Self {
            tx,
            rx,
            queued,
            acks,
        }
    }
    /// The window parsed `bytes` of a watched remote session's output since its watch.
    pub(super) fn ack(&self, id: &str, bytes: u64) {
        if let Ok(mut acks) = self.acks.lock() {
            let at = acks.entry(id.into()).or_default();
            *at = (*at).max(bytes);
        }
    }
    /// Queues one message for the thread, or refuses it when the queue is at its bound.
    fn put(&self, msg: Msg) -> Result<(), String> {
        let bytes = weight(&msg);
        if self.queued.fetch_add(bytes, Ordering::SeqCst) + bytes > INBOX_BYTES
            || self.tx.try_send(msg).is_err()
        {
            self.queued.fetch_sub(bytes, Ordering::SeqCst);
            // A literal: the window's refusal check (web/tests/core-reasons.ts) reads refusal texts from the source.
            return Err("too many requests wait for this machine".into());
        }
        Ok(())
    }
    pub(super) fn watch(&self, id: String, alias: String, after: u64) -> Result<(), String> {
        self.put(Msg::Watch { id, alias, after })
    }
    pub(super) fn unwatch(&self, id: String) -> Result<(), String> {
        self.put(Msg::Unwatch(id))
    }
    pub(super) fn unwatch_chat(&self, id: String) -> Result<(), String> {
        self.put(Msg::UnwatchChat(id))
    }
    pub(super) fn chat(
        &self,
        frame: u64,
        id: String,
        alias: String,
        before: Option<u64>,
    ) -> Result<(), String> {
        self.put(Msg::Chat {
            frame,
            id,
            alias,
            before,
        })
    }
    pub(super) fn call(&self, frame: u64, alias: String, request: Request) -> Result<(), String> {
        self.put(Msg::Call {
            frame,
            alias,
            request: Box::new(request),
        })
    }
    pub(super) fn ready(&self) -> Option<Out> {
        self.rx.try_recv().ok()
    }
}

struct Watch {
    alias: String,
    cursor: u64,
    replay: bool,
    /// Data bytes sent to the window since the watch.
    sent: u64,
}
struct ChatWatch {
    alias: String,
    after: u64,
    skipped: u64,
    generation: u64,
}
/// Remote session holder lookup for owner-window routing (never called for paired browsers; guarded for listed aliases).
fn holder(registry: &Registry, id: &str) -> Option<String> {
    let sessions = registry.lock().ok()?;
    crate::machines::listed_holder(&sessions, id)
}
pub(super) struct TabEnv<'a> {
    pub owner: bool,
    pub registry: &'a Registry,
    pub home: &'a Path,
    pub stopping: &'a Arc<AtomicBool>,
    pub lease: &'a Arc<Lease>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct UnwatchChatFrame {
    id: u64,
    unwatch_chat: String,
}
pub(super) fn is_unwatch_chat_frame(text: &str) -> bool {
    serde_json::from_str::<UnwatchChatFrame>(text).is_ok()
}
/// Handles `ChatFrame` and `UnwatchChatFrame` on the window loop (keeps `http/mod.rs::serve` lean).
pub(super) fn try_chat_text_frame(
    text: &str,
    env: &TabEnv<'_>,
    remote: &mut Option<RemoteTab>,
    chat_watches: &mut BTreeMap<String, (u64, u64, u64)>,
    remote_chat_watches: &mut BTreeSet<String>,
) -> Option<Option<serde_json::Value>> {
    if let Ok(frame) = serde_json::from_str::<super::ChatFrame>(text) {
        return Some(handle_chat_frame(
            frame.id,
            frame.chat,
            frame.before,
            frame.generation,
            env,
            remote,
            chat_watches,
            remote_chat_watches,
        ));
    }
    if let Ok(frame) = serde_json::from_str::<UnwatchChatFrame>(text) {
        chat_watches.remove(&frame.unwatch_chat);
        let response: Response = if remote_chat_watches.contains(&frame.unwatch_chat) {
            if let Some(tab) = remote.as_ref() {
                match tab.unwatch_chat(frame.unwatch_chat.clone()) {
                    Ok(()) => {
                        remote_chat_watches.remove(&frame.unwatch_chat);
                        Ok(Reply::Ack)
                    }
                    Err(busy) => Err(busy),
                }
            } else {
                remote_chat_watches.remove(&frame.unwatch_chat);
                Ok(Reply::Ack)
            }
        } else {
            Ok(Reply::Ack)
        };
        return Some(Some(super::refusal::reply_frame(frame.id, &response)));
    }
    None
}
/// Handles a `ChatFrame` on the window loop (remote sessions relay via `RemoteTab` for owner windows only).
#[allow(clippy::too_many_arguments)]
pub(super) fn handle_chat_frame(
    frame_id: u64,
    chat: String,
    before: Option<u64>,
    generation: Option<u64>,
    env: &TabEnv<'_>,
    remote: &mut Option<RemoteTab>,
    chat_watches: &mut BTreeMap<String, (u64, u64, u64)>,
    remote_chat_watches: &mut BTreeSet<String>,
) -> Option<serde_json::Value> {
    if env.owner
        && let Some(alias) = holder(env.registry, &chat)
    {
        let ack = |response: Response| Some(super::refusal::reply_frame(frame_id, &response));
        if before.is_none()
            && !remote_chat_watches.contains(&chat)
            && chat_watches.len() + remote_chat_watches.len() >= super::MAX_WATCHES
        {
            return ack(Err("too many watched chat sessions".into()));
        }
        let tab = remote.get_or_insert_with(|| {
            RemoteTab::start(env.registry, env.home, env.stopping, env.lease.clone())
        });
        return match tab.chat(frame_id, chat.clone(), alias, before) {
            Ok(()) => {
                if before.is_none() {
                    remote_chat_watches.insert(chat);
                }
                None
            }
            Err(busy) => ack(Err(busy)),
        };
    }
    let response: Response = (|| {
        if before.is_none()
            && !chat_watches.contains_key(&chat)
            && chat_watches.len() + remote_chat_watches.len() >= super::MAX_WATCHES
        {
            return Err("too many watched chat sessions".into());
        }
        let reply = super::read_chat(env.registry, &chat, before, None, generation)?;
        if before.is_none()
            && let Reply::ChatPage { page, .. } = &reply
        {
            chat_watches.insert(chat, (page.end, page.skipped, page.generation));
        }
        Ok(reply)
    })();
    Some(super::refusal::reply_frame(frame_id, &response))
}
/// Owner-window `SessionContext { refresh: false }` dispatch for a remote session (`refresh: true` stays local-only).
pub(super) fn try_session_context(
    env: &TabEnv<'_>,
    remote: &mut Option<RemoteTab>,
    frame_id: u64,
    id: &str,
    refresh: bool,
) -> Option<Option<serde_json::Value>> {
    if !env.owner || refresh {
        return None;
    }
    let alias = holder(env.registry, id)?;
    let tab = remote.get_or_insert_with(|| {
        RemoteTab::start(env.registry, env.home, env.stopping, env.lease.clone())
    });
    let req = Request::Chat(ChatReq::SessionContext {
        id: id.into(),
        refresh: false,
    });
    match tab.call(frame_id, alias, req) {
        Ok(()) => Some(None),
        Err(busy) => {
            let response: Response = Err(busy);
            Some(Some(super::refusal::reply_frame(frame_id, &response)))
        }
    }
}
/// Keys typed in the terminal (not the composer, nothing seen): the session and the text, for joining with the next.
fn plain_keys(request: &Request) -> Option<(&String, &String)> {
    match request {
        Request::Chat(ChatReq::SendText {
            id,
            text,
            seen,
            composer: false,
            ..
        }) if seen.is_empty() => Some((id, text)),
        _ => None,
    }
}

fn next_wake(
    now: Instant,
    has_pty: bool,
    has_chat: bool,
    due: Instant,
    next_chat_poll: Instant,
) -> Duration {
    let wake_at = match (has_pty, has_chat) {
        (true, true) => due.min(next_chat_poll),
        (true, false) => due,
        (false, true) => next_chat_poll,
        (false, false) => now + POLL,
    };
    wake_at.saturating_duration_since(now)
}

fn run(
    registry: &Registry,
    home: &Path,
    stopping: &Arc<AtomicBool>,
    inbox: &Receiver<Msg>,
    outbox: &SyncSender<Out>,
    queued: &AtomicUsize,
    acks: &Acks,
) {
    let took = |msg: Msg| {
        queued.fetch_sub(weight(&msg), Ordering::SeqCst);
        msg
    };
    let mut watches: BTreeMap<String, Watch> = BTreeMap::new();
    let mut chat_watches: BTreeMap<String, ChatWatch> = BTreeMap::new();
    let mut backlog = VecDeque::new();
    let mut due = Instant::now();
    let mut next_chat_poll = Instant::now() + CHAT_POLL;
    while !stopping.load(Ordering::SeqCst) {
        let now = Instant::now();
        let wait = next_wake(
            now,
            !watches.is_empty(),
            !chat_watches.is_empty(),
            due,
            next_chat_poll,
        );
        let next = backlog
            .pop_front()
            .map(Ok)
            .unwrap_or_else(|| inbox.recv_timeout(wait).map(took));
        match next {
            Ok(Msg::Watch { id, alias, after }) => {
                if let Ok(mut acks) = acks.lock() {
                    acks.remove(&id);
                }
                watches.insert(
                    id,
                    Watch {
                        alias,
                        cursor: after,
                        replay: true,
                        sent: 0,
                    },
                );
                due = Instant::now();
            }
            Ok(Msg::Unwatch(id)) => {
                watches.remove(&id);
                if let Ok(mut acks) = acks.lock() {
                    acks.remove(&id);
                }
            }
            Ok(Msg::UnwatchChat(id)) => {
                chat_watches.remove(&id);
            }
            Ok(Msg::Chat {
                frame,
                id,
                alias,
                before,
            }) => {
                if !handle_chat(
                    registry,
                    home,
                    stopping,
                    outbox,
                    &mut chat_watches,
                    frame,
                    id,
                    alias,
                    before,
                ) {
                    return;
                }
                next_chat_poll = Instant::now() + CHAT_POLL;
            }
            Ok(Msg::Call {
                frame,
                alias,
                request,
            }) => {
                if !handle_call(
                    registry,
                    home,
                    stopping,
                    inbox,
                    outbox,
                    &took,
                    &mut backlog,
                    frame,
                    alias,
                    request,
                ) {
                    return;
                }
                due = Instant::now();
                if !backlog.is_empty() {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if !poll_due(
            registry,
            home,
            inbox,
            outbox,
            &took,
            &mut backlog,
            &mut watches,
            &mut chat_watches,
            acks,
            &mut due,
            &mut next_chat_poll,
        ) {
            return;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn poll_due(
    registry: &Registry,
    home: &Path,
    inbox: &Receiver<Msg>,
    outbox: &SyncSender<Out>,
    took: &impl Fn(Msg) -> Msg,
    backlog: &mut VecDeque<Msg>,
    watches: &mut BTreeMap<String, Watch>,
    chat_watches: &mut BTreeMap<String, ChatWatch>,
    acks: &Acks,
    due: &mut Instant,
    next_chat_poll: &mut Instant,
) -> bool {
    let mut sent = false;
    let now = Instant::now();
    if !watches.is_empty() && now >= *due {
        *due = now + POLL;
        let Some(sent_pty) = poll_watches(registry, home, watches, acks, outbox) else {
            return false;
        };
        sent |= sent_pty;
    }
    // Drain any newly queued request/keystroke into `backlog` before running slower remote chat polls.
    if backlog.is_empty()
        && let Ok(msg) = inbox.try_recv().map(took)
    {
        backlog.push_back(msg);
    }
    if backlog.is_empty() && !chat_watches.is_empty() && Instant::now() >= *next_chat_poll {
        *next_chat_poll = Instant::now() + CHAT_POLL;
        let Some(sent_chat) = poll_chats(registry, home, chat_watches, outbox) else {
            return false;
        };
        sent |= sent_chat;
    }
    if sent {
        crate::pty::wake_windows();
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn handle_chat(
    registry: &Registry,
    home: &Path,
    stopping: &Arc<AtomicBool>,
    outbox: &SyncSender<Out>,
    chat_watches: &mut BTreeMap<String, ChatWatch>,
    frame: u64,
    id: String,
    alias: String,
    before: Option<u64>,
) -> bool {
    let raw = crate::server::remote_from_owner(
        registry,
        home,
        "",
        alias.clone(),
        None,
        Request::Chat(ChatReq::ChatPage {
            id: id.clone(),
            before,
            after: None,
        }),
        stopping,
    );
    let reply = match raw {
        Ok(Reply::ChatPage { session, page }) => {
            match crate::machines::chat_relay::validate_chat_page(&page) {
                Ok(_) => Ok(Reply::ChatPage { session, page }),
                Err(e) => Err(e),
            }
        }
        Ok(_) => Err("invalid remote chat page".into()),
        Err(e) => Err(e),
    };
    let mut ended_initial = false;
    if before.is_none() {
        if let Ok(Reply::ChatPage { page, .. }) = &reply {
            let after = page.events.last().map(|e| e.cursor).unwrap_or(page.end);
            chat_watches.insert(
                id.clone(),
                ChatWatch {
                    alias,
                    after,
                    skipped: page.skipped,
                    generation: page.generation,
                },
            );
        } else {
            chat_watches.remove(&id);
            ended_initial = true;
        }
    }
    let text = super::refusal::reply_frame(frame, &reply).to_string();
    let out = if ended_initial {
        Out::ChatEnded(id, text)
    } else {
        Out::Text(text)
    };
    if outbox.send(out).is_err() {
        return false;
    }
    crate::pty::wake_windows();
    true
}

#[allow(clippy::too_many_arguments)]
fn handle_call(
    registry: &Registry,
    home: &Path,
    stopping: &Arc<AtomicBool>,
    inbox: &Receiver<Msg>,
    outbox: &SyncSender<Out>,
    took: &impl Fn(Msg) -> Msg,
    backlog: &mut VecDeque<Msg>,
    frame: u64,
    alias: String,
    mut request: Box<Request>,
) -> bool {
    let mut frames = vec![frame];
    if let Request::Chat(ChatReq::SendText {
        id,
        text,
        seen,
        composer: false,
        ..
    }) = &mut *request
        && seen.is_empty()
    {
        while let Ok(msg) = inbox.try_recv().map(took) {
            let Msg::Call {
                frame,
                alias: a,
                request: next,
            } = &msg
            else {
                backlog.push_back(msg);
                break;
            };
            match plain_keys(next) {
                Some((i, t))
                    if *a == alias
                        && i == id
                        && text.len() + t.len() <= crate::pty::INPUT_BYTES =>
                {
                    text.push_str(t);
                    frames.push(*frame);
                }
                _ => {
                    backlog.push_back(msg);
                    break;
                }
            }
        }
    }
    let response = dispatch_tab_request(registry, home, alias, *request, stopping);
    for frame in frames {
        let text = super::refusal::reply_value_frame(frame, &response).to_string();
        if outbox.send(Out::Text(text)).is_err() {
            return false;
        }
    }
    crate::pty::wake_windows();
    if backlog.is_empty()
        && let Ok(msg) = inbox.try_recv().map(took)
    {
        backlog.push_back(msg);
    }
    true
}

fn poll_watches(
    registry: &Registry,
    home: &Path,
    watches: &mut BTreeMap<String, Watch>,
    acks: &Acks,
    outbox: &SyncSender<Out>,
) -> Option<bool> {
    let (mut ended, mut sent) = (vec![], false);
    let acked = acks.lock().map(|a| a.clone()).unwrap_or_default();
    for (id, w) in watches.iter_mut() {
        if held(w.sent, acked.get(id).copied()) {
            continue;
        }
        match crate::machines::read_output(registry, home, &w.alias, id, w.cursor) {
            Ok((data, start, end, truncated)) if w.replay || !data.is_empty() || truncated => {
                let frame = super::output_frame(id, start, end, truncated, w.replay, &data);
                outbox.send(Out::Binary(frame)).ok()?;
                w.sent += data.len() as u64;
                (w.cursor, w.replay, sent) = (end, false, true);
            }
            Ok(_) => {}
            Err(e) if e.starts_with(&format!("machine {}: ", w.alias)) => {}
            Err(error) => ended.push((id.clone(), error.chars().take(512).collect::<String>())),
        }
    }
    for (id, error) in ended {
        watches.remove(&id);
        let event = serde_json::json!({"event":"unwatched","session":id,"error":error});
        outbox.send(Out::Text(event.to_string())).ok()?;
        sent = true;
    }
    Some(sent)
}

fn read_chat_live(
    registry: &Registry,
    home: &Path,
    alias: &str,
    id: &str,
    after: Option<u64>,
) -> Result<crate::chat::Page, String> {
    let slot = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        crate::machines::up_slot(&sessions, alias)?
    };
    crate::machines::chat_relay::read_chat_live_slot(home, alias, slot, id, after)
}

/// Enforces strictly monotonic event cursors (`cursor > w.after`) and non-regressive `skipped`
/// within the same generation so a misbehaving peer can never trigger push loops (Fable S5 / Carbon S3.2).
pub(super) fn advance_chat_cursor(
    after: &mut u64,
    skipped: &mut u64,
    page: &crate::chat::Page,
) -> Result<bool, String> {
    if !page.events.is_empty() {
        let mut prev = *after;
        for ev in &page.events {
            if ev.cursor <= prev {
                return Err("invalid remote chat page".into());
            }
            prev = ev.cursor;
        }
        *after = prev;
        *skipped = (*skipped).max(page.skipped);
        return Ok(true);
    }
    if page.skipped > *skipped {
        *after = (*after).max(page.end);
        *skipped = page.skipped;
        return Ok(true);
    }
    Ok(false)
}

fn poll_chats(
    registry: &Registry,
    home: &Path,
    chat_watches: &mut BTreeMap<String, ChatWatch>,
    outbox: &SyncSender<Out>,
) -> Option<bool> {
    let (mut ended, mut sent) = (vec![], false);
    for (id, w) in chat_watches.iter_mut() {
        match read_chat_live(registry, home, &w.alias, id, Some(w.after)) {
            Ok(page) if page.generation != w.generation => {
                let fresh = match read_chat_live(registry, home, &w.alias, id, None) {
                    Ok(p) => p,
                    Err(e) if e.starts_with(&format!("machine {}: ", w.alias)) => continue,
                    Err(error) => {
                        ended.push((id.clone(), error.chars().take(512).collect::<String>()));
                        continue;
                    }
                };
                let cursor = fresh.events.last().map(|e| e.cursor).unwrap_or(fresh.end);
                let event = serde_json::json!({"event":"chat_reset","session":id,"page":fresh});
                outbox.send(Out::Text(event.to_string())).ok()?;
                (w.after, w.skipped, w.generation, sent) =
                    (cursor, fresh.skipped, fresh.generation, true);
            }
            Ok(page) => match advance_chat_cursor(&mut w.after, &mut w.skipped, &page) {
                Ok(true) => {
                    let event = serde_json::json!({"event":"chat","session":id,"page":page});
                    outbox.send(Out::Text(event.to_string())).ok()?;
                    sent = true;
                }
                Ok(false) => {}
                Err(error) => ended.push((id.clone(), error)),
            },
            Err(e) if e.starts_with(&format!("machine {}: ", w.alias)) => {}
            Err(error) => ended.push((id.clone(), error.chars().take(512).collect::<String>())),
        }
    }
    for (id, error) in ended {
        chat_watches.remove(&id);
        let event = serde_json::json!({"event":"chat_error","session":id,"error":error});
        outbox.send(Out::ChatEnded(id, event.to_string())).ok()?;
        sent = true;
    }
    Some(sent)
}

fn dispatch_tab_request(
    registry: &Registry,
    home: &Path,
    alias: String,
    request: Request,
    stopping: &Arc<AtomicBool>,
) -> serde_json::Value {
    let reply = if matches!(request, Request::Approval(ApprovalReq::WindowAnswer { .. })) {
        crate::machines::dispatch_window_answer(registry, home, alias, request, stopping)
    } else {
        crate::server::remote_from_owner(registry, home, "", alias, None, request, stopping)
    };
    serde_json::to_value(reply).unwrap_or_default()
}

#[cfg(test)]
pub(super) const INBOX_TEST: usize = INBOX;
#[cfg(test)]
pub(super) const CHAT_POLL_TEST: Duration = CHAT_POLL;
#[cfg(test)]
pub(super) const POLL_TEST: Duration = POLL;
#[cfg(test)]
pub(super) struct TestTab {
    pub tab: RemoteTab,
    _inbox: Receiver<Msg>,
    pub queued: Arc<AtomicUsize>,
}
#[cfg(test)]
pub(super) fn test_tab_pair() -> TestTab {
    let (tx, inbox) = sync_channel(INBOX);
    let (_outbox, rx) = sync_channel::<Out>(OUTBOX);
    let queued = Arc::new(AtomicUsize::new(0));
    let q = queued.clone();
    TestTab {
        tab: RemoteTab {
            tx,
            rx,
            queued,
            acks: Acks::default(),
        },
        _inbox: inbox,
        queued: q,
    }
}
