//! K3 step 5, inside a session: a mode change passes the same ceiling as the start (`sessions/model_mode.rs` for
//! Claude's cycle, `acp/client.rs` for an ACP mode option), so a child cannot widen itself after it starts.
use super::{
    Reach, ReachAsk, ReachCeiling, Refusal, ceiling, clamp_reach, meet, name, rank, resolve,
};
use crate::api::PermissionChoice;

fn above(ceiling: PermissionChoice) -> Refusal {
    Refusal::Escalation {
        ceiling: name(ceiling).into(),
        next: format!("--permission {}", name(ceiling)),
    }
}

/// A switch of Claude's live mode (`model_mode::MODES`) under `ceiling` (an unresolved one is `Ask`). A mode this build
/// does not know is refused.
pub fn check_claude_mode_switch(
    ceiling: PermissionChoice,
    mode: &str,
) -> Result<PermissionChoice, Refusal> {
    use PermissionChoice::*;
    let ceiling = resolve(ceiling, None);
    let asked = match mode.trim() {
        "manual" | "plan" => Ask,
        "accept edits" => AcceptEdits,
        "auto" => Auto,
        "bypass permissions" => FullAccess,
        _ => return Err(above(ceiling)),
    };
    if rank(asked) > rank(ceiling) {
        return Err(above(ceiling));
    }
    Ok(asked)
}

/// An ACP mode option value under `ceiling`. A value this build does not know passes only at full access: an agent
/// names its modes as it likes, and an unknown one may be its bypass.
pub fn check_acp_mode_option(
    ceiling: PermissionChoice,
    value: &str,
) -> Result<PermissionChoice, Refusal> {
    use PermissionChoice::*;
    let ceiling = resolve(ceiling, None);
    let asked = match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "ask" | "manual" | "default" | "plan" | "read-only" | "readonly" | "approval-required" => {
            Ask
        }
        "accept-edits" | "acceptedits" | "auto-accept-edits" => AcceptEdits,
        "auto" | "approve-for-me" => Auto,
        "full-access" | "fullaccess" | "bypass" | "bypass-permissions" | "bypasspermissions"
        | "yolo" | "danger-full-access" | "dontask" | "dont-ask" => FullAccess,
        _ if ceiling == FullAccess => FullAccess,
        _ => return Err(above(ceiling)),
    };
    if rank(asked) > rank(ceiling) {
        return Err(above(ceiling));
    }
    Ok(asked)
}

/// An ACP config option that sets the permission, approval or sandbox mode, by its id in any case and with any `-`
/// or `_` (`permissionMode`, `approval_policy`, `sandbox-mode`).
pub fn is_acp_mode_config_id(config_id: &str) -> bool {
    matches!(
        config_id
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_'], "")
            .as_str(),
        "mode"
            | "permissionmode"
            | "approvalmode"
            | "runtimemode"
            | "sandbox"
            | "sandboxmode"
            | "approvalpolicy"
            | "permissions"
    )
}

/// The ceiling of a mode change inside a session the core or another session started: its place's, `Ask` when its
/// launch or its seat is read-only, and never above its parent's mode (`parent`, `ran_choice`).
pub fn session_ceiling(
    seats: &str,
    read_only: bool,
    parent: Option<PermissionChoice>,
) -> PermissionChoice {
    if read_only {
        return PermissionChoice::Ask;
    }
    let cap = ceiling(seats);
    parent.map_or(cap, |p| meet(cap, p))
}

/// The choice a session's stored mode (`Session.ran_mode`) stands for: Claude's footer name or Codex's stored
/// choice. None, or a name this build does not know, is `Ask` (fail closed).
pub fn ran_choice(ran_mode: Option<&str>) -> PermissionChoice {
    use PermissionChoice::*;
    match ran_mode.map(str::trim) {
        Some("accept edits") => AcceptEdits,
        Some("auto") => Auto,
        Some("bypass permissions" | "full-access") => FullAccess,
        _ => Ask,
    }
}

/// In-session reach change check: passes through the same Reach clamp so a seat can never widen its reach in-session.
pub fn check_reach_change(
    current: Reach,
    requested: Reach,
    ceiling: ReachCeiling,
) -> Result<Reach, Refusal> {
    clamp_reach(Some(current), ceiling, &ReachAsk::exact(requested))
}
