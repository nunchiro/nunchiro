//! REMOTE-CHAT-01: pure remote-chat request classification, older-protocol compatibility
//! mapping, and live chat-page transport over an alias' ControlMaster.
use super::{control_path, send_start};
use crate::api::{RefusalCode, Reply, Request};
use std::path::Path;

/// Target classification for owner-window remote session routing (keeps `Request::` matching out of `http/`).
pub(crate) enum OwnerRouteTarget<'a> {
    Session(&'a str),
    Item(&'a str),
    None,
}

pub(crate) fn owner_route_target(request: &Request) -> OwnerRouteTarget<'_> {
    match request {
        Request::Session(crate::api::SessionReq::Read { id, .. })
        | Request::Chat(crate::api::ChatReq::SendText { id, .. })
        | Request::Chat(crate::api::ChatReq::SendKeys { id, .. })
        | Request::Session(crate::api::SessionReq::Resize { id, .. })
        | Request::Session(crate::api::SessionReq::Close { id })
        | Request::Chat(crate::api::ChatReq::ChatPage { id, .. })
        | Request::Chat(crate::api::ChatReq::SessionContext { id, refresh: false })
        | Request::Permission(crate::api::PermissionReq::SetMode { id, .. })
        | Request::Chat(crate::api::ChatReq::HandoffPreview { id, .. })
        | Request::PrChip { id } => OwnerRouteTarget::Session(id),
        Request::Chat(crate::api::ChatReq::DiffList { session, .. })
        | Request::Chat(crate::api::ChatReq::DiffFile { session, .. }) => {
            OwnerRouteTarget::Session(session)
        }
        Request::FilesList { root, .. }
        | Request::FileRead { root, .. }
        | Request::FilesSearch { root, .. }
            if root != "data" =>
        {
            OwnerRouteTarget::Session(root)
        }
        Request::Approval(crate::api::ApprovalReq::Answer { item, .. }) => {
            OwnerRouteTarget::Item(item)
        }
        _ => OwnerRouteTarget::None,
    }
}

/// Session id targeted by any session-scoped forwardable request (for `check_route_mismatch`, Carbon S1.2).
pub(crate) fn route_session_target(request: &Request) -> Option<&str> {
    if let Some(id) = crate::grants::request_target(request) {
        return Some(id);
    }
    match request {
        Request::Chat(crate::api::ChatReq::ChatPage { id, .. })
        | Request::Chat(crate::api::ChatReq::SessionContext { id, refresh: false })
        | Request::PrChip { id }
        | Request::Permission(crate::api::PermissionReq::SetMode { id, .. })
        | Request::Chat(crate::api::ChatReq::HandoffPreview { id, .. })
        | Request::Session(crate::api::SessionReq::SwitchModel { id, .. }) => Some(id),
        Request::Chat(crate::api::ChatReq::DiffList { session, .. })
        | Request::Chat(crate::api::ChatReq::DiffFile { session, .. }) => Some(session),
        Request::FilesList { root, .. }
        | Request::FileRead { root, .. }
        | Request::FilesSearch { root, .. }
        | Request::FileWrite { root, .. }
            if root != "data" =>
        {
            Some(root)
        }
        _ => None,
    }
}

/// Off-lock owner chat/context/PR-badge reads on `core.sock` (`SessionContext { refresh: true }` stays local window-only).
pub(crate) enum OwnerChatRead<'a> {
    ChatPage {
        id: &'a str,
        before: Option<u64>,
        after: Option<u64>,
        generation: Option<u64>,
    },
    SessionContext {
        id: &'a str,
    },
    PrChip {
        id: &'a str,
    },
    /// A bot's portrait, for the window of a linked Mac; an offer that waits is read in this Mac's window only.
    BotFace {
        id: &'a str,
        sha16: &'a str,
    },
}

pub(crate) fn classify_owner_chat_read(request: &Request) -> Option<OwnerChatRead<'_>> {
    match request {
        Request::Chat(crate::api::ChatReq::ChatPage {
            id,
            before,
            after,
            generation,
        }) => Some(OwnerChatRead::ChatPage {
            id,
            before: *before,
            after: *after,
            generation: *generation,
        }),
        Request::Chat(crate::api::ChatReq::SessionContext { id, refresh: false }) => {
            Some(OwnerChatRead::SessionContext { id })
        }
        Request::PrChip { id } => Some(OwnerChatRead::PrChip { id }),
        Request::BotFaceGet {
            id: Some(id),
            stage: None,
            sha16,
        } => Some(OwnerChatRead::BotFace { id, sha16 }),
        _ => None,
    }
}

/// Accurate byte weight of a forwarded `Request` for `RemoteTab`'s `INBOX_BYTES` cap (Fable S6).
/// Kept in `machines/` so `http/` avoids `Request::` payload matching.
pub(crate) fn request_weight(request: &Request) -> usize {
    match request {
        Request::Chat(crate::api::ChatReq::SendText { id, text, seen, .. }) => {
            id.len() + text.len() + seen.iter().map(String::len).sum::<usize>()
        }
        Request::Chat(crate::api::ChatReq::SendKeys { id, keys, seen, .. }) => {
            id.len()
                + keys.iter().map(String::len).sum::<usize>()
                + seen.iter().map(String::len).sum::<usize>()
        }
        Request::FilesSearch {
            root, query, path, ..
        } => root.len() + query.len() + path.len(),
        Request::Chat(crate::api::ChatReq::DiffFile { session, path, .. }) => {
            session.len() + path.len()
        }
        Request::Chat(crate::api::ChatReq::DiffList { session, .. }) => session.len(),
        Request::FilesList { root, path } | Request::FileRead { root, path } => {
            root.len() + path.len()
        }
        Request::FileWrite {
            root,
            path,
            text,
            hash,
        } => root.len() + path.len() + text.len() + hash.len(),
        Request::Chat(crate::api::ChatReq::HandoffPreview { id, through, .. }) => {
            id.len() + through.as_deref().map_or(0, str::len)
        }
        Request::Permission(crate::api::PermissionReq::SetMode { id, mode }) => {
            id.len() + mode.len()
        }
        Request::Chat(crate::api::ChatReq::SessionContext { id, .. })
        | Request::PrChip { id }
        | Request::Session(crate::api::SessionReq::Close { id })
        | Request::Session(crate::api::SessionReq::Read { id, .. })
        | Request::Session(crate::api::SessionReq::Resize { id, .. })
        | Request::Chat(crate::api::ChatReq::ChatPage { id, .. }) => id.len(),
        other => serde_json::to_vec(other).map_or(4096, |v| v.len()),
    }
}

pub(crate) const MAX_CHAT_PAGE_BYTES: usize = 2 << 20;

pub(crate) fn is_version_mismatch_typed(request: &Request) -> bool {
    matches!(
        request,
        Request::Session(crate::api::SessionReq::Start { .. })
            | Request::Session(crate::api::SessionReq::StartAnyway { .. })
            | Request::Chat(crate::api::ChatReq::ChatPage { .. })
            | Request::Chat(crate::api::ChatReq::SessionContext { .. })
            | Request::PrChip { .. }
    )
}

pub(crate) fn requires_remote_chat(request: &Request) -> bool {
    matches!(
        request,
        Request::Chat(crate::api::ChatReq::ChatPage { .. })
            | Request::Chat(crate::api::ChatReq::SessionContext { .. })
            | Request::PrChip { .. }
    )
}

/// True when `request` carries a `StartSession` with an explicit typed `permission_mode`.
/// Peers below `START_PERMISSION_MODE_PROTOCOL` silently ignore unknown fields on `StartSession`,
/// so callers must refuse to relay these requests to older or unverified peers.
pub(crate) fn requires_start_permission_mode(request: &Request) -> bool {
    match request {
        Request::Session(crate::api::SessionReq::Start { session, .. }) => {
            session.permission_mode.is_some()
        }
        Request::Session(crate::api::SessionReq::StartAnyway { start })
        | Request::Machine(crate::api::MachineReq::MachineStart { start, .. })
        | Request::Machine(crate::api::MachineReq::Admit { start, .. })
        | Request::Machine(crate::api::MachineReq::PlaceStart { start, .. }) => {
            requires_start_permission_mode(start)
        }
        Request::Machine(crate::api::MachineReq::Forwarded { request, .. })
        | Request::Machine(crate::api::MachineReq::Remote { request, .. }) => {
            requires_start_permission_mode(request)
        }
        _ => false,
    }
}

/// Untrusted remote `ChatPage` validation: schema version 1 and bounded serialized size (<= 2 MiB).
/// Errors intentionally omit `"machine {alias}: "` so invalid payloads terminate the watch cleanly.
pub(crate) fn validate_chat_page(page: &crate::chat::Page) -> Result<usize, String> {
    if page.schema_version != 1 {
        return Err("invalid remote chat page".into());
    }
    if page.events.iter().any(|e| e.schema_version != 1) {
        return Err("invalid remote chat page".into());
    }
    let bytes = serde_json::to_vec(page)
        .map_err(|_| "invalid remote chat page".to_string())?
        .len();
    if bytes > MAX_CHAT_PAGE_BYTES {
        return Err("invalid remote chat page".into());
    }
    Ok(bytes)
}

/// Read a remote session's structured chat page over an already-connected ControlMaster `slot`.
pub(crate) fn read_chat_live_slot(
    home: &Path,
    alias: &str,
    slot: usize,
    id: &str,
    after: Option<u64>,
) -> Result<crate::chat::Page, String> {
    let master = control_path(home, slot)?;
    let request = Request::Chat(crate::api::ChatReq::ChatPage {
        id: id.into(),
        before: None,
        after,
        generation: None,
    });
    match send_start(home, alias, request, Some(&master))? {
        Reply::ChatPage { page, .. } => {
            validate_chat_page(&page)?;
            Ok(page)
        }
        _ => Err("invalid remote chat page".into()),
    }
}

/// True when `request` is a mutating remote start whose ambiguous/unknown `Ok` reply must
/// never silently succeed without recording started state.
pub(super) fn is_mutating_start(request: &Request) -> bool {
    match request {
        Request::Session(crate::api::SessionReq::Start { .. })
        | Request::Session(crate::api::SessionReq::StartAnyway { .. })
        | Request::Machine(crate::api::MachineReq::MachineStart { .. })
        | Request::Machine(crate::api::MachineReq::Admit { .. }) => true,
        Request::Machine(crate::api::MachineReq::Forwarded { request, .. }) => {
            is_mutating_start(request)
        }
        _ => false,
    }
}

fn unknown_start_reply_error(alias: &str, kind: &str) -> String {
    RefusalCode::StartOutcomeUnknown.format(&format!(
        "machine {alias}: unrecognized remote reply variant `{kind}` after start"
    ))
}

/// Fail closed on `Ok(Reply::UnknownVariant(_))` for mutating remote starts so `finish_dispatch`
/// never returns `Ok` without recording started state.
pub(super) fn reject_unknown_start_reply(
    alias: &str,
    request: &Request,
    response: crate::api::Response,
) -> crate::api::Response {
    match response {
        Ok(Reply::UnknownVariant(u)) if is_mutating_start(request) => {
            Err(unknown_start_reply_error(alias, &u.kind))
        }
        other => other,
    }
}

/// Decode a remote peer's stdout JSON line via [`crate::api::decode_response`], preserving
/// forward-compatible `Reply::UnknownVariant` for non-start replies from newer peers while
/// mapping unknown `Ok` replies to mutating start requests (`Start`, `StartAnyway`,
/// `MachineStart`, `Admit`) onto `start_outcome_unknown` and classifying invalid UTF-8,
/// malformed envelopes, or malformed known variants as transport errors.
pub(super) fn decode_remote_reply(
    alias: &str,
    request: &Request,
    stdout: &[u8],
) -> Result<Reply, super::SendError> {
    let line = std::str::from_utf8(stdout)
        .map_err(|e| {
            format!("machine {alias}: invalid or oversized remote reply (8 MiB limit): {e}")
        })
        .map_err(super::SendError::Transport)?;
    let reply: crate::api::Response = crate::api::decode_response(line)
        .map_err(|e| {
            format!("machine {alias}: invalid or oversized remote reply (8 MiB limit): {e}")
        })
        .map_err(super::SendError::Transport)?;
    match reply {
        Ok(Reply::UnknownVariant(u)) if is_mutating_start(request) => Err(
            super::SendError::Transport(unknown_start_reply_error(alias, &u.kind)),
        ),
        Ok(reply) => Ok(reply),
        Err(err) => Err(super::SendError::Remote(err)),
    }
}

pub(crate) fn map_remote_send_error(
    alias: &str,
    wrapped: bool,
    window_answer: bool,
    is_transport: bool,
    e: String,
) -> String {
    if RefusalCode::parse(&e).is_some() {
        return e;
    }
    let lower = e.to_ascii_lowercase();
    let unknown_wrap = nunchiro_wire::is_unknown_variant_of(&e, "admit")
        || nunchiro_wire::is_unknown_variant_of(&e, "machine_start")
        || (wrapped
            && (nunchiro_wire::CoreRefusalCode::parse(&e)
                == Some(nunchiro_wire::CoreRefusalCode::MalformedRequest)
                || lower.contains("malformed request")));
    if wrapped && unknown_wrap {
        RefusalCode::UnsupportedVersion.format(&format!(
            "{alias} runs an older Nunchiro that cannot keep this machine's access level or worker cap. Update Nunchiro there (Settings > Machines shows the command)."
        ))
    } else if window_answer && nunchiro_wire::is_unknown_variant_of(&e, "window_answer") {
        format!("update Nunchiro on {alias} to approve folder trust from here")
    } else if !is_transport
        && window_answer
        && nunchiro_wire::CoreRefusalCode::parse(&e)
            == Some(nunchiro_wire::CoreRefusalCode::TrustWindowOnly)
    {
        format!(
            "{alias} refused the remote folder-trust approval; check that SSH on {alias} runs the same Nunchiro binary, or answer it in this session's terminal"
        )
    } else if is_transport && wrapped {
        crate::api::refusal::classify_remote_start_error(alias, &e)
    } else if nunchiro_wire::CoreRefusalCode::parse(&e)
        == Some(nunchiro_wire::CoreRefusalCode::MalformedRequest)
        || (e.contains(": No such file")
            && (e.starts_with("acp agent ") || e.contains(" --version: ")))
    {
        // Never relay bare `malformed request` or `malformed_request:` from an untrusted remote
        // peer unchanged: local WS refusal framing must never tell the user to restart their local
        // daemon for a remote peer error. Nor may it say that an agent is missing on this Mac.
        format!("machine {alias}: {e}")
    } else {
        e
    }
}

#[cfg(test)]
#[path = "chat_relay_tests.rs"]
mod tests;
