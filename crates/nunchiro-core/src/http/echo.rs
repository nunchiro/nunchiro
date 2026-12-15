//! L4 (`p15` Lever 2): interactive terminal echo zero-batch flush helpers.
#[cfg(test)]
use super::deadline::OutputCounts;
use super::deadline::{Deadline, ECHO_FLUSH, EchoWatch};
use super::{Pace, output_frame, unacked_total};
use crate::api::{Reply, Request};
use crate::sessions::Sessions;
use std::collections::BTreeMap;
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tungstenite::Message;

/// Keeps `Deadline::echo` synchronized with `watches`/`tails` and disables fast-flush if the echo window expired,
/// the session was unwatched, or `Pace` backpressure held unread bytes back.
pub(super) fn sync(
    dl: &mut Deadline,
    watches: &BTreeMap<String, (u64, bool, Pace)>,
    tails: &BTreeMap<String, crate::pty::Tail>,
) {
    let Some(echo) = dl.echo.as_mut() else {
        return;
    };
    if !echo.active(Instant::now()) {
        dl.echo = None;
        return;
    }
    let Some(&(cursor, _, _)) = watches.get(&echo.id) else {
        dl.echo = None;
        return;
    };
    let tail = tails
        .get(&echo.id)
        .map(|t| crate::pty::Tail(Arc::clone(&t.0)));
    let effective_tail = tail.as_ref().or(echo.tail.as_ref());
    if effective_tail.is_some_and(|t| t.end() > cursor) {
        // Backpressure held back unread bytes on the echo session: drop fast-flush so `Deadline::read` never spins.
        dl.echo = None;
        return;
    }
    echo.cursor = cursor;
    if let Some(tail) = tail {
        echo.tail = Some(tail);
    }
}

/// Tags `Deadline::echo` when an interactive terminal input frame targets a watched session.
pub(super) fn tag_request(
    req: Option<&Request>,
    dl: &mut Deadline,
    watches: &BTreeMap<String, (u64, bool, Pace)>,
    tails: &BTreeMap<String, crate::pty::Tail>,
    registry: &Arc<Mutex<Sessions>>,
) {
    let target = match req {
        Some(Request::Chat(crate::api::ChatReq::SendText {
            id,
            composer: false,
            ..
        }))
        | Some(Request::Chat(crate::api::ChatReq::SendKeys { id, .. })) => id,
        _ => return,
    };
    let Some(&(cursor, _, _)) = watches.get(target) else {
        return;
    };
    let tail = tails
        .get(target)
        .map(|t| crate::pty::Tail(Arc::clone(&t.0)))
        .or_else(|| registry.lock().ok().and_then(|r| r.tail(target)));
    dl.echo = Some(EchoWatch {
        id: target.clone(),
        until: Instant::now() + ECHO_FLUSH,
        cursor,
        tail,
    });
}

/// Moves the active echo-tagged session to index 0 so tiny echo frames go out ahead of flooding sessions.
pub(super) fn prioritize(dl: &Deadline, cursors: &mut Vec<(String, (u64, bool, Pace))>) {
    if let Some(echo_id) = dl.active_echo_id(Instant::now())
        && let Some(pos) = cursors.iter().position(|(id, _)| id == echo_id)
        && pos > 0
    {
        let entry = cursors.remove(pos);
        cursors.insert(0, entry);
    }
}

/// Flushes only the active echo-tagged session on an early `echo_only` wake during `BATCH`.
#[allow(clippy::too_many_arguments)]
pub(super) fn flush_only(
    ws: &mut tungstenite::WebSocket<Deadline>,
    registry: &Arc<Mutex<Sessions>>,
    watches: &mut BTreeMap<String, (u64, bool, Pace)>,
    tails: &mut BTreeMap<String, crate::pty::Tail>,
    paced: bool,
    #[cfg(test)] output_counts: &Arc<OutputCounts>,
) -> Result<(), String> {
    let Some(echo_id) = ws
        .get_ref()
        .active_echo_id(Instant::now())
        .map(str::to_string)
    else {
        ws.get_mut().echo = None;
        return Ok(());
    };
    let Some(&(cursor, replay, mut pace)) = watches.get(&echo_id) else {
        ws.get_mut().echo = None;
        return Ok(());
    };
    let unacked_total_now: u64 = watches.values().map(|(_, _, p)| p.unacked()).sum();
    let free = paced.then(|| unacked_total().saturating_sub(unacked_total_now));
    let pending = tails.get(&echo_id).map(|t| t.end().saturating_sub(cursor));
    if !replay && pending.is_some_and(|p| pace.held(free, p)) {
        ws.get_mut().echo = None;
        return Ok(());
    }
    if !replay && pending == Some(0) {
        return Ok(());
    }
    #[cfg(test)]
    output_counts.locks.fetch_add(1, Ordering::SeqCst);
    let (out_read, tail) = {
        let registry = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        (registry.output(&echo_id, cursor), registry.tail(&echo_id))
    };
    match tail {
        Some(tail) => tails.insert(echo_id.clone(), tail),
        None => tails.remove(&echo_id),
    };
    let out_read = match out_read {
        Ok(Reply::Output {
            mut data,
            start,
            end,
            truncated,
        }) => match pace.take(free, data.len(), truncated) {
            Some(n) => {
                let end = if n < data.len() {
                    start + n as u64
                } else {
                    end
                };
                data.truncate(n);
                Ok(Reply::Output {
                    data,
                    start,
                    end,
                    truncated,
                })
            }
            None => {
                ws.get_mut().echo = None;
                return Ok(());
            }
        },
        other => other,
    };
    match out_read {
        Ok(Reply::Output {
            data,
            start,
            end,
            truncated,
        }) if replay || !data.is_empty() || truncated => {
            let bytes = output_frame(&echo_id, start, end, truncated, replay, &data);
            ws.send(Message::Binary(bytes.into()))
                .map_err(|e| e.to_string())?;
            pace.sent(data.len() as u64);
            watches.insert(echo_id.clone(), (end, false, pace));
        }
        Ok(_) => {}
        Err(error) => {
            watches.remove(&echo_id);
            tails.remove(&echo_id);
            ws.get_mut().echo = None;
            let event = serde_json::json!({"event":"unwatched","session":echo_id,"error":error});
            ws.send(Message::Text(event.to_string().into()))
                .map_err(|e| e.to_string())?;
        }
    }
    sync(ws.get_mut(), watches, tails);
    Ok(())
}

/// Runs one full output pass over watched sessions (round-robin with active echo session prioritized at index 0).
#[allow(clippy::too_many_arguments)]
pub(super) fn flush_pass(
    ws: &mut tungstenite::WebSocket<Deadline>,
    registry: &Arc<Mutex<Sessions>>,
    watches: &mut BTreeMap<String, (u64, bool, Pace)>,
    tails: &mut BTreeMap<String, crate::pty::Tail>,
    paced: bool,
    turn: &mut usize,
    synced_at: &mut Instant,
    every: std::time::Duration,
    #[cfg(test)] output_counts: &Arc<OutputCounts>,
) -> Result<(), String> {
    ws.get_mut().pending_wake = false;
    let mut cursors: Vec<(String, (u64, bool, Pace))> =
        watches.iter().map(|(k, v)| (k.clone(), *v)).collect();
    // v1a-53 r2: each pass starts at the next session, so no session id always gets first claim on `UNACKED_TOTAL`.
    if !cursors.is_empty() {
        *turn = (*turn + 1) % cursors.len();
        cursors.rotate_left(*turn);
    }
    prioritize(ws.get_ref(), &mut cursors);
    // A registry pass per watch at least every `every` still reports ended or replaced sessions.
    #[cfg(test)]
    output_counts.passes.fetch_add(1, Ordering::SeqCst);
    let resync = synced_at.elapsed() >= every;
    if resync {
        *synced_at = Instant::now();
        tails.retain(|id, _| watches.contains_key(id));
    }
    // v1a-53 r2: what this window has left of `UNACKED_TOTAL`, kept current as frames go below.
    let mut unacked: u64 = cursors.iter().map(|(_, (_, _, p))| p.unacked()).sum();
    for (id, (cursor, replay, mut pace)) in cursors {
        let free = paced.then(|| unacked_total().saturating_sub(unacked));
        // v1a-27: a wake from a session this window does not watch moves no tail here, so it costs no lock.
        // v1a-53: nor does a session held for this window, until it has room; a resync still checks it exists.
        let pending = tails.get(&id).map(|t| t.end().saturating_sub(cursor));
        let held = !replay && pending.is_some_and(|p| pace.held(free, p));
        if !replay && !resync && (held || pending == Some(0)) {
            continue;
        }
        #[cfg(test)]
        output_counts.locks.fetch_add(1, Ordering::SeqCst);
        let (read, tail) = {
            let registry = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            // v1a-53: a held session is read at its end: nothing copied, only whether it is still there.
            let at = if held {
                cursor + pending.unwrap_or(0)
            } else {
                cursor
            };
            (registry.output(&id, at), registry.tail(&id))
        };
        match tail {
            Some(tail) => tails.insert(id.clone(), tail),
            None => tails.remove(&id),
        };
        if held && read.is_ok() {
            continue;
        }
        // v1a-53: only what the window has room for goes; a skip goes whole or waits (`Pace::take`).
        let read = match read {
            Ok(Reply::Output {
                mut data,
                start,
                end,
                truncated,
            }) => match pace.take(free, data.len(), truncated) {
                Some(n) => {
                    let end = if n < data.len() {
                        start + n as u64
                    } else {
                        end
                    };
                    data.truncate(n);
                    Ok(Reply::Output {
                        data,
                        start,
                        end,
                        truncated,
                    })
                }
                None => continue,
            },
            other => other,
        };
        match read {
            Ok(Reply::Output {
                data,
                start,
                end,
                truncated,
            }) if replay || !data.is_empty() || truncated => {
                // The first frame after a watch is the replay, sent even when empty, so the window
                // can tell old output (whose terminal queries it must not answer) from live output.
                let bytes = output_frame(&id, start, end, truncated, replay, &data);
                ws.send(Message::Binary(bytes.into()))
                    .map_err(|e| e.to_string())?;
                pace.sent(data.len() as u64);
                unacked += data.len() as u64;
                watches.insert(id, (end, false, pace));
            }
            Ok(_) => {}
            Err(error) => {
                watches.remove(&id);
                tails.remove(&id);
                let event = serde_json::json!({"event":"unwatched","session":id,"error":error});
                ws.send(Message::Text(event.to_string().into()))
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    sync(ws.get_mut(), watches, tails);
    Ok(())
}
