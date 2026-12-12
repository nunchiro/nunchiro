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
        Msg::Call { request, .. } => match &**request {
            Request::SendText { text, .. } => 256 + text.len(),
            _ => 4096,
        },
        _ => 256,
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
/// Remote session holder lookup for owner-window routing (never called for paired browsers).
fn holder(registry: &Registry, id: &str) -> Option<String> {
    let sessions = registry.lock().ok()?;
    crate::machines::holder(&sessions, id)
}
pub(super) struct TabEnv<'a> {
    pub owner: bool,
    pub registry: &'a Registry,
    pub home: &'a Path,
    pub stopping: &'a Arc<AtomicBool>,
    pub lease: &'a Arc<Lease>,
}
/// Handles a `ChatFrame` on the window loop (remote sessions relay via `RemoteTab` for owner windows only).
pub(super) fn handle_chat_frame(
    frame_id: u64,
    chat: String,
    before: Option<u64>,
    env: &TabEnv<'_>,
    remote: &mut Option<RemoteTab>,
    chat_watches: &mut BTreeMap<String, (u64, u64, u64)>,
    remote_chat_watches: &mut BTreeSet<String>,
) -> Option<serde_json::Value> {
    if env.owner
        && let Some(alias) = holder(env.registry, &chat)
    {
        let ack = |response: Response| Some(serde_json::json!({"id":frame_id,"response":response}));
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
        let reply = super::read_chat(env.registry, &chat, before, None, None)?;
        if before.is_none()
            && let Reply::ChatPage { page, .. } = &reply
        {
            chat_watches.insert(chat, (page.end, page.skipped, page.generation));
        }
        Ok(reply)
    })();
    Some(serde_json::json!({"id":frame_id,"response":response}))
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
    let req = Request::SessionContext {
        id: id.into(),
        refresh: false,
    };
    match tab.call(frame_id, alias, req) {
        Ok(()) => Some(None),
        Err(busy) => {
            let response: Response = Err(busy);
            Some(Some(serde_json::json!({"id":frame_id,"response":response})))
        }
    }
}
/// Keys typed in the terminal (not the composer, nothing seen): the session and the text, for joining with the next.
fn plain_keys(request: &Request) -> Option<(&String, &String)> {
    match request {
        Request::SendText {
            id,
            text,
            seen,
            composer: false,
            ..
        } if seen.is_empty() => Some((id, text)),
        _ => None,
    }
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
    while !stopping.load(Ordering::SeqCst) {
        let next = backlog.pop_front().map(Ok).unwrap_or_else(|| {
            inbox
                .recv_timeout(due.saturating_duration_since(Instant::now()))
                .map(took)
        });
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
                due = Instant::now() + POLL;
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
        if Instant::now() < due {
            continue;
        }
        due = Instant::now() + POLL;
        let Some(sent_pty) = poll_watches(registry, home, &mut watches, acks, outbox) else {
            return;
        };
        let Some(sent_chat) = poll_chats(registry, home, &mut chat_watches, outbox) else {
            return;
        };
        if sent_pty || sent_chat {
            crate::pty::wake_windows();
        }
    }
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
    let reply = crate::server::remote_from_owner(
        registry,
        home,
        "",
        alias.clone(),
        Request::ChatPage {
            id: id.clone(),
            before,
            after: None,
        },
        stopping,
    );
    if before.is_none()
        && let Ok(Reply::ChatPage { page, .. }) = &reply
    {
        let after = page.events.last().map(|e| e.cursor).unwrap_or(page.end);
        chat_watches.insert(
            id,
            ChatWatch {
                alias,
                after,
                skipped: page.skipped,
                generation: page.generation,
            },
        );
    }
    let response = serde_json::to_value(reply).unwrap_or_default();
    let text = serde_json::json!({"id":frame,"response":response}).to_string();
    if outbox.send(Out::Text(text)).is_err() {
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
    if let Request::SendText {
        id,
        text,
        seen,
        composer: false,
        ..
    } = &mut *request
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
        let text = serde_json::json!({"id":frame,"response":response}).to_string();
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
            Ok(page) if !page.events.is_empty() || page.skipped != w.skipped => {
                let cursor = page.events.last().map(|e| e.cursor).unwrap_or(page.end);
                let event = serde_json::json!({"event":"chat","session":id,"page":page});
                outbox.send(Out::Text(event.to_string())).ok()?;
                (w.after, w.skipped, sent) = (cursor, page.skipped, true);
            }
            Ok(_) => {}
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
    let reply = if matches!(request, Request::WindowAnswer { .. }) {
        crate::machines::dispatch_window_answer(registry, home, alias, request, stopping)
    } else {
        crate::server::remote_from_owner(registry, home, "", alias, request, stopping)
    };
    serde_json::to_value(reply).unwrap_or_default()
}

#[cfg(test)]
pub(super) const INBOX_TEST: usize = INBOX;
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
