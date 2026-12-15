//! Next-step hints for a session that started a worker (`agent start`, `task staff`).
use nunchiro_core::api::{AgentKind, Reply, Request, Session, SessionReq};
use std::path::Path;

const NAME_MAX: usize = 200;

/// Caller-supplied text made safe for one line: first line, control and hidden chars dropped, trimmed, <= 200 chars.
fn one_line(text: &str) -> String {
    let line = text.split(['\n', '\r']).next().unwrap_or_default();
    let clean: String = line
        .chars()
        .filter(|c| !c.is_control() && !nunchiro_core::board::rights::hidden(*c))
        .collect();
    clean.trim().chars().take(NAME_MAX).collect()
}

/// Looks up the caller/parent session's kind from the local core when running inside a session.
/// Returns `None` outside a session or when the session cannot be looked up.
pub(crate) fn caller_kind(home: &Path, fallback_parent: Option<&str>) -> Option<AgentKind> {
    std::env::var_os("NUNCHIRO_TOKEN")?;
    let id = std::env::var("NUNCHIRO_SESSION")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| fallback_parent.map(str::to_string))?;
    match crate::call_local(home, Request::Session(SessionReq::AgentGet { id })) {
        Ok(Reply::Agent { session }) => Some(session.kind),
        _ => None,
    }
}

/// What a session that started a worker does now. `None` outside a session or when the parent is a
/// `Shell` (which `wake.rs` never wakes). Never promises a wake that the core does not send: a Lead
/// that trusts a false promise waits for ever.
pub(crate) fn next_hint(
    in_session: bool,
    parent_kind: Option<AgentKind>,
    child: &Session,
    prompted: bool,
) -> Option<String> {
    if !in_session || parent_kind == Some(AgentKind::Shell) {
        return None;
    }
    let clean_name = one_line(&child.label);
    let name = if clean_name.is_empty() {
        child.id.as_str()
    } else {
        clean_name.as_str()
    };
    let id = child.id.as_str();
    if child.machine.is_some() || child.remote_worker {
        let clean_machine = child.machine.as_deref().map(one_line).unwrap_or_default();
        let machine = if clean_machine.is_empty() {
            "another machine"
        } else {
            clean_machine.as_str()
        };
        return Some(format!(
            "Worker {name} runs on {machine}. This session is not woken when it ends. Tell the user what you started and end your turn. Check it later with: nunchiro agent get {id} --json"
        ));
    }
    child.parent.as_ref()?;
    if prompted {
        Some(format!(
            "Worker {name} is running. Start any other workers now, tell the user in one line what you started, then end your turn. Nunchiro sends one line to this session when {name} ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it. When that line comes, read the result with: nunchiro agent read {id}"
        ))
    } else {
        Some(format!(
            "Worker {name} is ready and has no task yet. Send it with: nunchiro agent prompt {id} \"<task>\". Then end your turn. Nunchiro sends one line to this session when {name} ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it."
        ))
    }
}

#[cfg(test)]
#[path = "next_hint_tests.rs"]
mod tests;
