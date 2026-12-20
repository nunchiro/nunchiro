//! Single authoritative mapping between each runtime's native permission modes and the Canonical 5
//! (`Manual · Accept edits · Plan · Auto · Full access`) for Claude, Codex, and Antigravity / ACP,
//! plus the synced core master unlock `Allow Full access`.
use crate::api::{AgentKind, CanonicalMode, PermissionChoice};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Synced `settings.json` `features` key for the `Allow Full access` master unlock.
/// Absent or `null` defaults to `true` (preserving existing Desktop users on update);
/// explicit `false` or any malformed non-boolean value fails closed (`false`).
pub const ALLOW_FULL_ACCESS_KEY: &str = "permissions.allow_full_access";

/// Consistent refusal string returned by core whenever `Allow Full access` is off.
pub const ALLOW_FULL_ACCESS_REFUSAL: &str =
    "Allow Full access is off; turn it on in Permissions & Approvals";

/// Locked subtitle for `Full access` across Desktop and Mobile.
pub const FULL_ACCESS_SUBTITLE: &str =
    "No session prompts when unlocked · Pay & Mac grants stay gated";

/// Locked explicit Home seat exception notice for `Full access`.
pub const FULL_ACCESS_HOME_NOTE: &str = "On a Home seat, Full access still asks before shell commands unless the chief mode is full-access-shell.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RuntimeModeSpec {
    pub supported: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct CanonicalModeInfo {
    pub id: CanonicalMode,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_note: Option<String>,
    pub claude: RuntimeModeSpec,
    pub codex: RuntimeModeSpec,
    pub acp: RuntimeModeSpec,
}

fn spec(native: Option<&str>, detail: Option<&str>) -> RuntimeModeSpec {
    RuntimeModeSpec {
        supported: native.is_some(),
        native: native.map(String::from),
        native_detail: detail.map(String::from),
    }
}

/// The single authoritative Canonical 5 table shared by core, Desktop, and Mobile.
pub fn canonical() -> Vec<CanonicalModeInfo> {
    vec![
        CanonicalModeInfo {
            id: CanonicalMode::Manual,
            label: "Manual".into(),
            subtitle: None,
            home_note: None,
            claude: spec(Some("manual"), Some("Normal / Ask")),
            codex: spec(Some("ask"), Some("Ask")),
            acp: spec(Some("request-review"), Some("Request Review / Default")),
        },
        CanonicalModeInfo {
            id: CanonicalMode::AcceptEdits,
            label: "Accept edits".into(),
            subtitle: None,
            home_note: None,
            claude: spec(Some("acceptEdits"), Some("acceptEdits")),
            codex: spec(None, None),
            acp: spec(Some("accept-edits"), Some("--mode accept-edits")),
        },
        CanonicalModeInfo {
            id: CanonicalMode::Plan,
            label: "Plan".into(),
            subtitle: None,
            home_note: None,
            claude: spec(Some("plan"), Some("plan")),
            codex: spec(Some("plan"), Some("plan")),
            acp: spec(Some("plan"), Some("--mode plan")),
        },
        CanonicalModeInfo {
            id: CanonicalMode::Auto,
            label: "Auto".into(),
            subtitle: None,
            home_note: None,
            claude: spec(Some("auto"), Some("auto")),
            codex: spec(Some("auto"), Some("auto")),
            acp: spec(Some("auto"), Some("Auto (permission_answers)")),
        },
        CanonicalModeInfo {
            id: CanonicalMode::FullAccess,
            label: "Full access".into(),
            subtitle: Some(FULL_ACCESS_SUBTITLE.into()),
            home_note: Some(FULL_ACCESS_HOME_NOTE.into()),
            claude: spec(Some("bypassPermissions"), Some("bypassPermissions")),
            codex: spec(Some("full-access"), Some("full-access")),
            acp: spec(
                Some("turbo"),
                Some("Turbo (--dangerously-skip-permissions)"),
            ),
        },
    ]
}

/// Maps a runtime's native mode name (or alias) to its `CanonicalMode`.
/// Returns `None` for unknown values or modes unsupported by that runtime (e.g. Codex `accept-edits`).
pub fn from_native(kind: AgentKind, raw: &str) -> Option<CanonicalMode> {
    use CanonicalMode::*;
    let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
    match kind {
        AgentKind::Claude => match norm.as_str() {
            "manual" | "normal" | "default" | "ask" => Some(Manual),
            "accept edits" | "accept-edits" | "acceptedits" => Some(AcceptEdits),
            "plan" => Some(Plan),
            "auto" => Some(Auto),
            "bypass permissions" | "bypass-permissions" | "bypasspermissions" | "full-access"
            | "fullaccess" | "dontask" | "dont-ask" => Some(FullAccess),
            _ => None,
        },
        AgentKind::Codex => match norm.as_str() {
            "ask" | "manual" | "default" | "on-request" | "approval-required" => Some(Manual),
            "plan" | "read-only" | "readonly" => Some(Plan),
            "auto" | "approve-for-me" => Some(Auto),
            "full-access" | "fullaccess" | "yolo" | "danger-full-access" => Some(FullAccess),
            _ => None,
        },
        AgentKind::Acp => match norm.as_str() {
            "request-review" | "request review" | "default" | "manual" | "ask"
            | "approval-required" => Some(Manual),
            "accept-edits" | "accept edits" | "acceptedits" | "auto-accept-edits" => {
                Some(AcceptEdits)
            }
            "plan" | "read-only" | "readonly" => Some(Plan),
            "auto" | "approve-for-me" => Some(Auto),
            "turbo" | "full-access" | "fullaccess" | "bypass" | "bypass permissions"
            | "bypass-permissions" | "bypasspermissions" | "yolo" | "danger-full-access"
            | "dontask" | "dont-ask" => Some(FullAccess),
            _ => None,
        },
        AgentKind::Shell => None,
    }
}

/// Maps a `CanonicalMode` to the runtime's primary native mode value, or `None` when unsupported.
pub fn to_native(kind: AgentKind, mode: CanonicalMode) -> Option<&'static str> {
    use CanonicalMode::*;
    match (kind, mode) {
        (AgentKind::Claude, Manual) => Some("manual"),
        (AgentKind::Claude, AcceptEdits) => Some("acceptEdits"),
        (AgentKind::Claude, Plan) => Some("plan"),
        (AgentKind::Claude, Auto) => Some("auto"),
        (AgentKind::Claude, FullAccess) => Some("bypassPermissions"),
        (AgentKind::Codex, Manual) => Some("ask"),
        (AgentKind::Codex, AcceptEdits) => None,
        (AgentKind::Codex, Plan) => Some("plan"),
        (AgentKind::Codex, Auto) => Some("auto"),
        (AgentKind::Codex, FullAccess) => Some("full-access"),
        (AgentKind::Acp, Manual) => Some("request-review"),
        (AgentKind::Acp, AcceptEdits) => Some("accept-edits"),
        (AgentKind::Acp, Plan) => Some("plan"),
        (AgentKind::Acp, Auto) => Some("auto"),
        (AgentKind::Acp, FullAccess) => Some("turbo"),
        (AgentKind::Shell, _) => None,
    }
}

/// Whether `kind` supports `mode`.
pub fn supports(kind: AgentKind, mode: CanonicalMode) -> bool {
    to_native(kind, mode).is_some()
}

/// Display label of a `CanonicalMode` (English Canonical 5).
pub fn label(mode: CanonicalMode) -> &'static str {
    match mode {
        CanonicalMode::Manual => "Manual",
        CanonicalMode::AcceptEdits => "Accept edits",
        CanonicalMode::Plan => "Plan",
        CanonicalMode::Auto => "Auto",
        CanonicalMode::FullAccess => "Full access",
    }
}

/// Maps a stored `PermissionChoice` to its `CanonicalMode` (`Own` has no fixed canonical mode).
pub fn from_choice(choice: PermissionChoice) -> Option<CanonicalMode> {
    match choice {
        PermissionChoice::Own => None,
        PermissionChoice::Ask => Some(CanonicalMode::Manual),
        PermissionChoice::AcceptEdits => Some(CanonicalMode::AcceptEdits),
        PermissionChoice::Auto => Some(CanonicalMode::Auto),
        PermissionChoice::FullAccess => Some(CanonicalMode::FullAccess),
    }
}

/// Maps a `CanonicalMode` to its ceiling-comparable `PermissionChoice` (`Plan` ranks with `Ask`).
pub fn to_choice(mode: CanonicalMode) -> PermissionChoice {
    match mode {
        CanonicalMode::Manual | CanonicalMode::Plan => PermissionChoice::Ask,
        CanonicalMode::AcceptEdits => PermissionChoice::AcceptEdits,
        CanonicalMode::Auto => PermissionChoice::Auto,
        CanonicalMode::FullAccess => PermissionChoice::FullAccess,
    }
}

pub(crate) fn stricter(a: CanonicalMode, b: CanonicalMode) -> CanonicalMode {
    use CanonicalMode::*;
    let rank = |m| match m {
        Plan => 0,
        Manual => 1,
        AcceptEdits => 2,
        Auto => 3,
        FullAccess => 4,
    };
    if rank(a) <= rank(b) { a } else { b }
}

/// Reads the synced `Allow Full access` master unlock from `settings.json` `features`.
/// Absent or `null` = `true` (default ON on update); malformed non-boolean fails closed (`false`).
pub fn allow_full_access_from_features(features: &BTreeMap<String, Value>) -> bool {
    match features.get(ALLOW_FULL_ACCESS_KEY) {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => false,
    }
}

/// Validates a `settings.json` `features` write for `permissions.allow_full_access`.
pub(crate) fn check_allow_full_access_flag(value: &Value) -> Result<(), String> {
    match value {
        Value::Null | Value::Bool(_) => Ok(()),
        _ => Err(format!("{ALLOW_FULL_ACCESS_KEY}: expected true or false")),
    }
}
