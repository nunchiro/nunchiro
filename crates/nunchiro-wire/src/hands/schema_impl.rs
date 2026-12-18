use super::{HandVerb, HandsRefusalCode, HandsReply, HandsReq, MacAppChange};
use nunchiro_vocab::{FillKind, VaultItem, VerifiedPlace};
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
    #[serde(rename = "hands_guide_hidden")]
    GuideHidden { guide_id: u64 },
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
    #[serde(rename = "hands_batch")]
    Batch {
        bundle_id: String,
        snapshot_id: String,
        #[schemars(length(min = 1, max = 5))]
        steps: Vec<super::BatchStep>,
        #[schemars(range(min = 1, max = 5))]
        max_steps: Option<u8>,
        session_id: Option<String>,
    },
    #[serde(rename = "hands_step_preview")]
    StepPreview { card_id: String, show: bool },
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
        #[serde(skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
    },
    #[serde(rename = "hands_lease_done")]
    LeaseDone { bundle_id: String },
    #[serde(rename = "hands_lease_allow")]
    LeaseAllow { card_id: String, read_text: bool },
    #[serde(rename = "hands_step_allow")]
    StepAllow { card_id: String, remember: bool },
    #[serde(rename = "hands_mac_apps")]
    MacApps,
    #[serde(rename = "hands_mac_app_change")]
    MacAppChange { change: MacAppChange },
    #[serde(rename = "hands_mac_app_icon")]
    MacAppIcon { bundle_id: String },
    #[serde(rename = "hands_running_apps")]
    RunningApps,
    #[serde(rename = "hands_card_wait")]
    CardWait {
        card_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        wait_ms: Option<u64>,
        left_ms: u64,
    },
    #[serde(rename = "hands_pane_state")]
    PaneState,
    #[serde(rename = "hands_kill_switch")]
    KillSwitch {
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    #[serde(rename = "hands_resume")]
    Resume,
    #[serde(rename = "hands_takeover")]
    Takeover {
        session_id: String,
        bundle_id: String,
    },
    #[serde(rename = "hands_hand_back")]
    HandBack {
        session_id: String,
        bundle_id: String,
    },
    #[serde(rename = "hands_handoff_request")]
    HandoffRequest {
        bundle_id: String,
        reason: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    #[serde(rename = "hands_sign_in_place")]
    SignInPlace {
        session_id: String,
        bundle_id: String,
    },
    #[serde(rename = "hands_clear_sign_in_lock")]
    ClearSignInLock { bundle_id: String },
    #[serde(rename = "hands_fill_request")]
    FillRequest {
        bundle_id: String,
        snapshot_id: String,
        index: u32,
        kind: FillKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    #[serde(rename = "hands_fill_allow")]
    FillAllow { card_id: String, item: String },
    #[serde(rename = "hands_secret_sheet")]
    SecretSheet {
        session_id: String,
        bundle_id: String,
    },
    #[serde(rename = "hands_secret_sheet_state")]
    SecretSheetState { sheet: String },
    #[serde(rename = "hands_code_panel")]
    CodePanel {
        session_id: String,
        bundle_id: String,
        item: String,
    },
    #[serde(rename = "hands_vault_list")]
    VaultList {
        #[serde(skip_serializing_if = "Option::is_none")]
        card_id: Option<String>,
    },
    #[serde(rename = "hands_vault_remove")]
    VaultRemove { id: String },
    #[serde(rename = "hands_vault_wipe")]
    VaultWipe,
    #[serde(rename = "hands_owner_stop")]
    OwnerStop { caller_key: String },
    #[serde(rename = "hands_witness_shot")]
    WitnessShot { sha: String },
    #[serde(rename = "hands_witness_pick")]
    WitnessPick {
        bundle_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window_id: Option<u32>,
    },
    #[serde(rename = "hands_live_stream_start")]
    LiveStreamStart {
        bundle_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        window_id: Option<u32>,
    },
    #[serde(rename = "hands_live_stream_stop")]
    LiveStreamStop {
        #[serde(skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
    },
    #[serde(rename = "hands_live_frame")]
    LiveFrame {
        #[serde(skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
    },
    #[serde(rename = "hands_live_frame_push")]
    LiveFramePush {
        bundle_id: String,
        window_title: String,
        content_type: String,
        frame_b64: String,
        sha256: String,
        width: u32,
        height: u32,
        seq: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stopped: bool,
    },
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
    #[serde(rename = "hands_batch")]
    Batch {
        steps: Vec<super::BatchStatus>,
        stop_reason: Option<String>,
        snapshot: Option<Value>,
    },
    #[serde(rename = "hands_verb_result")]
    VerbResult { verb: String, data: Value },
    #[serde(rename = "hands_app_allowlist")]
    AppAllowlist { entries: Vec<Value> },
    #[serde(rename = "hands_mac_apps")]
    MacApps { data: Value },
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
        #[serde(default)]
        stopped: bool,
        hotkey: String,
        leases: Vec<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ax_outline: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        latest_witness: Option<Value>,
        log: Vec<Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        takeovers: Vec<Value>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sign_in_locks: Vec<Value>,
    },
    #[serde(rename = "hands_sign_in_place")]
    SignInPlace {
        place: VerifiedPlace,
        moved: bool,
        in_control: bool,
    },
    #[serde(rename = "hands_vault_list")]
    VaultList { items: Vec<VaultItem> },
    #[serde(rename = "hands_secret_sheet")]
    SecretSheet {
        sheet: String,
        state: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        item: Option<VaultItem>,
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
    #[serde(rename = "hands_witness_pick")]
    WitnessPick {
        bundle_id: String,
        window_title: String,
        png_sha256: String,
        png_b64: String,
        content_type: String,
        width: u32,
        height: u32,
    },
    #[serde(rename = "hands_live_stream_status")]
    LiveStreamStatus {
        active: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        window_title: Option<String>,
        fps: f64,
    },
    #[serde(rename = "hands_live_frame")]
    LiveFrame {
        active: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        bundle_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        window_title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        content_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        frame_b64: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
        width: u32,
        height: u32,
        seq: u64,
        ts_ms: u64,
        fps: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        cursor: Option<Value>,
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
    #[serde(rename = "hands_vault_locked")]
    VaultLocked,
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
