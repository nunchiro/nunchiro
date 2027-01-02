//! Unix socket routing for `nunchiro_wire` domain sub-enums (`BrowserReq`, `StepReq`, `PageReq`)
//! without adding variants to the frozen legacy flat `api::Request` enum (R2 Finish Rule).
use super::{
    FastWindow, NOT_SERVED, NOT_SERVED_QUIT, Registry, cadence, inside_token, reply, token_equal,
};
use crate::api::{Reply, Response};
use nunchiro_safety::authorize::{AuthRefusal, CallerClass, authorize};
use nunchiro_vocab::ClassifiedRequest;
use nunchiro_wire::{
    BOT_SKILL_ALL_OPS, BROWSER_ALL_OPS, BotSkillReply, BotSkillReq, BrowserReq, PAGE_ALL_OPS,
    PROVIDER_ALL_OPS, ProviderReply, ProviderReq, ROLE_SKILL_ALL_OPS, STEP_ALL_OPS, StepReq,
    WireEnvelope, WireResponse,
};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy)]
enum Domain {
    Browser,
    Step,
    Page,
    RoleSkills,
    BotSkills,
    Providers,
    RefuseLocalOnly(&'static str),
}

fn peek_domain(line: &str) -> Option<Domain> {
    #[derive(serde::Deserialize)]
    struct PeekInner {
        op: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct PeekReq {
        op: Option<String>,
        request: Option<PeekInner>,
    }
    #[derive(serde::Deserialize)]
    struct PeekEnv {
        request: Option<PeekReq>,
    }
    let req = serde_json::from_str::<PeekEnv>(line).ok()?.request?;
    let op = req.op?;
    if matches!(op.as_str(), "remote" | "forwarded")
        && let Some(inner_op) = req.request.and_then(|r| r.op)
    {
        if BROWSER_ALL_OPS.contains(&inner_op.as_str()) {
            return Some(Domain::RefuseLocalOnly(
                "browser verbs are local to this Mac",
            ));
        }
        if STEP_ALL_OPS.contains(&inner_op.as_str())
            || PAGE_ALL_OPS.contains(&inner_op.as_str())
            || ROLE_SKILL_ALL_OPS.contains(&inner_op.as_str())
            || BOT_SKILL_ALL_OPS.contains(&inner_op.as_str())
            || PROVIDER_ALL_OPS.contains(&inner_op.as_str())
        {
            return Some(Domain::RefuseLocalOnly(
                "operation is local owner-only; remote forwarding is not permitted",
            ));
        }
    }
    if BROWSER_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Browser)
    } else if STEP_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Step)
    } else if PAGE_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Page)
    } else if ROLE_SKILL_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::RoleSkills)
    } else if BOT_SKILL_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::BotSkills)
    } else if PROVIDER_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Providers)
    } else {
        None
    }
}

struct ResolvedToken {
    outside: bool,
    owner: bool,
    effective: String,
    presented: Option<String>,
}

fn resolve_token(
    presented_token: &str,
    owner_token: &str,
    peer: &std::io::Result<crate::peer::Peer>,
    sessions: &Registry,
) -> Result<ResolvedToken, String> {
    let outside = presented_token.starts_with(crate::tokens::SECRET_PREFIX);
    let mut owner = token_equal(presented_token.as_bytes(), owner_token.as_bytes());
    let mut effective = presented_token.to_string();
    if owner && let Some(session_token) = inside_token(peer, sessions, None)?.0 {
        effective = session_token;
        owner = false;
    }
    let presented = (!owner).then(|| effective.clone());
    Ok(ResolvedToken {
        outside,
        owner,
        effective,
        presented,
    })
}

fn check_wind_down(stopping: &AtomicBool, quitting: &AtomicBool) -> Result<(), String> {
    if stopping.load(Ordering::SeqCst) {
        return Err(if quitting.load(Ordering::SeqCst) {
            NOT_SERVED_QUIT
        } else {
            NOT_SERVED
        }
        .into());
    }
    Ok(())
}

fn dispatch_browser(
    line: &str,
    peer: &std::io::Result<crate::peer::Peer>,
    is_hands_peer: bool,
    token: &str,
    sessions: &Registry,
    home: &Path,
) -> (Response, bool, bool, Option<String>) {
    let mut outside = false;
    let mut presented = None;
    let mut holds = false;
    let response: Response = (|| {
        let env: WireEnvelope<BrowserReq> =
            serde_json::from_str(line).map_err(|e| e.to_string())?;
        if is_hands_peer {
            let _ = authorize(env.request, CallerClass::Hands).map_err(|e| e.to_string())?;
            return Err(AuthRefusal::HandsDenied.to_string());
        }
        holds = env.request.access().holds_active;
        let auth = resolve_token(&env.token, token, peer, sessions)?;
        outside = auth.outside;
        presented = auth.presented;
        if auth.outside {
            return Err("operation not granted".into());
        }
        let authed = if auth.owner {
            authorize(env.request, CallerClass::OwnerSocket).map_err(|e| match e {
                AuthRefusal::SessionOnly => {
                    "browser verbs run from inside an agent session; the owner drives the browser in the window"
                        .to_string()
                }
                _ => "operation not granted".to_string(),
            })?
        } else {
            let home_locked = sessions
                .lock()
                .ok()
                .and_then(|reg| {
                    reg.agent_caller(&auth.effective)
                        .ok()
                        .map(|caller| reg.locked(&caller.id))
                })
                .unwrap_or(false);
            authorize(env.request, CallerClass::SessionAgent { home_locked })
                .map_err(|_| "operation not granted".to_string())?
        };
        let raise = |space: &str, ask: crate::queue::OwnerAsk| {
            sessions
                .lock()
                .map_err(|_| "session registry unavailable")?
                .queue
                .ask_owner(space, ask)
        };
        crate::browser::serve_checked(
            home,
            auth.owner,
            authed.request(),
            || {
                let reg = sessions
                    .lock()
                    .map_err(|_| "session registry unavailable")?;
                let caller = reg.agent_caller(&auth.effective)?;
                reg.authorize_browser_caller(&caller)
            },
            raise,
        )
    })();
    (response, holds, outside, presented)
}

#[allow(clippy::too_many_arguments)]
fn dispatch_step(
    line: &str,
    peer: &std::io::Result<crate::peer::Peer>,
    is_hands_peer: bool,
    token: &str,
    sessions: &Registry,
    stopping: &AtomicBool,
    quitting: &AtomicBool,
    home: &Path,
) -> (Response, bool, bool, Option<String>) {
    let mut outside = false;
    let mut presented = None;
    let mut holds = false;
    let response: Response = (|| {
        let env: WireEnvelope<StepReq> = serde_json::from_str(line).map_err(|e| e.to_string())?;
        if is_hands_peer {
            let _ = authorize(env.request, CallerClass::Hands).map_err(|e| e.to_string())?;
            return Err(AuthRefusal::HandsDenied.to_string());
        }
        holds = env.request.access().holds_active;
        let auth = resolve_token(&env.token, token, peer, sessions)?;
        outside = auth.outside;
        presented = auth.presented;
        if auth.outside || !auth.owner {
            return Err("operation not granted".into());
        }
        let authed = authorize(env.request, CallerClass::OwnerSocket)
            .map_err(|_| "operation not granted".to_string())?;
        check_wind_down(stopping, quitting)?;
        match authed.into_request() {
            StepReq::StepShot { sha } => crate::browser::step::shot_b64(home, &sha)
                .map(|png_b64| Reply::StepShot { png_b64 }),
        }
    })();
    (response, holds, outside, presented)
}

/// A domain that the owner and a session on this Mac may use, each as its access rows say.
#[allow(clippy::too_many_arguments)]
fn dispatch_seated<R: serde::de::DeserializeOwned + ClassifiedRequest>(
    line: &str,
    peer: &std::io::Result<crate::peer::Peer>,
    is_hands_peer: bool,
    token: &str,
    sessions: &Registry,
    stopping: &AtomicBool,
    quitting: &AtomicBool,
    run: impl FnOnce(Option<&crate::grants::Caller>, R) -> Response,
) -> (Response, bool, bool, Option<String>) {
    let mut outside = false;
    let mut presented = None;
    let mut holds = false;
    let response: Response = (|| {
        let env: WireEnvelope<R> = serde_json::from_str(line).map_err(|e| e.to_string())?;
        if is_hands_peer {
            let _ = authorize(env.request, CallerClass::Hands).map_err(|e| e.to_string())?;
            return Err(AuthRefusal::HandsDenied.to_string());
        }
        holds = env.request.access().holds_active;
        let auth = resolve_token(&env.token, token, peer, sessions)?;
        outside = auth.outside;
        presented = auth.presented;
        if auth.outside {
            return Err("operation not granted".into());
        }
        if auth.owner {
            let authed = authorize(env.request, CallerClass::OwnerSocket)
                .map_err(|_| "operation not granted".to_string())?;
            check_wind_down(stopping, quitting)?;
            return run(None, authed.into_request());
        }
        let (caller, home_locked) = {
            let reg = sessions
                .lock()
                .map_err(|_| "session registry unavailable")?;
            let caller = reg.agent_caller(&auth.effective)?;
            if reg.token_of(&caller).is_some() || reg.grants.remote.contains(&caller.id) {
                return Err("operation not granted".into());
            }
            let home_locked = reg.locked(&caller.id);
            (caller, home_locked)
        };
        let authed = authorize(env.request, CallerClass::SessionAgent { home_locked })
            .map_err(|_| "operation not granted".to_string())?;
        check_wind_down(stopping, quitting)?;
        run(Some(&caller), authed.into_request())
    })();
    (response, holds, outside, presented)
}

#[allow(clippy::too_many_arguments)]
fn dispatch_bot_skills(
    line: &str,
    peer: &std::io::Result<crate::peer::Peer>,
    is_hands_peer: bool,
    token: &str,
    sessions: &Registry,
    stopping: &AtomicBool,
    quitting: &AtomicBool,
    home: &Path,
) -> (WireResponse<BotSkillReply>, bool, bool, Option<String>) {
    let mut outside = false;
    let mut presented = None;
    let mut holds = false;
    let response: WireResponse<BotSkillReply> = (|| {
        let env: WireEnvelope<BotSkillReq> =
            serde_json::from_str(line).map_err(|e| e.to_string())?;
        if is_hands_peer {
            let _ = authorize(env.request, CallerClass::Hands).map_err(|e| e.to_string())?;
            return Err(AuthRefusal::HandsDenied.to_string());
        }
        holds = env.request.access().holds_active;
        let auth = resolve_token(&env.token, token, peer, sessions)?;
        outside = auth.outside;
        presented = auth.presented;
        if auth.outside || !auth.owner {
            return Err("operation not granted".into());
        }
        let authed = authorize(env.request, CallerClass::OwnerSocket)
            .map_err(|_| "operation not granted".to_string())?;
        check_wind_down(stopping, quitting)?;
        crate::team::bot_skills::handle_owner_request(home, authed.into_request())
    })();
    (response, holds, outside, presented)
}

#[allow(clippy::too_many_arguments)]
fn dispatch_providers(
    line: &str,
    peer: &std::io::Result<crate::peer::Peer>,
    is_hands_peer: bool,
    token: &str,
    sessions: &Registry,
    stopping: &AtomicBool,
    quitting: &AtomicBool,
    home: &Path,
) -> (WireResponse<ProviderReply>, bool, bool, Option<String>) {
    let mut outside = false;
    let mut presented = None;
    let mut holds = false;
    let response: WireResponse<ProviderReply> = (|| {
        let env: WireEnvelope<ProviderReq> =
            serde_json::from_str(line).map_err(|e| e.to_string())?;
        if is_hands_peer {
            let _ = authorize(env.request, CallerClass::Hands).map_err(|e| e.to_string())?;
            return Err(AuthRefusal::HandsDenied.to_string());
        }
        holds = env.request.access().holds_active;
        let auth = resolve_token(&env.token, token, peer, sessions)?;
        outside = auth.outside;
        presented = auth.presented;
        if auth.outside {
            return Err("operation not granted".into());
        }
        if auth.owner {
            let authed = authorize(env.request, CallerClass::OwnerSocket)
                .map_err(|_| "operation not granted".to_string())?;
            check_wind_down(stopping, quitting)?;
            return crate::providers::openrouter::handle_request(home, authed.into_request());
        }
        let (caller, home_locked) = {
            let reg = sessions
                .lock()
                .map_err(|_| "session registry unavailable")?;
            let caller = reg.agent_caller(&auth.effective)?;
            if reg.token_of(&caller).is_some() || reg.grants.remote.contains(&caller.id) {
                return Err("operation not granted".into());
            }
            let home_locked = reg.locked(&caller.id);
            (caller, home_locked)
        };
        let authed = authorize(env.request, CallerClass::SessionAgent { home_locked })
            .map_err(|_| "operation not granted".to_string())?;
        if !crate::providers::openrouter::seat_may_read_key(home, &caller.id) {
            return Err("operation not granted".into());
        }
        check_wind_down(stopping, quitting)?;
        crate::providers::openrouter::handle_request(home, authed.into_request())
    })();
    (response, holds, outside, presented)
}

#[allow(clippy::too_many_arguments)]
fn handle_providers_connection(
    stream: &mut UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    line: &str,
    token: &str,
    sessions: &Registry,
    stopping: &AtomicBool,
    quitting: &AtomicBool,
    home: &Path,
    fast: Option<&Mutex<FastWindow>>,
) -> Result<(), String> {
    let (response, holds, outside, presented) = if !line.ends_with('\n') {
        (
            Err("incomplete or oversized request".into()),
            false,
            false,
            None,
        )
    } else {
        let is_hands_peer = peer.as_ref().map_or(true, |p| {
            crate::hands::peer_sig::is_hands_helper_peer(stream, p)
        });
        dispatch_providers(
            line,
            peer,
            is_hands_peer,
            token,
            sessions,
            stopping,
            quitting,
            home,
        )
    };
    finish_wire_reply(
        stream,
        sessions,
        token,
        fast,
        &response,
        ReplyMeta {
            holds,
            outside,
            presented,
        },
    )
}

struct ReplyMeta {
    holds: bool,
    outside: bool,
    presented: Option<String>,
}

fn finish_wire_reply<T: serde::Serialize>(
    stream: &mut UnixStream,
    sessions: &Registry,
    token: &str,
    fast: Option<&Mutex<FastWindow>>,
    response: &Result<T, String>,
    mut meta: ReplyMeta,
) -> Result<(), String> {
    if meta.holds {
        cadence::note_post_request(fast, true, response.is_ok());
    }
    if !meta.outside
        && let Some(presented) = &meta.presented
    {
        meta.outside = sessions.lock().is_ok_and(|s| {
            s.agent_caller(presented)
                .is_ok_and(|c| s.token_of(&c).is_some())
        });
    }
    let redact = (meta.outside && !token.is_empty()).then_some(token);
    match reply::write(&mut *stream, response, redact) {
        Ok(()) => Ok(()),
        Err(reply::WriteError::Encode(e)) | Err(reply::WriteError::Io(e)) => Err(e),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_bot_skills_connection(
    stream: &mut UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    line: &str,
    token: &str,
    sessions: &Registry,
    stopping: &AtomicBool,
    quitting: &AtomicBool,
    home: &Path,
    fast: Option<&Mutex<FastWindow>>,
) -> Result<(), String> {
    let (response, holds, outside, presented) = if !line.ends_with('\n') {
        (
            Err("incomplete or oversized request".into()),
            false,
            false,
            None,
        )
    } else {
        let is_hands_peer = peer.as_ref().map_or(true, |p| {
            crate::hands::peer_sig::is_hands_helper_peer(stream, p)
        });
        dispatch_bot_skills(
            line,
            peer,
            is_hands_peer,
            token,
            sessions,
            stopping,
            quitting,
            home,
        )
    };
    finish_wire_reply(
        stream,
        sessions,
        token,
        fast,
        &response,
        ReplyMeta {
            holds,
            outside,
            presented,
        },
    )
}

/// If `line` carries a `BrowserReq`, `StepReq`, `PageReq`, `BotSkillReq`, or `ProviderReq`,
/// handles it and writes the wire reply. Returns `None` when `line` belongs to legacy `api::Request`.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_handle_connection(
    stream: &mut UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    line: &str,
    token: &str,
    sessions: &Registry,
    stopping: &AtomicBool,
    quitting: &AtomicBool,
    home: &Path,
    fast: Option<&Mutex<FastWindow>>,
) -> Option<Result<(), String>> {
    let domain = peek_domain(line)?;
    if matches!(domain, Domain::Providers) {
        return Some(handle_providers_connection(
            stream, peer, line, token, sessions, stopping, quitting, home, fast,
        ));
    }
    if matches!(domain, Domain::BotSkills) {
        return Some(handle_bot_skills_connection(
            stream, peer, line, token, sessions, stopping, quitting, home, fast,
        ));
    }
    let (response, holds, outside, presented) = if !line.ends_with('\n') {
        (
            Err("incomplete or oversized request".into()),
            false,
            false,
            None,
        )
    } else {
        let is_hands_peer = peer.as_ref().map_or(true, |p| {
            crate::hands::peer_sig::is_hands_helper_peer(stream, p)
        });
        match domain {
            Domain::Browser => dispatch_browser(line, peer, is_hands_peer, token, sessions, home),
            Domain::Step => dispatch_step(
                line,
                peer,
                is_hands_peer,
                token,
                sessions,
                stopping,
                quitting,
                home,
            ),
            Domain::Page => dispatch_seated(
                line,
                peer,
                is_hands_peer,
                token,
                sessions,
                stopping,
                quitting,
                |caller, request| crate::pages::dispatch::run(sessions, home, caller, request),
            ),
            Domain::RoleSkills => dispatch_seated(
                line,
                peer,
                is_hands_peer,
                token,
                sessions,
                stopping,
                quitting,
                |caller, request| crate::sessions::role_skills::dispatch(sessions, caller, request),
            ),
            Domain::BotSkills | Domain::Providers => unreachable!(),
            Domain::RefuseLocalOnly(msg) => {
                if is_hands_peer {
                    (
                        Err(AuthRefusal::HandsDenied.to_string()),
                        false,
                        false,
                        None,
                    )
                } else {
                    (Err(msg.into()), false, false, None)
                }
            }
        }
    };
    Some(finish_wire_reply(
        stream,
        sessions,
        token,
        fast,
        &response,
        ReplyMeta {
            holds,
            outside,
            presented,
        },
    ))
}

#[cfg(test)]
#[path = "wire_domains_tests.rs"]
mod tests;
