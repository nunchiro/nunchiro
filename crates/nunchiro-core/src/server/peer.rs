//! Small reads of a connection's peer and its line, moved out of `server.rs` to keep it within its size.

/// Whether the peer closed its end: a held hook's client the agent ended (its timeout, or the person's interrupt).
pub(super) fn peer_gone(fd: i32) -> bool {
    let mut byte = 0u8;
    // SAFETY: a one-byte, non-blocking peek on the descriptor this connection owns for the whole call.
    let n = unsafe {
        libc::recv(
            fd,
            (&mut byte as *mut u8).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    n == 0
}
/// V2.5-48: the hook bridge's start (`started_ms`, beside `token` and `request`); the core clamps it
/// (`nudge::counted_from`).
pub(super) fn started_ms(line: &str) -> Option<u64> {
    #[derive(serde::Deserialize)]
    struct Started {
        started_ms: Option<u64>,
    }
    serde_json::from_str::<Started>(line)
        .ok()
        .and_then(|s| s.started_ms)
}

/// Ticket 1002 lane 2, Ticket 1190, & DF-02: answers that only the owner's window may send on `core.sock`.
/// - A Hands card takes only a No on `core.sock`, from a verified relay too: its Yes lets an agent act in a Mac app,
///   so it is the click in the window on this Mac. Judged before the relay rewrite below.
/// - Outbox cards are ALWAYS refused on `core.sock` (both `Answer` and `WindowAnswer`, even for a verified relay).
/// - `WindowAnswer` is accepted ONLY for a verified SSH relay (`owner && caller.is_none() && peer::is_relay`),
///   unwrapped to `Answer` so `past_busy_worktree`, `confirmed`, and screen proof run identically.
/// - Plain `Answer` folder-trust Yes stays unconditionally refused on `core.sock`.
pub(super) fn check_window_only(
    sessions: &crate::sessions::Sessions,
    request: &mut crate::api::Request,
    relay_verified: bool,
) -> Result<(), String> {
    if let crate::api::Request::Approval(crate::api::ApprovalReq::Answer { item, .. })
    | crate::api::Request::Approval(crate::api::ApprovalReq::WindowAnswer { item, .. }) = request
        && sessions.outward_card(item)
    {
        return Err("an Outbox card is answered in the Nunchiro window only".into());
    }
    crate::sessions::hands::refuse_yes_off_window(sessions, request)?;
    if let crate::api::Request::Approval(crate::api::ApprovalReq::WindowAnswer {
        item,
        answer,
        confirmed,
    }) = request
    {
        if !relay_verified {
            return Err(super::TRUST_WINDOW_ONLY.into());
        }
        *request = crate::api::Request::Approval(crate::api::ApprovalReq::Answer {
            item: item.clone(),
            answer: answer.clone(),
            confirmed: *confirmed,
        });
        return Ok(());
    }
    if let crate::api::Request::Approval(crate::api::ApprovalReq::Answer { item, answer, .. }) =
        request
        && sessions
            .queue
            .decision(item)
            .is_ok_and(|d| crate::queue::trusts_folder(&d, answer))
    {
        return Err(super::TRUST_WINDOW_ONLY.into());
    }
    Ok(())
}
