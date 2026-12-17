//! Closed vocabulary enums shared by wire contracts, safety gates, and core domains.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Claude,
    Codex,
    Shell,
    // V2-4a: an ACP agent declared in `agents.toml`; its name is the session's `acp_agent` (on start, `args[0]`).
    Acp,
}

// v1a-09: when agents end. `keep_running` is the default: the window and the app may quit, agents stay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Lifetime {
    #[default]
    KeepRunning,
    EndWithApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Running,
    Failed,
    Exited,
    Resumable,
    Closed,
}

/// Full access (Claude `bypassPermissions`) for one session. `Unavailable`: Claude's Shift+Tab cycle has no such
/// mode (the session was not launched with the flags that list it); `Available`: pickable; `Disabled`: Claude's own
/// settings turn it off (`permissions.disableBypassPermissionsMode`); `NeedsSetting`: not in this session's cycle and the
/// stored choice is Ask, so a new session would not have it either; `Locked`: Nunchiro's synced `Allow Full access`
/// master switch is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SkipPermissions {
    Unavailable,
    Available,
    Disabled,
    NeedsSetting,
    Locked,
}

/// How much a chat does in one Mac app before it asks the owner. Ordered: a cap is the smaller of two.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HandsProfile {
    #[default]
    Careful,
    Smooth,
    TrustedApp,
}

/// The Canonical 5 permission modes shared across Claude, Codex, and Antigravity / ACP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum CanonicalMode {
    Manual,
    AcceptEdits,
    Plan,
    Auto,
    FullAccess,
}

impl CanonicalMode {
    /// Kebab-case wire key matching serde serialization.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AcceptEdits => "accept-edits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::FullAccess => "full-access",
        }
    }
}

/// Ticket 362 (owner 11-09): an agent's stored permission for the sessions the owner starts. `Own` adds no flag and leaves
/// the agent's own setting in charge. Stored by these names: never rename one.
// No `Ord` or `PartialOrd`: `Own` has no rank, so order only through `caps::rank` after `caps::resolve`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
    pub fn deserialize_or_own<'de, D: serde::Deserializer<'de>>(de: D) -> Self {
        Self::deserialize(de).unwrap_or(Self::Own)
    }
}

// V2-1b
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HolderStatus {
    /// The holder is older than this core: "Needs restart after update" (Restart session).
    NeedsRestart,
    /// The holder is newer than this core: not attached, "Update Nunchiro".
    UpdateNunchiro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BlockedReason {
    FileAccess,
}

/// V2-2d: the steps of an account remove, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RemoveStep {
    Check,
    Logout,
    Move,
    // Ticket 322: "Your own" only: the agent login in a visible tab.
    Login,
}

/// Closed seat classification for local-only enforcement (§5.11.3, §5.11.6).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SeatClass {
    #[default]
    Worker,
    OwnerSession,
    HomeBot,
    PrivateBot,
    ChiefOfStaff,
    Lead,
    Hands,
    Pay,
    ProfileBound,
}

impl SeatClass {
    pub fn parse_cli(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "worker" => Ok(Self::Worker),
            "owner_session" | "owner-session" => Ok(Self::OwnerSession),
            "home_bot" | "home-bot" => Ok(Self::HomeBot),
            "private_bot" | "private-bot" => Ok(Self::PrivateBot),
            "chief_of_staff" | "chief-of-staff" => Ok(Self::ChiefOfStaff),
            "lead" => Ok(Self::Lead),
            "hands" => Ok(Self::Hands),
            "pay" => Ok(Self::Pay),
            "profile_bound" | "profile-bound" => Ok(Self::ProfileBound),
            other => Err(format!(
                "invalid seat class {other:?}; use worker, owner_session, home_bot, private_bot, chief_of_staff, lead, hands, pay, or profile_bound"
            )),
        }
    }
}

/// Whether a runtime inherits its own native MCP configuration or runs with native MCP isolated off.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum NativeMcp {
    #[default]
    Inherit,
    Off,
}

/// Read-only snapshot of a seat's resolved launch grants: verified sealed MCP servers, verified
/// skills, native MCP isolation state, and Home cloud-connector opt-in.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EffectiveGrants {
    #[serde(default)]
    pub mcp_servers: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub native_mcp: NativeMcp,
    #[serde(default)]
    pub home_connectors: bool,
}
