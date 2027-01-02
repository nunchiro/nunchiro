//! Typed refusal codes carried over `Response = Result<Reply, String>` via exact
//! `"<code>: <message>"` prefixes and emitted as an optional `refusal: { code, params }`
//! sibling on WebSocket error envelopes (ADR 0004).
use crate::envelope::UnknownVariant;
use crate::hands::HandsRefusalCode;
use nunchiro_vocab::Refusal;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map as JsonMap, Value};
use std::collections::BTreeMap;
use std::fmt;

/// The typed remote/delegation refusal codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RefusalCode {
    Offline,
    UnsupportedVersion,
    ProjectNotAllowed,
    ApprovalRequired,
    CapacityFull,
    ReadOnlyLink,
    LocalOnly,
    NoReadyMachine,
    NeedsUnmet,
    StartOutcomeUnknown,
}

impl RefusalCode {
    pub const ALL: [Self; 10] = [
        Self::Offline,
        Self::UnsupportedVersion,
        Self::ProjectNotAllowed,
        Self::ApprovalRequired,
        Self::CapacityFull,
        Self::ReadOnlyLink,
        Self::LocalOnly,
        Self::NoReadyMachine,
        Self::NeedsUnmet,
        Self::StartOutcomeUnknown,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::UnsupportedVersion => "unsupported_version",
            Self::ProjectNotAllowed => "project_not_allowed",
            Self::ApprovalRequired => "approval_required",
            Self::CapacityFull => "capacity_full",
            Self::ReadOnlyLink => "read_only_link",
            Self::LocalOnly => "local_only",
            Self::NoReadyMachine => "no_ready_machine",
            Self::NeedsUnmet => "needs_unmet",
            Self::StartOutcomeUnknown => "start_outcome_unknown",
        }
    }

    pub fn from_known_str(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.as_str() == s)
    }

    /// Format a refusal message with an exact `<code>: ` prefix (idempotent if already prefixed).
    pub fn format(self, message: &str) -> String {
        let prefix = format!("{}: ", self.as_str());
        if message.starts_with(&prefix) {
            message.to_string()
        } else {
            format!("{prefix}{message}")
        }
    }

    /// Build a structured [`Refusal`] carrying this code.
    pub fn refusal(self, message: impl Into<String>) -> Refusal {
        Refusal::coded(self.as_str(), message)
    }

    /// Parse an exact leading `<code>: ` prefix. Never scrapes English prose.
    pub fn parse(err: &str) -> Option<Self> {
        for code in Self::ALL {
            let prefix = code.as_str();
            if err.starts_with(prefix) && err[prefix.len()..].starts_with(": ") {
                return Some(code);
            }
        }
        None
    }
}

/// Core control-plane, delivery, session, and safety refusal codes.
///
/// [`CoreRefusalCode::parse`] recognizes both exact `"<code>: "` wire prefixes and the canonical
/// legacy wire strings emitted by older or backward-compatible cores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CoreRefusalCode {
    Uncertain,
    AgentEnded,
    NoInterrupt,
    AgentBlocked,
    StepStale,
    CapsEscalationDenied,
    ProfileRevoked,
    ReachDenied,
    OutwardApprovalRequired,
    CoreStopping,
    CoreQuitting,
    CoreBusy,
    TooManyRequests,
    MalformedRequest,
    SessionNotFound,
    ScreenNotCurrent,
    WorktreeBusy,
    ScreenRedrawing,
    TrustWindowOnly,
    OwnAccountOnly,
    NoTeammate,
    MayHaveRun,
    SearchCanceled,
    UnsupportedOperation,
    ProjectNotRegistered,
}

impl CoreRefusalCode {
    pub const ALL: [Self; 25] = [
        Self::Uncertain,
        Self::AgentEnded,
        Self::NoInterrupt,
        Self::AgentBlocked,
        Self::StepStale,
        Self::CapsEscalationDenied,
        Self::ProfileRevoked,
        Self::ReachDenied,
        Self::OutwardApprovalRequired,
        Self::CoreStopping,
        Self::CoreQuitting,
        Self::CoreBusy,
        Self::TooManyRequests,
        Self::MalformedRequest,
        Self::SessionNotFound,
        Self::ScreenNotCurrent,
        Self::WorktreeBusy,
        Self::ScreenRedrawing,
        Self::TrustWindowOnly,
        Self::OwnAccountOnly,
        Self::NoTeammate,
        Self::MayHaveRun,
        Self::SearchCanceled,
        Self::UnsupportedOperation,
        Self::ProjectNotRegistered,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Uncertain => "uncertain",
            Self::AgentEnded => "agent_ended",
            Self::NoInterrupt => "no_interrupt",
            Self::AgentBlocked => "agent_blocked",
            Self::StepStale => "step_stale",
            Self::CapsEscalationDenied => "caps_escalation_denied",
            Self::ProfileRevoked => "profile_revoked",
            Self::ReachDenied => "reach_denied",
            Self::OutwardApprovalRequired => "outward_approval_required",
            Self::CoreStopping => "core_stopping",
            Self::CoreQuitting => "core_quitting",
            Self::CoreBusy => "core_busy",
            Self::TooManyRequests => "too_many_requests",
            Self::MalformedRequest => "malformed_request",
            Self::SessionNotFound => "session_not_found",
            Self::ScreenNotCurrent => "screen_not_current",
            Self::WorktreeBusy => "worktree_busy",
            Self::ScreenRedrawing => "screen_redrawing",
            Self::TrustWindowOnly => "trust_window_only",
            Self::OwnAccountOnly => "own_account_only",
            Self::NoTeammate => "no_teammate",
            Self::MayHaveRun => "may_have_run",
            Self::SearchCanceled => "search_canceled",
            Self::UnsupportedOperation => "unsupported_operation",
            Self::ProjectNotRegistered => "project_not_registered",
        }
    }

    pub fn from_known_str(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|code| code.as_str() == s)
    }

    /// Format a refusal message with an exact `<code>: ` prefix (idempotent if already prefixed).
    pub fn format(self, message: &str) -> String {
        let prefix = format!("{}: ", self.as_str());
        if message.starts_with(&prefix) {
            message.to_string()
        } else {
            format!("{prefix}{message}")
        }
    }

    /// Build a structured [`Refusal`] carrying this code.
    pub fn refusal(self, message: impl Into<String>) -> Refusal {
        Refusal::coded(self.as_str(), message)
    }

    /// Parse an exact leading `<code>: ` prefix or canonical legacy wire wording.
    pub fn parse(err: &str) -> Option<Self> {
        for code in Self::ALL {
            let prefix = code.as_str();
            if err.starts_with(prefix) && err[prefix.len()..].starts_with(": ") {
                return Some(code);
            }
        }
        match err {
            "agent_blocked" => Some(Self::AgentBlocked),
            "core is stopping; request not served" => Some(Self::CoreStopping),
            "core is quitting; request not served" => Some(Self::CoreQuitting),
            "core is busy; not exiting" => Some(Self::CoreBusy),
            "too many requests in flight; try again" => Some(Self::TooManyRequests),
            "malformed request" => Some(Self::MalformedRequest),
            "session not found" => Some(Self::SessionNotFound),
            "screen not current, try again" => Some(Self::ScreenNotCurrent),
            "worktree operation in progress" => Some(Self::WorktreeBusy),
            "decision is redrawing after a resize; answer again" => Some(Self::ScreenRedrawing),
            "trust this folder in the Nunchiro window" => Some(Self::TrustWindowOnly),
            "a session can start sessions only on its own account" => Some(Self::OwnAccountOnly),
            "Nunchiro Hands took this job but did not reply in time; outcome is unknown" => {
                Some(Self::MayHaveRun)
            }
            "search canceled" => Some(Self::SearchCanceled),
            "unknown task operation" => Some(Self::UnsupportedOperation),
            "choose a registered project" => Some(Self::ProjectNotRegistered),
            _ if err.starts_with("no teammate ") => Some(Self::NoTeammate),
            _ if err.starts_with("hands_handoff: may_have_run:") => Some(Self::MayHaveRun),
            _ => None,
        }
    }
}

/// Forward-compatible wire refusal code carried on WebSocket `refusal: { code, params }` siblings.
#[derive(Debug, Clone, PartialEq)]
pub enum WireRefusalCode {
    Remote(RefusalCode),
    Hands(HandsRefusalCode),
    Core(CoreRefusalCode),
    Unknown(UnknownVariant),
}

impl WireRefusalCode {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Remote(c) => c.as_str(),
            Self::Hands(c) => c.as_str(),
            Self::Core(c) => c.as_str(),
            Self::Unknown(u) => u.kind.as_str(),
        }
    }

    pub fn is_known(&self) -> bool {
        !matches!(
            self,
            Self::Unknown(_) | Self::Hands(HandsRefusalCode::Unknown { .. })
        )
    }

    /// Decode a wire refusal code string, mapping unrecognized future codes to `Unknown`.
    pub fn from_code_str(s: &str) -> Self {
        if let Some(code) = RefusalCode::from_known_str(s) {
            return Self::Remote(code);
        }
        if HandsRefusalCode::KNOWN_CODES.contains(&s)
            && let Ok(code) = serde_json::from_value::<HandsRefusalCode>(Value::String(s.into()))
        {
            return Self::Hands(code);
        }
        if let Some(code) = CoreRefusalCode::from_known_str(s) {
            return Self::Core(code);
        }
        Self::Unknown(UnknownVariant {
            kind: s.to_string(),
            raw: Value::String(s.to_string()),
        })
    }

    /// Parse a wire error string into a known structured refusal code when recognized.
    pub fn parse(err: &str) -> Option<Self> {
        if err.starts_with("hands_handoff: may_have_run:") {
            return Some(Self::Core(CoreRefusalCode::MayHaveRun));
        }
        if let Some(code) = RefusalCode::parse(err) {
            return Some(Self::Remote(code));
        }
        if let Some(code) = HandsRefusalCode::parse(err) {
            return Some(Self::Hands(code));
        }
        CoreRefusalCode::parse(err).map(Self::Core)
    }
}

impl Serialize for WireRefusalCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Unknown(u) => u.raw.serialize(serializer),
            Self::Hands(h) => h.serialize(serializer),
            known => serializer.serialize_str(known.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for WireRefusalCode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct WireRefusalCodeVisitor;

        impl<'de> Visitor<'de> for WireRefusalCodeVisitor {
            type Value = WireRefusalCode;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a refusal code string or JSON object")
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<Self::Value, E> {
                Ok(WireRefusalCode::from_code_str(s))
            }

            fn visit_string<E: de::Error>(self, s: String) -> Result<Self::Value, E> {
                Ok(WireRefusalCode::from_code_str(&s))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = JsonMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate field `{key}`")));
                    }
                    let val = map.next_value::<Value>()?;
                    fields.insert(key, val);
                }
                let kind = fields
                    .get("kind")
                    .or_else(|| fields.get("code"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                Ok(WireRefusalCode::Unknown(UnknownVariant {
                    kind,
                    raw: Value::Object(fields),
                }))
            }
        }

        deserializer.deserialize_any(WireRefusalCodeVisitor)
    }
}

/// Optional structured refusal sibling emitted on WebSocket error envelopes:
/// `{ "id": n, "response": { "Err": "<code>: <message>" }, "refusal": { "code": "...", "params": {} } }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WsRefusal {
    pub code: WireRefusalCode,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

impl WsRefusal {
    pub fn new(code: WireRefusalCode) -> Self {
        Self {
            code,
            params: BTreeMap::new(),
        }
    }

    pub fn from_refusal(refusal: &Refusal) -> Option<Self> {
        let code = refusal.code().filter(|c| !c.is_empty())?;
        let params = refusal
            .params
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect();
        Some(Self {
            code: WireRefusalCode::from_code_str(code),
            params,
        })
    }

    pub fn parse(err: &str) -> Option<Self> {
        WireRefusalCode::parse(err).map(Self::new)
    }
}

/// Serialize a WebSocket reply envelope `{"id": id, "response": response}`, adding the optional
/// `"refusal": { "code", "params" }` sibling when `response` is an `Err` with a structured code.
pub fn ws_reply_frame<T: Serialize>(id: u64, response: &Result<T, String>) -> Value {
    match response {
        Ok(_) => serde_json::json!({ "id": id, "response": response }),
        Err(err) => match WsRefusal::parse(err) {
            Some(refusal) => {
                serde_json::json!({ "id": id, "response": response, "refusal": refusal })
            }
            None => serde_json::json!({ "id": id, "response": response }),
        },
    }
}

/// Serialize a WebSocket refusal envelope from a structured [`Refusal`] (preserving any `params`
/// on the `refusal` sibling while formatting `response.Err` as `"<code>: <message>"`).
pub fn ws_refusal_frame(id: u64, refusal: &Refusal) -> Value {
    let wire = refusal.to_wire_string();
    let response: Result<(), String> = Err(wire);
    match WsRefusal::from_refusal(refusal) {
        Some(sibling) => {
            serde_json::json!({ "id": id, "response": response, "refusal": sibling })
        }
        None => serde_json::json!({ "id": id, "response": response }),
    }
}

/// True when an error string reports an unrecognized wire variant (from an older or newer core).
pub fn is_unknown_variant_error(err: &str) -> bool {
    err.to_ascii_lowercase().contains("unknown variant")
}

/// True when an error string reports an unrecognized wire variant for a specific `op` name.
pub fn is_unknown_variant_of(err: &str, op: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains(&format!("unknown variant `{}`", op.to_ascii_lowercase()))
}

/// True when a remote or daemon error indicates an incompatible protocol/Nunchiro version.
pub fn is_unsupported_version_error(err: &str) -> bool {
    if RefusalCode::parse(err) == Some(RefusalCode::UnsupportedVersion) {
        return true;
    }
    let lower = err.to_ascii_lowercase();
    lower.contains("version mismatch")
        || lower.contains("unknown variant")
        || lower.contains("older nunchiro")
}

/// Classify a transport/wire error from a remote machine into a typed SET-2 refusal when it is not already typed.
pub fn classify_remote_error(alias: &str, err: &str) -> String {
    if RefusalCode::parse(err).is_some() {
        return err.to_string();
    }
    let lower = err.to_ascii_lowercase();
    if lower.contains("unknown variant `admit`")
        || lower.contains("unknown variant `machine_start`")
        || lower.contains("unknown variant `machine_settings`")
        || lower.contains("version mismatch")
        || lower.contains("older nunchiro")
        || lower.contains("malformed request")
    {
        return RefusalCode::UnsupportedVersion.format(&format!(
            "{alias} runs an older Nunchiro that cannot enforce this request ({err})"
        ));
    }
    if lower.contains("not mapped")
        || lower.contains("outside remote project mapping")
        || lower.contains("project is not mapped")
    {
        return RefusalCode::ProjectNotAllowed.format(err);
    }
    if lower.contains("access level")
        || lower.contains("approval required")
        || lower.contains("requires higher machine access")
    {
        return RefusalCode::ApprovalRequired.format(err);
    }
    // Only clear pre-send/connect failures become `offline:`. A post-send timeout stays untyped
    // (uncertain) so a Lead never treats a slow worktree start as "nothing started" and spawns a duplicate.
    if is_pre_connect_offline(&lower) {
        return RefusalCode::Offline.format(err);
    }
    err.to_string()
}

fn is_pre_connect_offline(lower: &str) -> bool {
    lower.contains("connection refused")
        || lower.contains("could not resolve")
        || lower.contains("unreachable")
        || lower.contains("channel is down")
        || lower.contains("not listed")
        || lower.contains("machine is being forgotten")
        || lower.contains("host key")
        || lower.contains("closed before")
        || lower.contains("failed to connect")
        || lower.contains("no route to host")
        || lower.contains("permission denied (")
}

fn is_version_mismatch(lower: &str) -> bool {
    lower.contains("unknown variant `admit`")
        || lower.contains("unknown variant `machine_start`")
        || lower.contains("unknown variant `machine_settings`")
        || lower.contains("version mismatch")
        || lower.contains("older nunchiro")
        || lower.contains("malformed request")
}

fn is_ssh_pre_connect_offline(ssh_prefix: &str, lower: &str) -> bool {
    lower.contains("ssh: connect to host")
        || lower.contains("ssh: could not resolve hostname")
        || lower.contains("kex_exchange_identification:")
        || lower.contains("host key verification failed")
        || (lower.starts_with(ssh_prefix) && lower.contains("permission denied ("))
        || lower.contains("channel is down")
}

fn is_midstream_transport_loss(lower: &str) -> bool {
    lower.contains("ssh_dispatch_run_fatal")
        || lower.contains("client_loop:")
        || lower.contains("invalid or oversized remote reply")
        || lower.contains("timed out")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("unexpected eof")
        || lower.contains("channel closed")
        || lower.contains("closed while waiting")
}

/// Classify a transport/wire error for a dispatched remote `Start` / `StartAnyway`.
/// Only anchored pre-exec SSH connect/handshake failures become `offline:`; mid-session drops,
/// timeouts, truncated replies, and unknown non-zero SSH exits become `start_outcome_unknown:`
/// so balanced placement NEVER retries another machine. Decoded remote application errors
/// (such as `worktree start failed` or holder socket errors) are NEVER rewritten to `offline:`
/// or `start_outcome_unknown:`.
pub fn classify_remote_start_error(alias: &str, err: &str) -> String {
    if RefusalCode::parse(err).is_some() {
        return err.to_string();
    }
    let lower = err.to_ascii_lowercase();
    if is_version_mismatch(&lower) {
        return RefusalCode::UnsupportedVersion.format(&format!(
            "{alias} runs an older Nunchiro that cannot enforce this request ({err})"
        ));
    }
    let ssh_prefix = format!("machine {}: ssh ", alias.to_ascii_lowercase());
    if is_midstream_transport_loss(&lower) && !lower.contains("worktree start failed") {
        return RefusalCode::StartOutcomeUnknown.format(err);
    }
    if is_ssh_pre_connect_offline(&ssh_prefix, &lower) {
        return RefusalCode::Offline.format(err);
    }
    if lower.starts_with(&ssh_prefix) {
        return RefusalCode::StartOutcomeUnknown.format(err);
    }
    err.to_string()
}

/// True ONLY for definite pre-side-effect refusals (`capacity_full`, `offline`) after which a
/// balanced start may safely try the next eligible candidate. Lost/ambiguous replies
/// (`start_outcome_unknown`) and post-side-effect failures (`worktree start failed`) ALWAYS
/// return `false`.
pub fn is_definite_pre_side_effect_refusal(err: &str) -> bool {
    matches!(
        RefusalCode::parse(err),
        Some(RefusalCode::CapacityFull | RefusalCode::Offline)
    )
}
