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
        Request::Read { id, .. }
        | Request::SendText { id, .. }
        | Request::SendKeys { id, .. }
        | Request::Resize { id, .. }
        | Request::Close { id }
        | Request::ChatPage { id, .. }
        | Request::SessionContext { id, refresh: false }
        | Request::SetMode { id, .. }
        | Request::HandoffPreview { id, .. }
        | Request::PrChip { id } => OwnerRouteTarget::Session(id),
        Request::DiffList { session, .. } | Request::DiffFile { session, .. } => {
            OwnerRouteTarget::Session(session)
        }
        Request::FilesList { root, .. }
        | Request::FileRead { root, .. }
        | Request::FilesSearch { root, .. }
            if root != "data" =>
        {
            OwnerRouteTarget::Session(root)
        }
        Request::Answer { item, .. } => OwnerRouteTarget::Item(item),
        _ => OwnerRouteTarget::None,
    }
}

/// Off-lock owner chat/context/PR-badge reads on `core.sock` (`SessionContext { refresh: true }` stays local window-only).
pub(crate) enum OwnerChatRead<'a> {
    ChatPage {
        id: &'a str,
        before: Option<u64>,
        after: Option<u64>,
    },
    SessionContext {
        id: &'a str,
    },
    PrChip {
        id: &'a str,
    },
}

pub(crate) fn classify_owner_chat_read(request: &Request) -> Option<OwnerChatRead<'_>> {
    match request {
        Request::ChatPage { id, before, after } => Some(OwnerChatRead::ChatPage {
            id,
            before: *before,
            after: *after,
        }),
        Request::SessionContext { id, refresh: false } => {
            Some(OwnerChatRead::SessionContext { id })
        }
        Request::PrChip { id } => Some(OwnerChatRead::PrChip { id }),
        _ => None,
    }
}

pub(crate) fn is_version_mismatch_typed(request: &Request) -> bool {
    matches!(
        request,
        Request::Start { .. }
            | Request::StartAnyway { .. }
            | Request::ChatPage { .. }
            | Request::SessionContext { .. }
            | Request::PrChip { .. }
    )
}

pub(crate) fn is_compat_request(request: &Request) -> bool {
    matches!(
        request,
        Request::ChatPage { .. } | Request::SessionContext { .. } | Request::PrChip { .. }
    )
}

/// Classify older-remote compatibility refusals into typed `RefusalCode::UnsupportedVersion`
/// so callers (including the owner window) fall back cleanly without matching refusal wording.
pub(crate) fn classify_remote_compat_error(
    alias: &str,
    request: &Request,
    e: &str,
) -> Option<String> {
    let lower = e.to_ascii_lowercase();
    match request {
        Request::ChatPage { .. }
            if lower.contains("unknown variant `chat_page`")
                || lower.contains("malformed request")
                || lower.contains("chat requires unlocked transport dispatch")
                || lower.contains("operation is local owner-only") =>
        {
            Some(RefusalCode::UnsupportedVersion.format(&format!(
                "{alias} runs an older Nunchiro without remote chat support"
            )))
        }
        Request::SessionContext { .. }
            if lower.contains("unknown variant `session_context`")
                || lower.contains("context requires window dispatch")
                || lower.contains("operation is local owner-only") =>
        {
            Some(RefusalCode::UnsupportedVersion.format(&format!(
                "{alias} runs an older Nunchiro without remote context support"
            )))
        }
        Request::PrChip { .. }
            if lower.contains("unknown variant `pr_chip`")
                || lower.contains("pr chip requires unlocked transport dispatch")
                || lower.contains("operation is local owner-only") =>
        {
            Some(RefusalCode::UnsupportedVersion.format(&format!(
                "{alias} runs an older Nunchiro without remote PR badge support"
            )))
        }
        _ => None,
    }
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
    let request = Request::ChatPage {
        id: id.into(),
        before: None,
        after,
    };
    match send_start(home, alias, request, Some(&master))? {
        Reply::ChatPage { page, .. } if page.schema_version == 1 => Ok(page),
        _ => Err(format!("machine {alias}: invalid remote chat page")),
    }
}

pub(crate) fn map_remote_send_error(
    alias: &str,
    wrapped: bool,
    window_answer: bool,
    compat_req: Option<&Request>,
    is_transport: bool,
    e: String,
) -> String {
    if RefusalCode::parse(&e).is_some() {
        return e;
    }
    if let Some(req) = compat_req
        && let Some(typed) = classify_remote_compat_error(alias, req, &e)
    {
        return typed;
    }
    let lower = e.to_ascii_lowercase();
    let unknown_wrap = lower.contains("unknown variant `admit`")
        || lower.contains("unknown variant `machine_start`")
        || (wrapped && lower.contains("malformed request"));
    if wrapped && unknown_wrap {
        RefusalCode::UnsupportedVersion.format(&format!(
            "{alias} runs an older Nunchiro that cannot keep this machine's access level or worker cap. Update Nunchiro there (Settings > Machines shows the command)."
        ))
    } else if window_answer && lower.contains("unknown variant `window_answer`") {
        format!("update Nunchiro on {alias} to approve folder trust from here")
    } else if !is_transport && window_answer && e == crate::server::TRUST_WINDOW_ONLY {
        format!(
            "{alias} refused the remote folder-trust approval; check that SSH on {alias} runs the same Nunchiro binary, or answer it in this session's terminal"
        )
    } else if is_transport && wrapped {
        crate::api::refusal::classify_remote_start_error(alias, &e)
    } else {
        e
    }
}
