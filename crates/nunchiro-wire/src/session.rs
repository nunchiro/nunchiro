//! Session launch, mode, limit, breakdown, and draft-home wire types.
use nunchiro_vocab::{AgentKind, BlockedReason, CanonicalMode, SkipPermissions};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Internal launch directive; consumed by the core, never passed to an agent.
pub const SIDE_CHAT_ARG: &str = "--nunchiro-side-chat";
/// Internal launch directive: the core started this launch on its own, so it starts with no MCP server of the owner's
/// (`agent_permission::no_mcp_args`). Consumed by `Launch::prepare`, never passed to an agent.
pub const NO_MCP_ARG: &str = "--nunchiro-no-mcp";
pub const READ_ONLY_ARG: &str = "--nunchiro-read-only";
pub const KEEP_OPEN_ARG: &str = "--nunchiro-keep-open";
/// Internal launch directive: marks a Hands-capable seat registered under `local_only(hands)`.
/// Consumed by `Launch::prepare`, never passed to an agent.
pub const HANDS_ARG: &str = "--nunchiro-hands";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StartSession {
    pub kind: AgentKind,
    pub project: PathBuf,
    #[serde(default)]
    pub worktree: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub resume: Option<String>,
    // V2-2b: an agent account's label (the registry resolves it); absent = "Your own". Never a path.
    // Ticket 451: with `resume`, an account other than the one the conversation ran on continues it there (the core
    // copies the conversation's record into that account's folder first; Claude only). An empty label names "Your own".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Explicit canonical permission mode for this launch (e.g. keeping a stricter mode across a
    /// fresh-session switch without passing raw CLI flags in `args`). Core builds the CLI flags in
    /// `Launch::permission`, records `ran_mode`, enforces ceilings, and keeps Codex hooks intact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<StartMode>,
}

/// The permission mode of a start. On the wire a bare name is a mode that the window keeps from another session: the
/// stored choice limits it. `{"picked": name}` is the user's own pick for this start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged, deny_unknown_fields)]
pub enum StartMode {
    Kept(CanonicalMode),
    Picked { picked: CanonicalMode },
}

impl StartMode {
    pub const fn mode(self) -> CanonicalMode {
        match self {
            Self::Kept(mode) | Self::Picked { picked: mode } => mode,
        }
    }
    pub const fn is_picked(self) -> bool {
        matches!(self, Self::Picked { .. })
    }
}

impl From<CanonicalMode> for StartMode {
    fn from(mode: CanonicalMode) -> Self {
        Self::Kept(mode)
    }
}

impl StartSession {
    /// Minimal `StartSession` with empty optional fields, for struct-update defaults.
    pub fn empty(kind: AgentKind, project: PathBuf) -> Self {
        Self {
            kind,
            project,
            worktree: false,
            label: String::new(),
            args: Vec::new(),
            model: None,
            effort: None,
            resume: None,
            account: None,
            permission_mode: None,
        }
    }
}

/// Words that came home from an agent's box (sessions/home.rs) and when they left it (ms).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DraftHome {
    pub words: String,
    pub at: u64,
}

/// W35 picker: `fast` is set at a start that chose it and read from Claude's ↯ per snapshot; `ultracode` is known only
/// when Nunchiro started or typed it. Absent: not known.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Modes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultracode: Option<bool>,
    /// Claude's own sentence when it last refused ultracode ("Ultracode needs dynamic workflows turned on ..."), read
    /// from its screen; cleared by its next "on" or "off" line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Ticket 1010: Claude's own sentence when it turned fast mode off for the account ("Fast mode disabled · Out of
    /// usage credits"), read from the footer of its screen; gone when its ↯ shows again or a fast restart starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_note: Option<String>,
    /// Ticket 1010: fast mode is on but paused: set per snapshot while Claude draws its ↯ faint, with what its notice
    /// said when one was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_cooldown: Option<FastCooldown>,
}

/// Ticket 1010: `text` is Claude's notice before its "· resets in 5m" ("Fast limit reached, fast mode paused"), `until`
/// the epoch second that "in 5m" pointed at when the notice came. Both absent: the faint ↯ alone was read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FastCooldown {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// Ticket 372: `resets` as the agent printed it, `until` its epoch second.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SessionLimit {
    pub resets: String,
    pub until: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub armed: bool,
}

/// One canonical mode entry for a live ACP session: live-switchable (`availableModes`) vs
/// launch-only (`applies_after_restart`, updating stored startup permission only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AcpModeOption {
    pub canonical: CanonicalMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<String>,
    pub live: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub applies_after_restart: bool,
}

/// CHAT-MODELIST: the mode list's per-session facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModeState {
    pub skip: SkipPermissions,
    /// A walk to a picked mode: `error` is `None` while it runs and the reason once it stopped short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<ModeWalk>,
    /// ACP canonical modes supported by this session (live-switchable vs launch-only). Omitted for non-ACP.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub available: Vec<AcpModeOption>,
    /// Stored startup mode updated mid-session for a launch-only ACP choice (`Applies after restart`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_restart_mode: Option<CanonicalMode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModeWalk {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// v1a-33
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Blocked {
    pub reason: BlockedReason,
    pub path: PathBuf,
}

/// Ticket 1059: Claude's /context "Estimated usage by category" table, as its transcript record wrote it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Breakdown {
    /// When Claude wrote the record, epoch ms.
    pub at: u64,
    /// Empty: the record was there but its table could not be read.
    pub rows: Vec<BreakdownRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BreakdownRow {
    pub label: String,
    pub tokens: u64,
    pub pct: f64,
}

/// Summary count of live descendants (child seats at any depth and running provider-native subagents).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChildCounts {
    pub running: u32,
    pub needs_you: u32,
    pub failed: u32,
}

impl ChildCounts {
    /// Whether all three descendant buckets are zero.
    pub fn is_empty(self) -> bool {
        self.running == 0 && self.needs_you == 0 && self.failed == 0
    }

    /// Total live and failed descendants across all buckets.
    pub fn total(self) -> u32 {
        self.running
            .saturating_add(self.needs_you)
            .saturating_add(self.failed)
    }

    /// Accumulate another count bucket-wise.
    pub fn add(&mut self, other: Self) {
        self.running = self.running.saturating_add(other.running);
        self.needs_you = self.needs_you.saturating_add(other.needs_you);
        self.failed = self.failed.saturating_add(other.failed);
    }

    /// Subtract another count bucket-wise, saturating at zero.
    pub fn saturating_sub(self, other: Self) -> Self {
        Self {
            running: self.running.saturating_sub(other.running),
            needs_you: self.needs_you.saturating_sub(other.needs_you),
            failed: self.failed.saturating_sub(other.failed),
        }
    }
}
