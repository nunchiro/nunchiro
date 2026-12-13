//! Unix socket routing for `nunchiro_wire::HandsReq` envelopes without adding legacy `Request`
//! variants (R2 freeze).
use super::{Registry, inside_token, token_equal};
use crate::hands::{HandsCaller, peer_sig};
use nunchiro_wire::{HandsRefusalCode, HandsReply, HandsReq, WireEnvelope, WireResponse};
use serde_json::Value;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;

/// Returns `true` when `line` carries a JSON envelope whose `request.op` belongs to the `hands_*`
/// domain, so it is deserialized as `WireEnvelope<HandsReq>` instead of legacy `api::Request`.
pub(super) fn is_hands_line(line: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct PeekReq {
        op: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct PeekEnv {
        request: Option<PeekReq>,
    }
    serde_json::from_str::<PeekEnv>(line)
        .ok()
        .and_then(|e| e.request)
        .and_then(|r| r.op)
        .is_some_and(|op| op.starts_with("hands_"))
}

fn resolve_caller(
    stream: &UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    token: &str,
    sessions: &Registry,
    presented_token: &str,
    needs_peer_sig: bool,
) -> Result<HandsCaller, String> {
    let outside_token = presented_token.starts_with(crate::tokens::SECRET_PREFIX);
    let mut owner = token_equal(presented_token.as_bytes(), token.as_bytes());
    let mut effective_token = presented_token.to_string();
    if owner && let Some(session_token) = inside_token(peer, sessions)? {
        effective_token = session_token;
        owner = false;
    }
    // Fail-closed: if the peer descends from ANY Nunchiro holder (including a second NUNCHIRO_HOME
    // core's agent shell), treat it as under_holder so it can never pose as an outside owner.
    let under_holder = if owner {
        match peer {
            Ok(p) => crate::peer::under_holder(p).unwrap_or(true),
            Err(_) => true,
        }
    } else {
        false
    };
    let (session_id, reach) = if !owner && !outside_token {
        let reg = sessions
            .lock()
            .map_err(|_| "session registry unavailable")?;
        match reg.agent_caller(&effective_token) {
            Ok(caller) => {
                let reach = reg.session_meta(&caller.id).ok().and_then(|m| m.reach);
                (Some(caller.id), reach)
            }
            Err(_) => return Err(HandsRefusalCode::PermissionDenied.format("unauthorized")),
        }
    } else {
        (None, None)
    };
    let (peer_sig_ok, peer_sig_err) = if needs_peer_sig {
        let policy = peer_sig::default_policy_for_current_core();
        match peer_sig::verify_stream_peer_signature(stream, &policy) {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        }
    } else {
        (false, None)
    };
    Ok(HandsCaller {
        owner,
        under_holder,
        session_id,
        reach,
        outside_token,
        peer_sig_ok,
        peer_sig_err,
    })
}

fn stage_outward_card(
    sessions: &Registry,
    session_id: Option<&str>,
    op: &str,
    args: &Value,
    source: Option<&str>,
) -> Result<String, String> {
    let shown = crate::outbox::check(op, args)?;
    let mut reg = sessions
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let waiting = reg.outbox_count();
    if waiting >= crate::outbox::CARDS_MAX {
        return Err(format!(
            "{waiting} Outbox cards already wait for the user: stage more once they answer"
        ));
    }
    let clean_source = source
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_control() && !crate::board::rights::hidden(*c))
                .take(crate::outbox::SOURCE_MAX)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty());
    let from = session_id.unwrap_or("owner").to_string();
    let hash = crate::approval::outward_call_hash(op, args);
    reg.queue.ask_owner(
        session_id.unwrap_or("owner"),
        crate::queue::OwnerAsk::Outward {
            tool: op.to_string(),
            args: args.clone(),
            source: clean_source,
            new_domains: Vec::new(),
            from,
            hash,
            yes_at: None,
            lines: shown.lines,
            effect: Some(shown.effect),
        },
    )
}

/// Handles one `WireEnvelope<HandsReq>` connection on `core.sock` and writes `WireResponse<HandsReply>`.
pub(super) fn handle_connection(
    stream: &mut UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    line: &str,
    token: &str,
    sessions: &Registry,
    home: &Path,
) -> Result<(), String> {
    let response: WireResponse<HandsReply> = (|| {
        if !line.ends_with('\n') {
            return Err("incomplete or oversized request".into());
        }
        let env: WireEnvelope<HandsReq> = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let needs_sig = matches!(
            env.request,
            HandsReq::HelperNext { .. } | HandsReq::HelperDone { .. }
        );
        let caller = resolve_caller(stream, peer, token, sessions, &env.token, needs_sig)?;
        let sid = caller.session_id.clone();
        crate::hands::handle_request(home, &caller, env.request, |op, args, src| {
            stage_outward_card(sessions, sid.as_deref(), op, args, src)
        })
    })();
    let mut bytes = serde_json::to_vec(&response).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    stream.write_all(&bytes).map_err(|e| e.to_string())
}
