//! ACP mid-turn `SteerNow` queueing, cancel dispatch, and wait-reason projection (UX-MID-01 Part C / §4).
use super::{Sessions, send};
use crate::{
    acp::StopPhase,
    api::{AgentKind, Reply, Response},
};

/// Queue insertion slot for a new ACP steer row (§4.2 step 4):
/// directly after earlier queued steer rows; otherwise in front of all queued rows for `user`,
/// or after the last queued `user` row for an agent sender.
fn steer_insert_at(sessions: &Sessions, id: &str, sender: &str) -> usize {
    let Some(entry) = sessions.entries.get(id) else {
        return 0;
    };
    let queue = &entry.meta.send_queue;
    if let Some(last_steer) = queue
        .iter()
        .rposition(|s| s.status == "queued" && sessions.send_meta.steers.contains(&s.id))
    {
        return last_steer + 1;
    }
    let first_queued = queue
        .iter()
        .position(|s| s.status == "queued")
        .unwrap_or(queue.len());
    if sender == "user" {
        return first_queued;
    }
    queue
        .iter()
        .rposition(|s| s.status == "queued" && s.sender == "user")
        .map_or(first_queued, |last_user| last_user + 1)
}

/// Entry point for `SteerNow` on an ACP session under the registry lock (§4.2).
pub(super) fn acp_steer(sessions: &mut Sessions, sender: &str, id: &str, text: String) -> Response {
    crate::delivery::check_text(AgentKind::Acp, &text)?;
    let prompting = sessions
        .entry(id)?
        .acp
        .as_ref()
        .is_some_and(crate::acp::Acp::prompting);
    if text.is_empty() {
        if !prompting {
            return Err("nothing to send now".into());
        }
        return sessions.send(sender, id, String::new(), vec!["esc".into()], false);
    }
    let meta = sessions.entry(id)?.meta.clone();
    send::check_home_lock_prefix(sender, meta.home_lock, &text)?;
    let snapshot = sessions.snapshot_session(&meta);
    if crate::delivery::blocked(&snapshot.pending) {
        return Err("agent_blocked".into());
    }
    if !prompting {
        return sessions.send(sender, id, text, vec![], true);
    }
    let at = steer_insert_at(sessions, id, sender);
    let row = send::begin_send_at(
        sessions,
        sender,
        id,
        text.clone(),
        vec![],
        true,
        "queued",
        Some(at),
    )?;
    sessions.send_meta.steers.insert(row.id.clone());
    let steered = {
        let queue = &mut sessions.queue;
        match sessions.entries.get_mut(id).and_then(|e| e.acp.as_mut()) {
            Some(acp) => acp.steer(queue, &row.id),
            None => Err("agent is not running".into()),
        }
    };
    match steered {
        Ok(_) => {
            if sender != "user" && !text.trim().is_empty() {
                send::typed_changed(
                    sessions,
                    sender,
                    id,
                    &text,
                    crate::room::By::Agent,
                    Some(row.id.clone()),
                    row.replaced.as_ref().map(|r| r.plugin.clone()),
                );
            }
            Ok(Reply::Delivery { send: row })
        }
        Err(err) => {
            sessions.send_meta.steers.remove(&row.id);
            match sessions.finish_send(id, &row.id, "canceled") {
                Ok(()) => Err(err),
                Err(_) => Ok(Reply::Delivery { send: row }),
            }
        }
    }
}

/// Snapshot `send_waits` reason for a queued ACP steer row (§4.5).
pub(super) fn send_wait(sessions: &Sessions, id: &str, send_id: &str) -> Option<&'static str> {
    let acp = sessions.entries.get(id)?.acp.as_ref()?;
    let phase = if let Some((primary, phase)) = acp.steer_phase() {
        (primary == send_id || sessions.send_meta.steers.contains(send_id)).then_some(phase)
    } else if sessions.send_meta.steers.contains(send_id) {
        acp.steer_stop_phase()
    } else {
        None
    }?;
    Some(match phase {
        StopPhase::Stopping => "stopping",
        StopPhase::Slow => "stop_slow",
    })
}
