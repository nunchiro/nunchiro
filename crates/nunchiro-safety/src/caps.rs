//! Pure capability ceiling and clamp decisions over closed vocabulary types (ADR 0003).
//!
//! Zero filesystem or settings reads: disk loaders (`resolve_own`, `claude_limits`, settings JSON
//! parsing) remain in `nunchiro-core` and pass closed facts here.
use core::ops::RangeInclusive;
use nunchiro_vocab::{AgentKind, PermissionChoice};

/// Default maximum spawn lineage depth from the owner's root.
pub const DEPTH_DEFAULT: u8 = 3;
/// Inclusive owner-configurable depth range.
pub const DEPTH_RANGE: RangeInclusive<u8> = 1..=6;

/// What Claude's own settings turn off, passed as closed booleans from the core's disk loader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClaudeLimits {
    pub bypass_disabled: bool,
    pub auto_disabled: bool,
}

/// Owner depth fence value. Out-of-range values fail closed to `DEPTH_DEFAULT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub depth: u8,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: DEPTH_DEFAULT,
        }
    }
}

/// Clamp a raw depth limit to `DEPTH_RANGE`, falling back to `DEPTH_DEFAULT` on invalid input.
pub fn effective_depth_limit(raw: u8) -> u8 {
    if DEPTH_RANGE.contains(&raw) {
        raw
    } else {
        DEPTH_DEFAULT
    }
}

/// Numeric rank of a resolved permission choice: `Ask` 0 < `AcceptEdits` 1 < `Auto` 2 < `FullAccess` 3.
/// `Own` has no rank (`None`) and must be resolved via `resolve()` first.
pub const fn rank(p: PermissionChoice) -> Option<u8> {
    match p {
        PermissionChoice::Own => None,
        PermissionChoice::Ask => Some(0),
        PermissionChoice::AcceptEdits => Some(1),
        PermissionChoice::Auto => Some(2),
        PermissionChoice::FullAccess => Some(3),
    }
}

/// Wire and CLI name of a permission choice.
pub const fn name(p: PermissionChoice) -> &'static str {
    match p {
        PermissionChoice::Own => "own",
        PermissionChoice::Ask => "ask",
        PermissionChoice::AcceptEdits => "accept-edits",
        PermissionChoice::Auto => "auto",
        PermissionChoice::FullAccess => "full-access",
    }
}

/// Resolve `Own` against the agent's own configured choice; unread or nested `Own` fails closed to `Ask`.
pub fn resolve(p: PermissionChoice, own: Option<PermissionChoice>) -> PermissionChoice {
    match p {
        PermissionChoice::Own => own
            .filter(|o| *o != PermissionChoice::Own)
            .unwrap_or(PermissionChoice::Ask),
        p => p,
    }
}

/// Place permission ceiling derived from a place's `seats` policy string. Unknown values fail closed to `Ask`.
pub fn ceiling(seats: &str) -> PermissionChoice {
    match seats {
        "edits" => PermissionChoice::AcceptEdits,
        "auto" => PermissionChoice::Auto,
        _ => PermissionChoice::Ask,
    }
}

/// Meet (greatest lower bound) of two permission choices. Any unresolved `Own` counts as `Ask`.
pub fn meet(a: PermissionChoice, b: PermissionChoice) -> PermissionChoice {
    let a = resolve(a, None);
    let b = resolve(b, None);
    if rank(a) <= rank(b) { a } else { b }
}

/// Whether `kind` supports permission choice `p` under `claude` limits.
pub const fn offers(kind: AgentKind, p: PermissionChoice, claude: ClaudeLimits) -> bool {
    use PermissionChoice::*;
    match (kind, p) {
        (_, Ask) => true,
        (AgentKind::Claude, AcceptEdits) => true,
        (AgentKind::Claude, Auto) => !claude.auto_disabled,
        (AgentKind::Claude, FullAccess) => !claude.bypass_disabled,
        (AgentKind::Codex, Auto | FullAccess) => true,
        _ => false,
    }
}

/// Nearest permission choice at or below `p` that `kind` offers; `Ask` when none fits. Never steps up.
pub fn step_down(kind: AgentKind, p: PermissionChoice, claude: ClaudeLimits) -> PermissionChoice {
    use PermissionChoice::*;
    let p = resolve(p, None);
    [FullAccess, Auto, AcceptEdits]
        .into_iter()
        .filter(|c| rank(*c) <= rank(p))
        .find(|c| offers(kind, *c, claude))
        .unwrap_or(Ask)
}

/// Closed pure capability facts for a seat (parent or clamped child), independent of wire/JSON types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapsCore {
    pub write: bool,
    pub permission: PermissionChoice,
    pub depth: u8,
    pub spawn: bool,
    pub owner_mcp: bool,
}

impl CapsCore {
    /// Owner root capabilities at depth 0.
    pub const fn owner() -> Self {
        Self {
            write: true,
            permission: PermissionChoice::FullAccess,
            depth: 0,
            spawn: true,
            owner_mcp: true,
        }
    }
}

/// Closed pure capability request inputs for `clamp_core`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapsCoreAsk<'a> {
    pub kind: AgentKind,
    pub place_seats: &'a str,
    pub write: Option<bool>,
    pub permission: Option<PermissionChoice>,
    pub spawn: Option<bool>,
    pub owner_mcp: Option<bool>,
    pub own: Option<PermissionChoice>,
    pub parent_own: Option<PermissionChoice>,
    pub claude: ClaudeLimits,
}

/// Typed refusal for core capability clamping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapsCoreRefusal {
    Depth { limit: u8 },
    Spawn,
    PermissionEscalation { ceiling: PermissionChoice },
    WriteEscalation,
    OwnerMcpEscalation,
}

/// Pure core capability clamp: enforces depth fence, spawn right, parent/place permission meet,
/// explicit escalation refusal, monotonic write/owner_mcp flags, and agent-specific `step_down`.
pub fn clamp_core(
    parent: CapsCore,
    limits: Limits,
    ask: CapsCoreAsk<'_>,
) -> Result<CapsCore, CapsCoreRefusal> {
    let limit = effective_depth_limit(limits.depth);
    if parent.depth >= limit {
        return Err(CapsCoreRefusal::Depth { limit });
    }
    if !parent.spawn {
        return Err(CapsCoreRefusal::Spawn);
    }
    let depth = parent.depth + 1;
    let requested = ask.permission.map(|p| resolve(p, ask.own));
    let parent_permission = resolve(parent.permission, ask.parent_own);
    let cap = meet(parent_permission, ceiling(ask.place_seats));
    if let Some(r) = requested
        && rank(r) > rank(cap)
    {
        return Err(CapsCoreRefusal::PermissionEscalation { ceiling: cap });
    }
    if ask.write == Some(true) && !parent.write {
        return Err(CapsCoreRefusal::WriteEscalation);
    }
    if ask.owner_mcp == Some(true) && !parent.owner_mcp {
        return Err(CapsCoreRefusal::OwnerMcpEscalation);
    }
    let permission = step_down(
        ask.kind,
        requested.map_or(cap, |r| meet(r, cap)),
        ask.claude,
    );
    Ok(CapsCore {
        write: ask.write.unwrap_or(parent.write) && parent.write,
        permission,
        depth,
        spawn: ask.spawn.unwrap_or(true) && depth < limit,
        owner_mcp: ask.owner_mcp.unwrap_or(parent.owner_mcp) && parent.owner_mcp,
    })
}
