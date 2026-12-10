//! Session mode, permission, holder, and board task request types re-exported from `api`.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// W35 picker: `fast` is set at a start that chose it and read from Claude's ↯ per snapshot; `ultracode` is known only
/// when Nunchiro started or typed it. Absent: not known.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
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
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FastCooldown {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// Ticket 372: `resets` as the agent printed it, `until` its epoch second.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SessionLimit {
    pub resets: String,
    pub until: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub armed: bool,
}

/// CHAT-MODELIST: the mode list's per-session facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ModeState {
    pub skip: SkipPermissions,
    /// A walk to a picked mode: `error` is `None` while it runs and the reason once it stopped short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<ModeWalk>,
}

/// Bypass permissions (Claude `bypassPermissions`) for one session. `Unavailable`: Claude's Shift+Tab cycle has no such
/// mode (the session was not launched with the flags that list it); `Available`: pickable; `Disabled`: Claude's own
/// settings turn it off (`permissions.disableBypassPermissionsMode`); `NeedsSetting`: not in this session's cycle and the
/// stored choice is Ask, so a new session would not have it either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SkipPermissions {
    Unavailable,
    Available,
    Disabled,
    NeedsSetting,
}

/// Ticket 362 (owner 11-09): an agent's stored permission for the sessions the owner starts. `Own` adds no flag and leaves
/// the agent's own setting in charge. Stored by these names: never rename one.
// No `Ord` or `PartialOrd`: `Own` has no rank, so order only through `caps::rank` after `caps::resolve`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum PermissionChoice {
    Own,
    Ask,
    AcceptEdits,
    Auto,
    FullAccess,
}

impl PermissionChoice {
    /// A stored value this build cannot read adds no flag.
    pub(crate) fn deserialize_or_own(value: &serde_json::Value) -> Self {
        Self::deserialize(value).unwrap_or(Self::Own)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ModeWalk {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// V2-1b
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HolderStatus {
    /// The holder is older than this core: "Needs restart after update" (Restart session).
    NeedsRestart,
    /// The holder is newer than this core: not attached, "Update Nunchiro".
    UpdateNunchiro,
}

// v1a-33
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Blocked {
    pub reason: BlockedReason,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BlockedReason {
    FileAccess,
}

/// V2-2d: the steps of an account remove, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RemoveStep {
    Check,
    Logout,
    Move,
    // Ticket 322: "Your own" only: the agent login in a visible tab.
    Login,
}

/// V2.5-36 (ticket 184): board task writes, served by `board::handle_task`. Kept out of `Request` so this
/// lane does not touch the exhaustive dispatch in sessions.rs and http/browser.rs; ticket 183 folds them
/// in (same `op` tags, so the wire does not change) when it routes and gates them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BoardTaskRequest {
    // Sets a manual card's task fields; an omitted field keeps its value, `"receipt": null` clears it.
    BoardTaskPut {
        id: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default, rename = "ref")]
        reference: Option<String>,
        #[serde(default, deserialize_with = "crate::board::present")]
        receipt: Option<Option<crate::board::Receipt>>,
        #[serde(default)]
        waits_on: Option<Vec<String>>,
        #[serde(default)]
        attachments: Option<Vec<crate::board::Attachment>>,
    },
    // Restores a manual card's state before its last change (one step).
    BoardUndo {
        id: String,
    },
}
