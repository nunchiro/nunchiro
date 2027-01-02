//! How long a caller waits for the core's reply to each request.

use crate::api::Request;
use std::time::Duration;

/// How long a caller waits for the core's reply.
pub(super) const REPLY_WAIT: Duration = Duration::from_secs(15);
/// Closing or tidying a session may wait out a slow holder stop (`pty::QUICK_WAIT` 2 s + `pty::SLOW_WAIT` 15 s) plus
/// saving state, so its caller waits longer than the default `REPLY_WAIT`.
pub(crate) const CLOSE_REPLY_WAIT: Duration = Duration::from_secs(30);
/// The same for a request that starts an agent, longer than the core's worst case for it, so a caller never gives up on
/// a start the core then makes (a retry would make a second seat). A `--worktree` Codex start's own bounds add up to
/// 103 s: pre-add git preparation reads (`start_worktree::GIT_PREP_BUDGET`, 20 s shared deadline across base-branch
/// discovery and the local-branch check), `git worktree add` (`GIT_WORKTREE_ADD`, 30 s), `--version` (`VERSION_WAIT`,
/// 3 s), `diff::start` (`diff::START_BUDGET`, 10 s shared deadline), the Codex start check
/// (`outward::CODEX_ASK_DEADLINE`, 10 s), checkout-key / read-only Seatbelt discovery (`launch::CHECKOUT_KEYS_BUDGET`,
/// 10 s shared fail-closed deadline), the holder's hello (`holder::HELLO_WAIT`, 10 s), and its folder's record
/// (one `git worktree list`, `GIT_WORKTREE`, 10 s). That stays within both `ssh_limit` (115 s) and `START_REPLY_WAIT`
/// (120 s). The window's requests go over its WebSocket.
const START_REPLY_WAIT: Duration = Duration::from_secs(120);
/// A remote `serve restart` (`RemoteService { restart: true }`): the relay waits out the old core (`start_after_exit`,
/// 40 s) and the next one's startup (5 s), so its caller waits longer than both.
const RESTART_REPLY_WAIT: Duration = Duration::from_secs(60);
/// `reply_wait`, with room for the question a Lead's core may ask the other Mac before it sends a command there. The
/// caller cannot tell where a session id lives.
pub(super) fn caller_wait(request: &Request) -> Duration {
    let asks = crate::grants::names_worker(request);
    let ask = asks.then_some(crate::sessions::remote_lead::ASK_WAIT);
    reply_wait(request) + ask.unwrap_or_default()
}
pub(crate) fn reply_wait(request: &Request) -> Duration {
    if let Some((inner, extra)) = crate::machines::admission::start_envelope_inner(request) {
        return reply_wait(inner) + extra;
    }
    if crate::machines::admission::is_close_request(request) {
        return CLOSE_REPLY_WAIT;
    }
    match request {
        Request::Machine(crate::api::MachineReq::Remote { request, .. })
        | Request::Machine(crate::api::MachineReq::Forwarded { request, .. })
        | Request::Machine(crate::api::MachineReq::MachineSettings { inner: request, .. }) => {
            reply_wait(request)
        }
        // An auto trigger's fire starts its agent before it replies.
        Request::Session(crate::api::SessionReq::Start { .. })
        | Request::TeamOpen { .. }
        | Request::Session(crate::api::SessionReq::SwitchModel { .. })
        | Request::Trigger {
            action: crate::schedule::triggers::Action::Fire { .. },
        } => START_REPLY_WAIT,
        // The last step of a copy checks a whole database.
        Request::Machine(
            crate::api::MachineReq::RemoteService { restart: true }
            | crate::api::MachineReq::StoreCopyPut { .. },
        ) => RESTART_REPLY_WAIT,
        // A merge into main with no card, and a goal run's end, wait for the user's judge (`judge::LIMIT`).
        Request::Task { operation, .. } if operation == "merge" || operation == "goal-done" => {
            crate::judge::LIMIT + Duration::from_secs(150)
        }
        _ => REPLY_WAIT,
    }
}
