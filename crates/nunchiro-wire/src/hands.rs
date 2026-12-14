//! Domain sub-enum for local desktop hands helper IPC and Layer 1 bridges (ADR 0002, ADR 0004).
//!
//! Per-domain request/reply/refusal enums with co-located exhaustive default-deny `AccessRow`
//! classification, hand-written flat-wire `Deserialize` preserving exact
//! `serde::de::Error::unknown_variant(op, HANDS_ALL_OPS)` wording, and forward-compatible
//! `Unknown` decoding on client-read enums.
use crate::envelope::UnknownVariant;
use nunchiro_vocab::{
    AccessRow, AgentAccess, HUMAN_ONLY, HandsAccess, HomeLockedAccess, LockKind, OwnerAccess,
};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Protocol version spoken by the hands wire contract.
pub const HANDS_PROTOCOL_VERSION: u32 = 2;

/// Exact list of valid `op` discriminator values for `HandsReq`.
pub const HANDS_ALL_OPS: &[&str] = &[
    "hands_ping",
    "hands_status",
    "hands_capabilities",
    "hands_tcc_check",
    "hands_next",
    "hands_done",
    "hands_calendar_list",
    "hands_calendar_get",
    "hands_reminders_list",
    "hands_notes_search",
    "hands_notes_read",
    "hands_shortcut_list",
    "hands_bridge_stage",
    "hands_bridge_execute",
    "hands_bridge_reconcile",
    "hands_shortcut_allow",
    "hands_shortcut_revoke",
    "hands_shortcut_allowlist",
    "hands_verb",
    "hands_app_allow",
    "hands_app_revoke",
    "hands_app_allowlist",
    "hands_lease_request",
    "hands_lease_list",
    "hands_lease_revoke",
    "hands_pane_state",
    "hands_kill_switch",
    "hands_witness_shot",
];

/// Exact list of known `type` discriminator values for `HandsReply`.
const HANDS_REPLY_TYPES: &[&str] = &[
    "hands_pong",
    "hands_status",
    "hands_capabilities",
    "hands_tcc_check",
    "hands_job",
    "hands_ack",
    "hands_bridge_result",
    "hands_bridge_staged",
    "hands_shortcut_allowlist",
    "hands_verb_result",
    "hands_app_allowlist",
    "hands_lease_requested",
    "hands_lease_list",
    "hands_pane_state",
    "hands_kill_switch",
    "hands_witness_shot",
];

/// Exact list of valid `verb` discriminator values for `HandVerb`.
const HAND_VERBS: &[&str] = &[
    "apps",
    "windows",
    "snapshot",
    "press",
    "set_value",
    "select",
    "menu",
    "scroll",
    "screenshot",
    "handoff",
];

/// Closed Layer 2 `AXUIElement` verb set (zero raw coordinates, zero keystroke synthesis,
/// zero `CGVirtualDisplay`, zero foreground pointer hijack).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
pub enum HandVerb {
    Apps,
    Windows {
        app: String,
    },
    Snapshot {
        window: String,
        #[serde(default)]
        tree: bool,
    },
    Press {
        index: u32,
    },
    SetValue {
        index: u32,
        text: String,
    },
    Select {
        index: u32,
        option: String,
    },
    Menu {
        path: Vec<String>,
    },
    Scroll {
        down: bool,
    },
    Screenshot {
        window: String,
    },
    Handoff {
        reason: String,
    },
}

impl<'de> Deserialize<'de> for HandVerb {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandVerbVisitor;

        impl<'de> Visitor<'de> for HandVerbVisitor {
            type Value = HandVerb;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a closed HandVerb JSON object with a `verb` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (verb, mut fields) = read_unique_map(map, "verb")?;
                match verb.as_str() {
                    "apps" => {
                        reject_extra(&fields, &["verb"])?;
                        Ok(HandVerb::Apps)
                    }
                    "windows" => {
                        let app = take_typed(&mut fields, "app")?;
                        reject_extra(&fields, &["verb", "app"])?;
                        Ok(HandVerb::Windows { app })
                    }
                    "snapshot" => {
                        let window = take_typed(&mut fields, "window")?;
                        let tree = take_opt_typed(&mut fields, "tree")?.unwrap_or(false);
                        reject_extra(&fields, &["verb", "window", "tree"])?;
                        Ok(HandVerb::Snapshot { window, tree })
                    }
                    "press" => {
                        let index = take_typed(&mut fields, "index")?;
                        reject_extra(&fields, &["verb", "index"])?;
                        Ok(HandVerb::Press { index })
                    }
                    "set_value" => {
                        let index = take_typed(&mut fields, "index")?;
                        let text = take_typed(&mut fields, "text")?;
                        reject_extra(&fields, &["verb", "index", "text"])?;
                        Ok(HandVerb::SetValue { index, text })
                    }
                    "select" => {
                        let index = take_typed(&mut fields, "index")?;
                        let option = take_typed(&mut fields, "option")?;
                        reject_extra(&fields, &["verb", "index", "option"])?;
                        Ok(HandVerb::Select { index, option })
                    }
                    "menu" => {
                        let path = take_typed(&mut fields, "path")?;
                        reject_extra(&fields, &["verb", "path"])?;
                        Ok(HandVerb::Menu { path })
                    }
                    "scroll" => {
                        let down = take_typed(&mut fields, "down")?;
                        reject_extra(&fields, &["verb", "down"])?;
                        Ok(HandVerb::Scroll { down })
                    }
                    "screenshot" => {
                        let window = take_typed(&mut fields, "window")?;
                        reject_extra(&fields, &["verb", "window"])?;
                        Ok(HandVerb::Screenshot { window })
                    }
                    "handoff" => {
                        let reason = take_typed(&mut fields, "reason")?;
                        reject_extra(&fields, &["verb", "reason"])?;
                        Ok(HandVerb::Handoff { reason })
                    }
                    other => Err(de::Error::unknown_variant(other, HAND_VERBS)),
                }
            }
        }

        deserializer.deserialize_map(HandVerbVisitor)
    }
}

impl HandVerb {
    /// Canonical snake_case verb name matching the wire `verb` tag.
    pub const fn verb_name(&self) -> &'static str {
        match self {
            Self::Apps => "apps",
            Self::Windows { .. } => "windows",
            Self::Snapshot { .. } => "snapshot",
            Self::Press { .. } => "press",
            Self::SetValue { .. } => "set_value",
            Self::Select { .. } => "select",
            Self::Menu { .. } => "menu",
            Self::Scroll { .. } => "scroll",
            Self::Screenshot { .. } => "screenshot",
            Self::Handoff { .. } => "handoff",
        }
    }
}

/// Local-only request sub-enum for the hands helper and Layer 1 bridges.
#[derive(Debug, Clone, PartialEq)]
pub enum HandsReq {
    /// Lightweight liveness probe for the local hands helper.
    Ping,
    /// Query helper availability, version, and granted desktop apps.
    Status,
    /// Query supported operations, optionally scoped to one target app bundle id.
    Capabilities { target: Option<String> },
    /// Read-only check of whether the main app or core holds forbidden macOS TCC grants.
    TccCheck,
    /// Helper-only long-poll for the next queued bridge job (requires verified peer signature).
    HelperNext {
        helper_version: Option<String>,
        granted_apps: Vec<String>,
        protocol_version: Option<u32>,
        kill_switch_ready: Option<bool>,
        control_only: bool,
    },
    /// Helper-only completion report for one queued bridge job (requires verified peer signature).
    HelperDone {
        id: u64,
        ok: bool,
        result: Option<Value>,
        error: Option<String>,
    },
    /// Free read (`private` Reach): list Calendar events in a date window.
    CalendarList {
        from: Option<String>,
        to: Option<String>,
        calendar: Option<String>,
    },
    /// Free read (`private` Reach): fetch one Calendar event by identifier.
    CalendarGet {
        event_id: String,
        calendar: Option<String>,
    },
    /// Free read (`private` Reach): list Reminders items.
    RemindersList {
        list: Option<String>,
        include_completed: bool,
    },
    /// Free read (`private` Reach): search Notes via in-process helper Apple Events.
    NotesSearch { query: String, limit: Option<u32> },
    /// Free read (`private` Reach): read one Note by identifier via in-process helper Apple Events.
    NotesRead { note_id: String },
    /// Free read (`private` Reach): list macOS Shortcuts and their content SHA-256 digests.
    ShortcutList,
    /// Stage one Exact-card Layer 1 bridge write in the Outbox and Effect State Machine.
    BridgeStage {
        op: String,
        args: Value,
        source: Option<String>,
    },
    /// Spend an approved Exact-card permit and dispatch the write through the Effect State Machine.
    BridgeExecute {
        effect_id: String,
        op: String,
        args: Value,
    },
    /// Owner-only reconciliation of an `Unknown` effect record.
    BridgeReconcile { effect_id: String, applied: bool },
    /// Owner-only: pin a Shortcut name to its SHA-256 content hash on the allowlist.
    ShortcutAllow {
        name: String,
        content_sha256: String,
    },
    /// Owner-only: revoke a Shortcut from the allowlist.
    ShortcutRevoke { name: String },
    /// Owner-only: list allowlisted and revoked Shortcut pins.
    ShortcutAllowlist,
    /// Execute one closed Layer 2 `HandVerb` on an allowlisted Mac app via `Nunchiro Hands.app`.
    Verb {
        target: Option<String>,
        snapshot_id: Option<String>,
        verb: HandVerb,
    },
    /// Owner-only: allowlist a Mac app by verified code-sign `(bundle_id, team_id)` pair.
    AppAllow {
        bundle_id: String,
        team_id: String,
        electron: bool,
        allow_browser: bool,
    },
    /// Owner-only: revoke a Mac app from the Hands allowlist.
    AppRevoke { bundle_id: String },
    /// Owner-only: list allowlisted and revoked Mac app entries.
    AppAllowlist,
    /// Request a time- and op-bounded per-app Hands lease (raises a Mac-only `OwnerAsk::Lease` card).
    LeaseRequest {
        bundle_id: String,
        note: Option<String>,
    },
    /// List active non-expired Hands leases (owner sees all; agent session sees own leases only).
    LeaseList,
    /// Owner-only: immediately revoke one Hands lease by id, or all active leases when `None`.
    LeaseRevoke { lease_id: Option<String> },
    /// Owner-only: read Hands Control Pane state (leases, kill-switch readiness, AX outline, step log, witness ref).
    PaneState,
    /// Owner or verified helper: emergency stop ending all leases, purging approvals, aborting in-flight jobs, and exiting the helper.
    KillSwitch { reason: Option<String> },
    /// Owner-only: read one validated witness PNG by SHA-256 digest (`image/png` base64).
    WitnessShot { sha: String },
}

const OWNER_IDLE_READ: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const OWNER_OFFLOCK_WRITE: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const HELPER_POLL: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    hands: HandsAccess::Allow,
    lock_kind: LockKind::PreLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const HELPER_DONE: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    hands: HandsAccess::Allow,
    lock_kind: LockKind::PreLock,
    idle_read: false,
    holds_active: false,
    ..HUMAN_ONLY
};

const PRIVATE_READ: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const BRIDGE_STAGE: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::Locked,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const BRIDGE_EXECUTE: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const HANDS_VERB: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const HANDS_LEASE_LIST: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const HANDS_KILL_SWITCH: AccessRow = AccessRow {
    owner: OwnerAccess::Any,
    hands: HandsAccess::Allow,
    lock_kind: LockKind::PreLock,
    idle_read: false,
    holds_active: false,
    ..HUMAN_ONLY
};

impl HandsReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::Ping => "hands_ping",
            Self::Status => "hands_status",
            Self::Capabilities { .. } => "hands_capabilities",
            Self::TccCheck => "hands_tcc_check",
            Self::HelperNext { .. } => "hands_next",
            Self::HelperDone { .. } => "hands_done",
            Self::CalendarList { .. } => "hands_calendar_list",
            Self::CalendarGet { .. } => "hands_calendar_get",
            Self::RemindersList { .. } => "hands_reminders_list",
            Self::NotesSearch { .. } => "hands_notes_search",
            Self::NotesRead { .. } => "hands_notes_read",
            Self::ShortcutList => "hands_shortcut_list",
            Self::BridgeStage { .. } => "hands_bridge_stage",
            Self::BridgeExecute { .. } => "hands_bridge_execute",
            Self::BridgeReconcile { .. } => "hands_bridge_reconcile",
            Self::ShortcutAllow { .. } => "hands_shortcut_allow",
            Self::ShortcutRevoke { .. } => "hands_shortcut_revoke",
            Self::ShortcutAllowlist => "hands_shortcut_allowlist",
            Self::Verb { .. } => "hands_verb",
            Self::AppAllow { .. } => "hands_app_allow",
            Self::AppRevoke { .. } => "hands_app_revoke",
            Self::AppAllowlist => "hands_app_allowlist",
            Self::LeaseRequest { .. } => "hands_lease_request",
            Self::LeaseList => "hands_lease_list",
            Self::LeaseRevoke { .. } => "hands_lease_revoke",
            Self::PaneState => "hands_pane_state",
            Self::KillSwitch { .. } => "hands_kill_switch",
            Self::WitnessShot { .. } => "hands_witness_shot",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    ///
    /// No `_` wildcard arm: adding a new `HandsReq` variant forces an explicit classification at
    /// compile time. Every operation is strictly `LocalOnly` with `TokenAccess::Never` and
    /// `BrowserAccess::Deny`.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::Ping
            | Self::Status
            | Self::Capabilities { .. }
            | Self::TccCheck
            | Self::PaneState
            | Self::WitnessShot { .. } => OWNER_IDLE_READ,
            Self::ShortcutAllowlist | Self::AppAllowlist => OWNER_IDLE_READ,
            Self::HelperNext { .. } => HELPER_POLL,
            Self::HelperDone { .. } => HELPER_DONE,
            Self::KillSwitch { .. } => HANDS_KILL_SWITCH,
            Self::CalendarList { .. }
            | Self::CalendarGet { .. }
            | Self::RemindersList { .. }
            | Self::NotesSearch { .. }
            | Self::NotesRead { .. }
            | Self::ShortcutList => PRIVATE_READ,
            Self::BridgeStage { .. } => BRIDGE_STAGE,
            Self::BridgeExecute { .. } => BRIDGE_EXECUTE,
            Self::Verb { .. } | Self::LeaseRequest { .. } => HANDS_VERB,
            Self::LeaseList => HANDS_LEASE_LIST,
            Self::BridgeReconcile { .. }
            | Self::ShortcutAllow { .. }
            | Self::ShortcutRevoke { .. }
            | Self::AppAllow { .. }
            | Self::AppRevoke { .. }
            | Self::LeaseRevoke { .. } => OWNER_OFFLOCK_WRITE,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for HandsReq {
    fn access(&self) -> AccessRow {
        HandsReq::access(self)
    }
}

fn serialize_unit_op<S: Serializer>(op: &'static str, serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(Some(1))?;
    map.serialize_entry("op", op)?;
    map.end()
}

fn serialize_helper_req<S: Serializer>(req: &HandsReq, serializer: S) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::HelperNext {
            helper_version,
            granted_apps,
            protocol_version,
            kill_switch_ready,
            control_only,
        } => {
            let len = 2
                + usize::from(helper_version.is_some())
                + usize::from(protocol_version.is_some())
                + usize::from(kill_switch_ready.is_some())
                + usize::from(*control_only);
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_next")?;
            if let Some(v) = helper_version {
                map.serialize_entry("helper_version", v)?;
            }
            map.serialize_entry("granted_apps", granted_apps)?;
            if let Some(pv) = protocol_version {
                map.serialize_entry("protocol_version", pv)?;
            }
            if let Some(ks) = kill_switch_ready {
                map.serialize_entry("kill_switch_ready", ks)?;
            }
            if *control_only {
                map.serialize_entry("control_only", control_only)?;
            }
            map.end()
        }
        HandsReq::HelperDone {
            id,
            ok,
            result,
            error,
        } => {
            let len = 3 + usize::from(result.is_some()) + usize::from(error.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_done")?;
            map.serialize_entry("id", id)?;
            map.serialize_entry("ok", ok)?;
            if let Some(r) = result {
                map.serialize_entry("result", r)?;
            }
            if let Some(e) = error {
                map.serialize_entry("error", e)?;
            }
            map.end()
        }
        HandsReq::BridgeStage { op, args, source } => {
            let len = 3 + usize::from(source.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_bridge_stage")?;
            map.serialize_entry("bridge_op", op)?;
            map.serialize_entry("args", args)?;
            if let Some(s) = source {
                map.serialize_entry("source", s)?;
            }
            map.end()
        }
        HandsReq::BridgeExecute {
            effect_id,
            op,
            args,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("op", "hands_bridge_execute")?;
            map.serialize_entry("effect_id", effect_id)?;
            map.serialize_entry("bridge_op", op)?;
            map.serialize_entry("args", args)?;
            map.end()
        }
        HandsReq::BridgeReconcile { effect_id, applied } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", "hands_bridge_reconcile")?;
            map.serialize_entry("effect_id", effect_id)?;
            map.serialize_entry("applied", applied)?;
            map.end()
        }
        HandsReq::ShortcutAllow {
            name,
            content_sha256,
        } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("op", "hands_shortcut_allow")?;
            map.serialize_entry("name", name)?;
            map.serialize_entry("content_sha256", content_sha256)?;
            map.end()
        }
        HandsReq::ShortcutRevoke { name } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_shortcut_revoke")?;
            map.serialize_entry("name", name)?;
            map.end()
        }
        other => serialize_verb_and_app_req(other, serializer),
    }
}

fn serialize_verb_and_app_req<S: Serializer>(
    req: &HandsReq,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match req {
        HandsReq::Verb {
            target,
            snapshot_id,
            verb,
        } => {
            let len = 2 + usize::from(target.is_some()) + usize::from(snapshot_id.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_verb")?;
            if let Some(t) = target {
                map.serialize_entry("target", t)?;
            }
            if let Some(s) = snapshot_id {
                map.serialize_entry("snapshot_id", s)?;
            }
            map.serialize_entry("verb", verb)?;
            map.end()
        }
        HandsReq::AppAllow {
            bundle_id,
            team_id,
            electron,
            allow_browser,
        } => {
            let mut map = serializer.serialize_map(Some(5))?;
            map.serialize_entry("op", "hands_app_allow")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("team_id", team_id)?;
            map.serialize_entry("electron", electron)?;
            map.serialize_entry("allow_browser", allow_browser)?;
            map.end()
        }
        HandsReq::AppRevoke { bundle_id } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_app_revoke")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.end()
        }
        HandsReq::LeaseRequest { bundle_id, note } => {
            let len = 2 + usize::from(note.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_lease_request")?;
            map.serialize_entry("bundle_id", bundle_id)?;
            if let Some(n) = note {
                map.serialize_entry("note", n)?;
            }
            map.end()
        }
        HandsReq::LeaseRevoke { lease_id } => {
            let len = 1 + usize::from(lease_id.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_lease_revoke")?;
            if let Some(id) = lease_id {
                map.serialize_entry("lease_id", id)?;
            }
            map.end()
        }
        HandsReq::KillSwitch { reason } => {
            let len = 1 + usize::from(reason.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("op", "hands_kill_switch")?;
            if let Some(r) = reason {
                map.serialize_entry("reason", r)?;
            }
            map.end()
        }
        HandsReq::WitnessShot { sha } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("op", "hands_witness_shot")?;
            map.serialize_entry("sha", sha)?;
            map.end()
        }
        _ => unreachable!(),
    }
}

impl Serialize for HandsReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Ping => serialize_unit_op("hands_ping", serializer),
            Self::Status => serialize_unit_op("hands_status", serializer),
            Self::TccCheck => serialize_unit_op("hands_tcc_check", serializer),
            Self::ShortcutList => serialize_unit_op("hands_shortcut_list", serializer),
            Self::ShortcutAllowlist => serialize_unit_op("hands_shortcut_allowlist", serializer),
            Self::AppAllowlist => serialize_unit_op("hands_app_allowlist", serializer),
            Self::LeaseList => serialize_unit_op("hands_lease_list", serializer),
            Self::PaneState => serialize_unit_op("hands_pane_state", serializer),
            Self::Capabilities { target } => {
                let len = 1 + usize::from(target.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_capabilities")?;
                if let Some(t) = target {
                    map.serialize_entry("target", t)?;
                }
                map.end()
            }
            Self::CalendarList { from, to, calendar } => {
                let len = 1
                    + usize::from(from.is_some())
                    + usize::from(to.is_some())
                    + usize::from(calendar.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_calendar_list")?;
                if let Some(f) = from {
                    map.serialize_entry("from", f)?;
                }
                if let Some(t) = to {
                    map.serialize_entry("to", t)?;
                }
                if let Some(c) = calendar {
                    map.serialize_entry("calendar", c)?;
                }
                map.end()
            }
            Self::CalendarGet { event_id, calendar } => {
                let len = 2 + usize::from(calendar.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_calendar_get")?;
                map.serialize_entry("event_id", event_id)?;
                if let Some(c) = calendar {
                    map.serialize_entry("calendar", c)?;
                }
                map.end()
            }
            Self::RemindersList {
                list,
                include_completed,
            } => {
                let len = 2 + usize::from(list.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_reminders_list")?;
                if let Some(l) = list {
                    map.serialize_entry("list", l)?;
                }
                map.serialize_entry("include_completed", include_completed)?;
                map.end()
            }
            Self::NotesSearch { query, limit } => {
                let len = 2 + usize::from(limit.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_notes_search")?;
                map.serialize_entry("query", query)?;
                if let Some(l) = limit {
                    map.serialize_entry("limit", l)?;
                }
                map.end()
            }
            Self::NotesRead { note_id } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "hands_notes_read")?;
                map.serialize_entry("note_id", note_id)?;
                map.end()
            }
            other => serialize_helper_req(other, serializer),
        }
    }
}

fn read_unique_map<'de, A: MapAccess<'de>>(
    mut map: A,
    tag_key: &'static str,
) -> Result<(String, JsonMap<String, Value>), A::Error> {
    let mut tag: Option<String> = None;
    let mut fields = JsonMap::new();
    while let Some(key) = map.next_key::<String>()? {
        if key == tag_key {
            if tag.is_some() {
                return Err(de::Error::duplicate_field(tag_key));
            }
            tag = Some(map.next_value::<String>()?);
        } else {
            if fields.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate field `{key}`")));
            }
            let val = map.next_value::<Value>()?;
            fields.insert(key, val);
        }
    }
    let tag = tag.ok_or_else(|| de::Error::missing_field(tag_key))?;
    Ok((tag, fields))
}

fn reject_extra<E: de::Error>(
    fields: &JsonMap<String, Value>,
    expected: &'static [&'static str],
) -> Result<(), E> {
    if let Some(extra) = fields.keys().next() {
        return Err(de::Error::unknown_field(extra, expected));
    }
    Ok(())
}

fn take_typed<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<T, E> {
    let val = fields
        .remove(key)
        .ok_or_else(|| de::Error::missing_field(key))?;
    serde_json::from_value(val).map_err(|e| de::Error::custom(format!("field `{key}`: {e}")))
}

fn take_opt_typed<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<T>, E> {
    match fields.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(val) => serde_json::from_value(val)
            .map(Some)
            .map_err(|e| de::Error::custom(format!("field `{key}`: {e}"))),
    }
}

fn take_opt_string<E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<String>, E> {
    match fields.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(de::Error::custom(format!(
            "invalid type for field `{key}`: expected string or null"
        ))),
    }
}

fn decode_bridge_write<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_bridge_stage" => {
            let op = take_typed(fields, "bridge_op")?;
            let args = take_typed(fields, "args")?;
            let source = take_opt_string(fields, "source")?;
            reject_extra(fields, &["op", "bridge_op", "args", "source"])?;
            Ok(HandsReq::BridgeStage { op, args, source })
        }
        "hands_bridge_execute" => {
            let effect_id = take_typed(fields, "effect_id")?;
            let op = take_typed(fields, "bridge_op")?;
            let args = take_typed(fields, "args")?;
            reject_extra(fields, &["op", "effect_id", "bridge_op", "args"])?;
            Ok(HandsReq::BridgeExecute {
                effect_id,
                op,
                args,
            })
        }
        "hands_bridge_reconcile" => {
            let effect_id = take_typed(fields, "effect_id")?;
            let applied = take_typed(fields, "applied")?;
            reject_extra(fields, &["op", "effect_id", "applied"])?;
            Ok(HandsReq::BridgeReconcile { effect_id, applied })
        }
        "hands_shortcut_allow" => {
            let name = take_typed(fields, "name")?;
            let content_sha256 = take_typed(fields, "content_sha256")?;
            reject_extra(fields, &["op", "name", "content_sha256"])?;
            Ok(HandsReq::ShortcutAllow {
                name,
                content_sha256,
            })
        }
        "hands_shortcut_revoke" => {
            let name = take_typed(fields, "name")?;
            reject_extra(fields, &["op", "name"])?;
            Ok(HandsReq::ShortcutRevoke { name })
        }
        "hands_verb" => {
            let target = take_opt_string(fields, "target")?;
            let snapshot_id = take_opt_string(fields, "snapshot_id")?;
            let verb = take_typed(fields, "verb")?;
            reject_extra(fields, &["op", "target", "snapshot_id", "verb"])?;
            Ok(HandsReq::Verb {
                target,
                snapshot_id,
                verb,
            })
        }
        "hands_app_allow" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            let team_id = take_typed(fields, "team_id")?;
            let electron = take_opt_typed(fields, "electron")?.unwrap_or(false);
            let allow_browser = take_opt_typed(fields, "allow_browser")?.unwrap_or(false);
            reject_extra(
                fields,
                &["op", "bundle_id", "team_id", "electron", "allow_browser"],
            )?;
            Ok(HandsReq::AppAllow {
                bundle_id,
                team_id,
                electron,
                allow_browser,
            })
        }
        "hands_app_revoke" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            reject_extra(fields, &["op", "bundle_id"])?;
            Ok(HandsReq::AppRevoke { bundle_id })
        }
        "hands_lease_request" => {
            let bundle_id = take_typed(fields, "bundle_id")?;
            let note = take_opt_string(fields, "note")?;
            reject_extra(fields, &["op", "bundle_id", "note"])?;
            Ok(HandsReq::LeaseRequest { bundle_id, note })
        }
        "hands_lease_revoke" => {
            let lease_id = take_opt_string(fields, "lease_id")?;
            reject_extra(fields, &["op", "lease_id"])?;
            Ok(HandsReq::LeaseRevoke { lease_id })
        }
        other => decode_pane_req(other, fields),
    }
}

fn decode_pane_req<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_kill_switch" => {
            let reason = take_opt_string(fields, "reason")?;
            reject_extra(fields, &["op", "reason"])?;
            Ok(HandsReq::KillSwitch { reason })
        }
        "hands_witness_shot" => {
            let sha = take_typed(fields, "sha")?;
            reject_extra(fields, &["op", "sha"])?;
            Ok(HandsReq::WitnessShot { sha })
        }
        other => Err(de::Error::unknown_variant(other, HANDS_ALL_OPS)),
    }
}

fn decode_bridge_req<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<HandsReq, E> {
    match op {
        "hands_next" => {
            let helper_version = take_opt_string(fields, "helper_version")?;
            let granted_apps = take_opt_typed(fields, "granted_apps")?.unwrap_or_default();
            let protocol_version = take_opt_typed(fields, "protocol_version")?;
            let kill_switch_ready = take_opt_typed(fields, "kill_switch_ready")?;
            let control_only = take_opt_typed(fields, "control_only")?.unwrap_or(false);
            reject_extra(
                fields,
                &[
                    "op",
                    "helper_version",
                    "granted_apps",
                    "protocol_version",
                    "kill_switch_ready",
                    "control_only",
                ],
            )?;
            Ok(HandsReq::HelperNext {
                helper_version,
                granted_apps,
                protocol_version,
                kill_switch_ready,
                control_only,
            })
        }
        "hands_done" => {
            let id = take_typed(fields, "id")?;
            let ok = take_typed(fields, "ok")?;
            let result = match fields.remove("result") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v),
            };
            let error = take_opt_string(fields, "error")?;
            reject_extra(fields, &["op", "id", "ok", "result", "error"])?;
            Ok(HandsReq::HelperDone {
                id,
                ok,
                result,
                error,
            })
        }
        "hands_calendar_list" => {
            let from = take_opt_string(fields, "from")?;
            let to = take_opt_string(fields, "to")?;
            let calendar = take_opt_string(fields, "calendar")?;
            reject_extra(fields, &["op", "from", "to", "calendar"])?;
            Ok(HandsReq::CalendarList { from, to, calendar })
        }
        "hands_calendar_get" => {
            let event_id = take_typed(fields, "event_id")?;
            let calendar = take_opt_string(fields, "calendar")?;
            reject_extra(fields, &["op", "event_id", "calendar"])?;
            Ok(HandsReq::CalendarGet { event_id, calendar })
        }
        "hands_reminders_list" => {
            let list = take_opt_string(fields, "list")?;
            let include_completed = take_opt_typed(fields, "include_completed")?.unwrap_or(false);
            reject_extra(fields, &["op", "list", "include_completed"])?;
            Ok(HandsReq::RemindersList {
                list,
                include_completed,
            })
        }
        "hands_notes_search" => {
            let query = take_typed(fields, "query")?;
            let limit = take_opt_typed(fields, "limit")?;
            reject_extra(fields, &["op", "query", "limit"])?;
            Ok(HandsReq::NotesSearch { query, limit })
        }
        "hands_notes_read" => {
            let note_id = take_typed(fields, "note_id")?;
            reject_extra(fields, &["op", "note_id"])?;
            Ok(HandsReq::NotesRead { note_id })
        }
        other => decode_bridge_write(other, fields),
    }
}

impl<'de> Deserialize<'de> for HandsReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsReqVisitor;

        impl<'de> Visitor<'de> for HandsReqVisitor {
            type Value = HandsReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "hands_ping" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::Ping)
                    }
                    "hands_status" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::Status)
                    }
                    "hands_tcc_check" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::TccCheck)
                    }
                    "hands_shortcut_list" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::ShortcutList)
                    }
                    "hands_shortcut_allowlist" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::ShortcutAllowlist)
                    }
                    "hands_app_allowlist" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::AppAllowlist)
                    }
                    "hands_lease_list" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::LeaseList)
                    }
                    "hands_pane_state" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(HandsReq::PaneState)
                    }
                    "hands_capabilities" => {
                        let target = take_opt_string(&mut fields, "target")?;
                        reject_extra(&fields, &["op", "target"])?;
                        Ok(HandsReq::Capabilities { target })
                    }
                    other => decode_bridge_req(other, &mut fields),
                }
            }
        }

        deserializer.deserialize_map(HandsReqVisitor)
    }
}

/// Reply enum for the hands domain with forward-compatible `Unknown` fallback (ADR 0004).
#[derive(Debug, Clone, PartialEq)]
pub enum HandsReply {
    Pong {
        protocol_version: u32,
    },
    Status {
        available: bool,
        helper_version: Option<String>,
        granted_apps: Vec<String>,
    },
    Capabilities {
        protocol_version: u32,
        ops: Vec<String>,
        target: Option<String>,
        supported: bool,
    },
    TccCheck {
        warning: bool,
        held: Vec<String>,
        grants: Value,
    },
    HelperJob {
        job: Option<Value>,
    },
    Ack,
    BridgeResult {
        op: String,
        data: Value,
    },
    BridgeStaged {
        card_id: String,
        effect_id: String,
        op: String,
        args_hash: String,
    },
    ShortcutAllowlist {
        entries: Vec<Value>,
    },
    VerbResult {
        verb: String,
        data: Value,
    },
    AppAllowlist {
        entries: Vec<Value>,
    },
    LeaseRequested {
        card_id: String,
        bundle_id: String,
        waiting: String,
    },
    LeaseList {
        leases: Vec<Value>,
    },
    PaneState {
        available: bool,
        kill_switch_ready: bool,
        hotkey: String,
        leases: Vec<Value>,
        ax_outline: Option<Value>,
        latest_witness: Option<Value>,
        log: Vec<Value>,
    },
    KillSwitch {
        leases_ended: u32,
        jobs_aborted: u32,
        cards_retired: u32,
    },
    WitnessShot {
        png_b64: String,
        content_type: String,
    },
    Unknown(UnknownVariant),
}

fn serialize_unknown_reply<S: Serializer>(
    u: &UnknownVariant,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if HANDS_REPLY_TYPES.contains(&u.kind.as_str()) {
        return Err(serde::ser::Error::custom(format!(
            "HandsReply::Unknown cannot serialize known reply type `{}`",
            u.kind
        )));
    }
    if let Value::Object(obj) = &u.raw {
        let len = obj.len() + usize::from(!obj.contains_key("type"));
        let mut map = serializer.serialize_map(Some(len))?;
        map.serialize_entry("type", &u.kind)?;
        for (k, v) in obj {
            if k != "type" {
                map.serialize_entry(k, v)?;
            }
        }
        map.end()
    } else {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("type", &u.kind)?;
        map.serialize_entry("raw", &u.raw)?;
        map.end()
    }
}

fn serialize_bridge_reply<S: Serializer>(
    reply: &HandsReply,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match reply {
        HandsReply::TccCheck {
            warning,
            held,
            grants,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("type", "hands_tcc_check")?;
            map.serialize_entry("warning", warning)?;
            map.serialize_entry("held", held)?;
            map.serialize_entry("grants", grants)?;
            map.end()
        }
        HandsReply::HelperJob { job } => {
            let len = 1 + usize::from(job.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("type", "hands_job")?;
            if let Some(j) = job {
                map.serialize_entry("job", j)?;
            }
            map.end()
        }
        HandsReply::Ack => {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_entry("type", "hands_ack")?;
            map.end()
        }
        HandsReply::BridgeResult { op, data } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("type", "hands_bridge_result")?;
            map.serialize_entry("op", op)?;
            map.serialize_entry("data", data)?;
            map.end()
        }
        HandsReply::BridgeStaged {
            card_id,
            effect_id,
            op,
            args_hash,
        } => {
            let mut map = serializer.serialize_map(Some(5))?;
            map.serialize_entry("type", "hands_bridge_staged")?;
            map.serialize_entry("card_id", card_id)?;
            map.serialize_entry("effect_id", effect_id)?;
            map.serialize_entry("op", op)?;
            map.serialize_entry("args_hash", args_hash)?;
            map.end()
        }
        HandsReply::ShortcutAllowlist { entries } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_shortcut_allowlist")?;
            map.serialize_entry("entries", entries)?;
            map.end()
        }
        HandsReply::VerbResult { verb, data } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("type", "hands_verb_result")?;
            map.serialize_entry("verb", verb)?;
            map.serialize_entry("data", data)?;
            map.end()
        }
        HandsReply::AppAllowlist { entries } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_app_allowlist")?;
            map.serialize_entry("entries", entries)?;
            map.end()
        }
        HandsReply::LeaseRequested {
            card_id,
            bundle_id,
            waiting,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("type", "hands_lease_requested")?;
            map.serialize_entry("card_id", card_id)?;
            map.serialize_entry("bundle_id", bundle_id)?;
            map.serialize_entry("waiting", waiting)?;
            map.end()
        }
        HandsReply::LeaseList { leases } => {
            let mut map = serializer.serialize_map(Some(2))?;
            map.serialize_entry("type", "hands_lease_list")?;
            map.serialize_entry("leases", leases)?;
            map.end()
        }
        other => serialize_pane_reply(other, serializer),
    }
}

fn serialize_pane_reply<S: Serializer>(
    reply: &HandsReply,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match reply {
        HandsReply::PaneState {
            available,
            kill_switch_ready,
            hotkey,
            leases,
            ax_outline,
            latest_witness,
            log,
        } => {
            let len = 6 + usize::from(ax_outline.is_some()) + usize::from(latest_witness.is_some());
            let mut map = serializer.serialize_map(Some(len))?;
            map.serialize_entry("type", "hands_pane_state")?;
            map.serialize_entry("available", available)?;
            map.serialize_entry("kill_switch_ready", kill_switch_ready)?;
            map.serialize_entry("hotkey", hotkey)?;
            map.serialize_entry("leases", leases)?;
            if let Some(ax) = ax_outline {
                map.serialize_entry("ax_outline", ax)?;
            }
            if let Some(w) = latest_witness {
                map.serialize_entry("latest_witness", w)?;
            }
            map.serialize_entry("log", log)?;
            map.end()
        }
        HandsReply::KillSwitch {
            leases_ended,
            jobs_aborted,
            cards_retired,
        } => {
            let mut map = serializer.serialize_map(Some(4))?;
            map.serialize_entry("type", "hands_kill_switch")?;
            map.serialize_entry("leases_ended", leases_ended)?;
            map.serialize_entry("jobs_aborted", jobs_aborted)?;
            map.serialize_entry("cards_retired", cards_retired)?;
            map.end()
        }
        HandsReply::WitnessShot {
            png_b64,
            content_type,
        } => {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("type", "hands_witness_shot")?;
            map.serialize_entry("png_b64", png_b64)?;
            map.serialize_entry("content_type", content_type)?;
            map.end()
        }
        HandsReply::Unknown(u) => serialize_unknown_reply(u, serializer),
        _ => unreachable!(),
    }
}

impl Serialize for HandsReply {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Pong { protocol_version } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("type", "hands_pong")?;
                map.serialize_entry("protocol_version", protocol_version)?;
                map.end()
            }
            Self::Status {
                available,
                helper_version,
                granted_apps,
            } => {
                let len = 3 + usize::from(helper_version.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("type", "hands_status")?;
                map.serialize_entry("available", available)?;
                if let Some(v) = helper_version {
                    map.serialize_entry("helper_version", v)?;
                }
                map.serialize_entry("granted_apps", granted_apps)?;
                map.end()
            }
            Self::Capabilities {
                protocol_version,
                ops,
                target,
                supported,
            } => {
                let len = 4 + usize::from(target.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("type", "hands_capabilities")?;
                map.serialize_entry("protocol_version", protocol_version)?;
                map.serialize_entry("ops", ops)?;
                if let Some(t) = target {
                    map.serialize_entry("target", t)?;
                }
                map.serialize_entry("supported", supported)?;
                map.end()
            }
            other => serialize_bridge_reply(other, serializer),
        }
    }
}

fn decode_pane_or_unknown_reply<E: de::Error>(
    kind: String,
    mut fields: JsonMap<String, Value>,
) -> Result<HandsReply, E> {
    match kind.as_str() {
        "hands_pane_state" => Ok(HandsReply::PaneState {
            available: take_typed(&mut fields, "available")?,
            kill_switch_ready: take_typed(&mut fields, "kill_switch_ready")?,
            hotkey: take_typed(&mut fields, "hotkey")?,
            leases: take_typed(&mut fields, "leases")?,
            ax_outline: match fields.remove("ax_outline") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v),
            },
            latest_witness: match fields.remove("latest_witness") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v),
            },
            log: take_typed(&mut fields, "log")?,
        }),
        "hands_kill_switch" => Ok(HandsReply::KillSwitch {
            leases_ended: take_typed(&mut fields, "leases_ended")?,
            jobs_aborted: take_typed(&mut fields, "jobs_aborted")?,
            cards_retired: take_typed(&mut fields, "cards_retired")?,
        }),
        "hands_witness_shot" => Ok(HandsReply::WitnessShot {
            png_b64: take_typed(&mut fields, "png_b64")?,
            content_type: take_typed(&mut fields, "content_type")?,
        }),
        _ => {
            let mut raw_obj = JsonMap::with_capacity(fields.len() + 1);
            raw_obj.insert("type".into(), Value::String(kind.clone()));
            raw_obj.extend(fields);
            Ok(HandsReply::Unknown(UnknownVariant {
                kind,
                raw: Value::Object(raw_obj),
            }))
        }
    }
}

impl<'de> Deserialize<'de> for HandsReply {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsReplyVisitor;

        impl<'de> Visitor<'de> for HandsReplyVisitor {
            type Value = HandsReply;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands reply JSON object with a `type` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (kind, mut fields) = read_unique_map(map, "type")?;
                match kind.as_str() {
                    "hands_pong" => Ok(HandsReply::Pong {
                        protocol_version: take_typed(&mut fields, "protocol_version")?,
                    }),
                    "hands_status" => Ok(HandsReply::Status {
                        available: take_typed(&mut fields, "available")?,
                        helper_version: take_opt_string(&mut fields, "helper_version")?,
                        granted_apps: take_typed(&mut fields, "granted_apps")?,
                    }),
                    "hands_capabilities" => Ok(HandsReply::Capabilities {
                        protocol_version: take_typed(&mut fields, "protocol_version")?,
                        ops: take_typed(&mut fields, "ops")?,
                        target: take_opt_string(&mut fields, "target")?,
                        supported: take_typed(&mut fields, "supported")?,
                    }),
                    "hands_tcc_check" => Ok(HandsReply::TccCheck {
                        warning: take_typed(&mut fields, "warning")?,
                        held: take_typed(&mut fields, "held")?,
                        grants: take_typed(&mut fields, "grants")?,
                    }),
                    "hands_job" => Ok(HandsReply::HelperJob {
                        job: match fields.remove("job") {
                            None | Some(Value::Null) => None,
                            Some(v) => Some(v),
                        },
                    }),
                    "hands_ack" => Ok(HandsReply::Ack),
                    "hands_bridge_result" => Ok(HandsReply::BridgeResult {
                        op: take_typed(&mut fields, "op")?,
                        data: take_typed(&mut fields, "data")?,
                    }),
                    "hands_bridge_staged" => Ok(HandsReply::BridgeStaged {
                        card_id: take_typed(&mut fields, "card_id")?,
                        effect_id: take_typed(&mut fields, "effect_id")?,
                        op: take_typed(&mut fields, "op")?,
                        args_hash: take_typed(&mut fields, "args_hash")?,
                    }),
                    "hands_shortcut_allowlist" => Ok(HandsReply::ShortcutAllowlist {
                        entries: take_typed(&mut fields, "entries")?,
                    }),
                    "hands_verb_result" => Ok(HandsReply::VerbResult {
                        verb: take_typed(&mut fields, "verb")?,
                        data: take_typed(&mut fields, "data")?,
                    }),
                    "hands_app_allowlist" => Ok(HandsReply::AppAllowlist {
                        entries: take_typed(&mut fields, "entries")?,
                    }),
                    "hands_lease_requested" => Ok(HandsReply::LeaseRequested {
                        card_id: take_typed(&mut fields, "card_id")?,
                        bundle_id: take_typed(&mut fields, "bundle_id")?,
                        waiting: take_typed(&mut fields, "waiting")?,
                    }),
                    "hands_lease_list" => Ok(HandsReply::LeaseList {
                        leases: take_typed(&mut fields, "leases")?,
                    }),
                    _ => decode_pane_or_unknown_reply(kind, fields),
                }
            }
        }

        deserializer.deserialize_map(HandsReplyVisitor)
    }
}

/// Domain-scoped refusal codes for hands operations with forward-compatible `Unknown` decoding
/// (ADR 0004).
#[derive(Debug, Clone, PartialEq)]
pub enum HandsRefusalCode {
    HelperOffline,
    LocalOnly,
    PermissionDenied,
    AppNotAllowed,
    UnsupportedOp,
    ReachDenied,
    ShortcutRevoked,
    EffectBlocked,
    PeerUntrusted,
    AppDenied,
    Handoff,
    Unknown { kind: String, raw: Value },
}

impl HandsRefusalCode {
    pub const KNOWN_CODES: &[&str] = &[
        "hands_helper_offline",
        "hands_local_only",
        "hands_permission_denied",
        "hands_app_not_allowed",
        "hands_unsupported_op",
        "hands_reach_denied",
        "hands_shortcut_revoked",
        "hands_effect_blocked",
        "hands_peer_untrusted",
        "hands_app_denied",
        "hands_handoff",
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Self::HelperOffline => "hands_helper_offline",
            Self::LocalOnly => "hands_local_only",
            Self::PermissionDenied => "hands_permission_denied",
            Self::AppNotAllowed => "hands_app_not_allowed",
            Self::UnsupportedOp => "hands_unsupported_op",
            Self::ReachDenied => "hands_reach_denied",
            Self::ShortcutRevoked => "hands_shortcut_revoked",
            Self::EffectBlocked => "hands_effect_blocked",
            Self::PeerUntrusted => "hands_peer_untrusted",
            Self::AppDenied => "hands_app_denied",
            Self::Handoff => "hands_handoff",
            Self::Unknown { kind, .. } => kind.as_str(),
        }
    }

    /// Format a refusal message with an exact `<code>: ` prefix (idempotent if already prefixed).
    pub fn format(&self, message: &str) -> String {
        let prefix = format!("{}: ", self.as_str());
        if message.starts_with(&prefix) {
            message.to_string()
        } else {
            format!("{prefix}{message}")
        }
    }

    /// Parse an exact leading known `<code>: ` prefix. Never scrapes English prose.
    pub fn parse(err: &str) -> Option<Self> {
        let candidates = [
            ("hands_helper_offline", Self::HelperOffline),
            ("hands_local_only", Self::LocalOnly),
            ("hands_permission_denied", Self::PermissionDenied),
            ("hands_app_not_allowed", Self::AppNotAllowed),
            ("hands_unsupported_op", Self::UnsupportedOp),
            ("hands_reach_denied", Self::ReachDenied),
            ("hands_shortcut_revoked", Self::ShortcutRevoked),
            ("hands_effect_blocked", Self::EffectBlocked),
            ("hands_peer_untrusted", Self::PeerUntrusted),
            ("hands_app_denied", Self::AppDenied),
            ("hands_handoff", Self::Handoff),
        ];
        for (prefix, code) in candidates {
            if err.starts_with(prefix) && err[prefix.len()..].starts_with(": ") {
                return Some(code);
            }
        }
        None
    }

    fn from_known_str(s: &str) -> Option<Self> {
        match s {
            "hands_helper_offline" => Some(Self::HelperOffline),
            "hands_local_only" => Some(Self::LocalOnly),
            "hands_permission_denied" => Some(Self::PermissionDenied),
            "hands_app_not_allowed" => Some(Self::AppNotAllowed),
            "hands_unsupported_op" => Some(Self::UnsupportedOp),
            "hands_reach_denied" => Some(Self::ReachDenied),
            "hands_shortcut_revoked" => Some(Self::ShortcutRevoked),
            "hands_effect_blocked" => Some(Self::EffectBlocked),
            "hands_peer_untrusted" => Some(Self::PeerUntrusted),
            "hands_app_denied" => Some(Self::AppDenied),
            "hands_handoff" => Some(Self::Handoff),
            _ => None,
        }
    }
}

impl Serialize for HandsRefusalCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Unknown { raw, .. } => raw.serialize(serializer),
            known => serializer.serialize_str(known.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for HandsRefusalCode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsRefusalCodeVisitor;

        impl<'de> Visitor<'de> for HandsRefusalCodeVisitor {
            type Value = HandsRefusalCode;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands refusal code string or JSON object")
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<Self::Value, E> {
                if let Some(known) = HandsRefusalCode::from_known_str(s) {
                    return Ok(known);
                }
                Ok(HandsRefusalCode::Unknown {
                    kind: s.to_string(),
                    raw: Value::String(s.to_string()),
                })
            }

            fn visit_string<E: de::Error>(self, s: String) -> Result<Self::Value, E> {
                if let Some(known) = HandsRefusalCode::from_known_str(&s) {
                    return Ok(known);
                }
                Ok(HandsRefusalCode::Unknown {
                    kind: s.clone(),
                    raw: Value::String(s),
                })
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
                Ok(HandsRefusalCode::Unknown {
                    kind,
                    raw: Value::Object(fields),
                })
            }
        }

        deserializer.deserialize_any(HandsRefusalCodeVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::{HandVerb, HandsRefusalCode, HandsReply, HandsReq};
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde::Serialize;
    use serde_json::Value;
    use std::borrow::Cow;

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "op", deny_unknown_fields)]
    #[allow(dead_code)]
    pub(super) enum HandsReqMirror {
        #[serde(rename = "hands_ping")]
        Ping,
        #[serde(rename = "hands_status")]
        Status,
        #[serde(rename = "hands_capabilities")]
        Capabilities {
            #[serde(skip_serializing_if = "Option::is_none")]
            target: Option<String>,
        },
        #[serde(rename = "hands_tcc_check")]
        TccCheck,
        #[serde(rename = "hands_next")]
        HelperNext {
            #[serde(skip_serializing_if = "Option::is_none")]
            helper_version: Option<String>,
            granted_apps: Vec<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            protocol_version: Option<u32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            kill_switch_ready: Option<bool>,
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            control_only: bool,
        },
        #[serde(rename = "hands_done")]
        HelperDone {
            id: u64,
            ok: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            result: Option<Value>,
            #[serde(skip_serializing_if = "Option::is_none")]
            error: Option<String>,
        },
        #[serde(rename = "hands_calendar_list")]
        CalendarList {
            #[serde(skip_serializing_if = "Option::is_none")]
            from: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            to: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            calendar: Option<String>,
        },
        #[serde(rename = "hands_calendar_get")]
        CalendarGet {
            event_id: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            calendar: Option<String>,
        },
        #[serde(rename = "hands_reminders_list")]
        RemindersList {
            #[serde(skip_serializing_if = "Option::is_none")]
            list: Option<String>,
            include_completed: bool,
        },
        #[serde(rename = "hands_notes_search")]
        NotesSearch {
            query: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            limit: Option<u32>,
        },
        #[serde(rename = "hands_notes_read")]
        NotesRead { note_id: String },
        #[serde(rename = "hands_shortcut_list")]
        ShortcutList,
        #[serde(rename = "hands_bridge_stage")]
        BridgeStage {
            bridge_op: String,
            args: Value,
            #[serde(skip_serializing_if = "Option::is_none")]
            source: Option<String>,
        },
        #[serde(rename = "hands_bridge_execute")]
        BridgeExecute {
            effect_id: String,
            bridge_op: String,
            args: Value,
        },
        #[serde(rename = "hands_bridge_reconcile")]
        BridgeReconcile { effect_id: String, applied: bool },
        #[serde(rename = "hands_shortcut_allow")]
        ShortcutAllow {
            name: String,
            content_sha256: String,
        },
        #[serde(rename = "hands_shortcut_revoke")]
        ShortcutRevoke { name: String },
        #[serde(rename = "hands_shortcut_allowlist")]
        ShortcutAllowlist,
        #[serde(rename = "hands_verb")]
        Verb {
            #[serde(skip_serializing_if = "Option::is_none")]
            target: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            snapshot_id: Option<String>,
            verb: HandVerb,
        },
        #[serde(rename = "hands_app_allow")]
        AppAllow {
            bundle_id: String,
            team_id: String,
            electron: bool,
            allow_browser: bool,
        },
        #[serde(rename = "hands_app_revoke")]
        AppRevoke { bundle_id: String },
        #[serde(rename = "hands_app_allowlist")]
        AppAllowlist,
        #[serde(rename = "hands_lease_request")]
        LeaseRequest {
            bundle_id: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            note: Option<String>,
        },
        #[serde(rename = "hands_lease_list")]
        LeaseList,
        #[serde(rename = "hands_lease_revoke")]
        LeaseRevoke {
            #[serde(skip_serializing_if = "Option::is_none")]
            lease_id: Option<String>,
        },
        #[serde(rename = "hands_pane_state")]
        PaneState,
        #[serde(rename = "hands_kill_switch")]
        KillSwitch {
            #[serde(skip_serializing_if = "Option::is_none")]
            reason: Option<String>,
        },
        #[serde(rename = "hands_witness_shot")]
        WitnessShot { sha: String },
    }

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "type")]
    #[allow(dead_code)]
    pub(super) enum HandsReplyMirror {
        #[serde(rename = "hands_pong")]
        Pong { protocol_version: u32 },
        #[serde(rename = "hands_status")]
        Status {
            available: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            helper_version: Option<String>,
            granted_apps: Vec<String>,
        },
        #[serde(rename = "hands_capabilities")]
        Capabilities {
            protocol_version: u32,
            ops: Vec<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            target: Option<String>,
            supported: bool,
        },
        #[serde(rename = "hands_tcc_check")]
        TccCheck {
            warning: bool,
            held: Vec<String>,
            grants: Value,
        },
        #[serde(rename = "hands_job")]
        HelperJob {
            #[serde(skip_serializing_if = "Option::is_none")]
            job: Option<Value>,
        },
        #[serde(rename = "hands_ack")]
        Ack,
        #[serde(rename = "hands_bridge_result")]
        BridgeResult { op: String, data: Value },
        #[serde(rename = "hands_bridge_staged")]
        BridgeStaged {
            card_id: String,
            effect_id: String,
            op: String,
            args_hash: String,
        },
        #[serde(rename = "hands_shortcut_allowlist")]
        ShortcutAllowlist { entries: Vec<Value> },
        #[serde(rename = "hands_verb_result")]
        VerbResult { verb: String, data: Value },
        #[serde(rename = "hands_app_allowlist")]
        AppAllowlist { entries: Vec<Value> },
        #[serde(rename = "hands_lease_requested")]
        LeaseRequested {
            card_id: String,
            bundle_id: String,
            waiting: String,
        },
        #[serde(rename = "hands_lease_list")]
        LeaseList { leases: Vec<Value> },
        #[serde(rename = "hands_pane_state")]
        PaneState {
            available: bool,
            kill_switch_ready: bool,
            hotkey: String,
            leases: Vec<Value>,
            #[serde(skip_serializing_if = "Option::is_none")]
            ax_outline: Option<Value>,
            #[serde(skip_serializing_if = "Option::is_none")]
            latest_witness: Option<Value>,
            log: Vec<Value>,
        },
        #[serde(rename = "hands_kill_switch")]
        KillSwitch {
            leases_ended: u32,
            jobs_aborted: u32,
            cards_retired: u32,
        },
        #[serde(rename = "hands_witness_shot")]
        WitnessShot {
            png_b64: String,
            content_type: String,
        },
    }

    #[derive(Serialize, JsonSchema)]
    #[allow(dead_code)]
    pub(super) enum HandsRefusalCodeMirror {
        #[serde(rename = "hands_helper_offline")]
        HelperOffline,
        #[serde(rename = "hands_local_only")]
        LocalOnly,
        #[serde(rename = "hands_permission_denied")]
        PermissionDenied,
        #[serde(rename = "hands_app_not_allowed")]
        AppNotAllowed,
        #[serde(rename = "hands_unsupported_op")]
        UnsupportedOp,
        #[serde(rename = "hands_reach_denied")]
        ReachDenied,
        #[serde(rename = "hands_shortcut_revoked")]
        ShortcutRevoked,
        #[serde(rename = "hands_effect_blocked")]
        EffectBlocked,
        #[serde(rename = "hands_peer_untrusted")]
        PeerUntrusted,
        #[serde(rename = "hands_app_denied")]
        AppDenied,
        #[serde(rename = "hands_handoff")]
        Handoff,
    }

    impl JsonSchema for HandsReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("HandsReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            HandsReqMirror::json_schema(generator)
        }
    }

    impl JsonSchema for HandsReply {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("HandsReply")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            HandsReplyMirror::json_schema(generator)
        }
    }

    impl JsonSchema for HandsRefusalCode {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("HandsRefusalCode")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            HandsRefusalCodeMirror::json_schema(generator)
        }
    }
}

#[cfg(feature = "schema")]
#[cfg(test)]
#[path = "hands_schema_tests.rs"]
mod hands_schema_tests;
