//! How long a caller waits for the core's reply to each request.

use crate::api::Request;
use std::time::Duration;

/// How long a caller waits for the core's reply.
pub(super) const REPLY_WAIT: Duration = Duration::from_secs(15);
/// The same for a request that starts an agent, longer than the core's worst case for it, so a caller never gives up on
/// a start the core then makes (a retry would make a second seat). A `--worktree` Codex start's own bounds add up to
/// about 75 s: the base-branch reads (`start_worktree::READ`, 10 s each), `git worktree add` (`GIT_WORKTREE`, 10 s),
/// `--version` (`VERSION_WAIT`, 3 s), the Codex start check (`outward::CODEX_ASK_DEADLINE`, 10 s) and the holder's
/// hello (10 s), its folder's record (one `git worktree list`, 10 s). The window's requests go over its WebSocket.
const START_REPLY_WAIT: Duration = Duration::from_secs(120);
/// A remote `serve restart` (`RemoteService { restart: true }`): the relay waits out the old core (`start_after_exit`,
/// 40 s) and the next one's startup (5 s), so its caller waits longer than both.
const RESTART_REPLY_WAIT: Duration = Duration::from_secs(60);
pub(crate) fn reply_wait(request: &Request) -> Duration {
    match request {
        Request::Remote { request, .. }
        | Request::Forwarded { request, .. }
        | Request::StartAnyway { start: request }
        | Request::MachineStart { start: request, .. }
        | Request::Admit { start: request, .. }
        | Request::MachineSettings { inner: request, .. } => reply_wait(request),
        // An auto trigger's fire starts its agent before it replies.
        Request::Start { .. }
        | Request::TeamOpen { .. }
        | Request::SwitchModel { .. }
        | Request::Trigger {
            action: crate::schedule::triggers::Action::Fire { .. },
        } => START_REPLY_WAIT,
        Request::RemoteService { restart: true } => RESTART_REPLY_WAIT,
        // A merge into main with no card, and a goal run's end, wait for the user's judge (`judge::LIMIT`).
        Request::Task { operation, .. } if operation == "merge" || operation == "goal-done" => {
            crate::judge::LIMIT + Duration::from_secs(150)
        }
        _ => REPLY_WAIT,
    }
}
