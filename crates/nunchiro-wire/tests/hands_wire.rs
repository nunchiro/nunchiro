//! Hands domain wire tests and deterministic TypeScript / JSON Schema freshness checks
//! (ADR 0002, ADR 0004).
use nunchiro_vocab::{
    AccessRow, AgentAccess, BrowserAccess, HUMAN_ONLY, HandsAccess, HomeLockedAccess, LockKind,
    OwnerAccess, PeerAccess, RouteKind, TokenAccess,
};
use nunchiro_wire::{
    HANDS_ALL_OPS, HANDS_PROTOCOL_VERSION, HandVerb, HandsRefusalCode, HandsReply, HandsReq,
    UnknownVariant, WireEnvelope, WireResponse,
};
use serde_json::{Value, json};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn render_hands_ts() -> String {
    let ops_union = HANDS_ALL_OPS
        .iter()
        .map(|op| format!("'{op}'"))
        .collect::<Vec<_>>()
        .join(" | ");
    let ops_array = HANDS_ALL_OPS
        .iter()
        .map(|op| format!("  '{op}',"))
        .collect::<Vec<_>>()
        .join("\n");
    let refusal_union = HandsRefusalCode::KNOWN_CODES
        .iter()
        .map(|code| format!("  | '{code}'"))
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        r#"// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/hands.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire hands_ts_is_current

export const HANDS_PROTOCOL_VERSION = {HANDS_PROTOCOL_VERSION} as const;

export const HANDS_OPS = [
{ops_array}
] as const;

export type HandsOp = {ops_union};

export type HandVerb =
  | {{ readonly verb: 'apps' }}
  | {{ readonly verb: 'windows'; readonly app: string }}
  | {{ readonly verb: 'snapshot'; readonly window: string; readonly tree?: boolean }}
  | {{ readonly verb: 'highlight'; readonly index: number; readonly cue: 'look' | 'click_here' | 'type_here' }}
  | {{ readonly verb: 'press'; readonly index: number }}
  | {{ readonly verb: 'set_value'; readonly index: number; readonly text: string }}
  | {{ readonly verb: 'select'; readonly index: number; readonly option: string }}
  | {{ readonly verb: 'menu'; readonly path: readonly string[] }}
  | {{ readonly verb: 'scroll'; readonly down: boolean }}
  | {{ readonly verb: 'screenshot'; readonly window: string }}
  | {{ readonly verb: 'handoff'; readonly reason: string }};

export type HandsProfile = 'careful' | 'smooth' | 'trusted_app';

export type MacAppChange =
  | {{ readonly kind: 'profile'; readonly bundle_id: string; readonly profile: HandsProfile }}
  | {{ readonly kind: 'read_text'; readonly bundle_id: string; readonly on: boolean }}
  | {{
      readonly kind: 'bot';
      readonly bundle_id: string;
      readonly bot: string;
      readonly start: 'auto' | 'ask' | 'remove';
    }}
  | {{ readonly kind: 'forget'; readonly rule_id: string }}
  | {{ readonly kind: 'add'; readonly bundle_id: string }}
  | {{ readonly kind: 'confirm'; readonly seen?: string | null }};

export type HandsReq =
  | {{ readonly op: 'hands_ping' }}
  | {{ readonly op: 'hands_status' }}
  | {{ readonly op: 'hands_capabilities'; readonly target?: string | null }}
  | {{ readonly op: 'hands_tcc_check' }}
  | {{
      readonly op: 'hands_next';
      readonly helper_version?: string | null;
      readonly granted_apps: readonly string[];
      readonly protocol_version?: number | null;
      readonly kill_switch_ready?: boolean | null;
      readonly control_only?: boolean;
    }}
  | {{ readonly op: 'hands_guide_hidden'; readonly guide_id: number }}
  | {{
      readonly op: 'hands_done';
      readonly id: number;
      readonly ok: boolean;
      readonly result?: unknown;
      readonly error?: string | null;
    }}
  | {{
      readonly op: 'hands_calendar_list';
      readonly from?: string | null;
      readonly to?: string | null;
      readonly calendar?: string | null;
    }}
  | {{
      readonly op: 'hands_calendar_get';
      readonly event_id: string;
      readonly calendar?: string | null;
    }}
  | {{
      readonly op: 'hands_reminders_list';
      readonly list?: string | null;
      readonly include_completed: boolean;
    }}
  | {{
      readonly op: 'hands_notes_search';
      readonly query: string;
      readonly limit?: number | null;
    }}
  | {{ readonly op: 'hands_notes_read'; readonly note_id: string }}
  | {{ readonly op: 'hands_shortcut_list' }}
  | {{
      readonly op: 'hands_bridge_stage';
      readonly bridge_op: string;
      readonly args: unknown;
      readonly source?: string | null;
    }}
  | {{
      readonly op: 'hands_bridge_execute';
      readonly effect_id: string;
      readonly bridge_op: string;
      readonly args: unknown;
    }}
  | {{
      readonly op: 'hands_bridge_reconcile';
      readonly effect_id: string;
      readonly applied: boolean;
    }}
  | {{
      readonly op: 'hands_shortcut_allow';
      readonly name: string;
      readonly content_sha256: string;
    }}
  | {{ readonly op: 'hands_shortcut_revoke'; readonly name: string }}
  | {{ readonly op: 'hands_shortcut_allowlist' }}
  | {{ readonly op: 'hands_step_preview'; readonly card_id: string; readonly show: boolean }}
  | {{ readonly op: 'hands_batch'; readonly bundle_id: string; readonly snapshot_id: string; readonly steps: readonly Extract<HandVerb, {{ verb: 'press' | 'set_value' | 'select' }}>[]; readonly max_steps?: number; readonly session_id?: string }}
  | {{
      readonly op: 'hands_verb';
      readonly target?: string | null;
      readonly snapshot_id?: string | null;
      readonly verb: HandVerb;
    }}
  | {{
      readonly op: 'hands_app_allow';
      readonly bundle_id: string;
      readonly team_id: string;
      readonly electron: boolean;
      readonly allow_browser: boolean;
    }}
  | {{ readonly op: 'hands_app_revoke'; readonly bundle_id: string }}
  | {{ readonly op: 'hands_app_allowlist' }}
  | {{
      readonly op: 'hands_lease_request';
      readonly bundle_id: string;
      readonly note?: string | null;
    }}
  | {{ readonly op: 'hands_lease_list' }}
  | {{
      readonly op: 'hands_lease_revoke';
      readonly lease_id?: string | null;
      readonly session_id?: string | null;
      readonly bundle_id?: string | null;
    }}
  | {{ readonly op: 'hands_lease_done'; readonly bundle_id: string }}
  | {{
      readonly op: 'hands_lease_allow';
      readonly card_id: string;
      readonly read_text: boolean;
    }}
  | {{
      readonly op: 'hands_step_allow';
      readonly card_id: string;
      readonly remember: boolean;
    }}
  | {{ readonly op: 'hands_mac_apps' }}
  | {{ readonly op: 'hands_mac_app_change'; readonly change: MacAppChange }}
  | {{ readonly op: 'hands_mac_app_icon'; readonly bundle_id: string }}
  | {{ readonly op: 'hands_running_apps' }}
  | {{
      readonly op: 'hands_card_wait';
      readonly card_id: string;
      readonly wait_ms?: number | null;
      readonly left_ms: number;
    }}
  | {{ readonly op: 'hands_pane_state' }}
  | {{
      readonly op: 'hands_kill_switch';
      readonly reason?: string | null;
    }}
  | {{ readonly op: 'hands_resume' }}
  | {{
      readonly op: 'hands_takeover';
      readonly session_id: string;
      readonly bundle_id: string;
    }}
  | {{
      readonly op: 'hands_hand_back';
      readonly session_id: string;
      readonly bundle_id: string;
    }}
  | {{
      readonly op: 'hands_handoff_request';
      readonly bundle_id: string;
      readonly reason: string;
      readonly note?: string | null;
    }}
  | {{
      readonly op: 'hands_sign_in_place';
      readonly session_id: string;
      readonly bundle_id: string;
    }}
  | {{ readonly op: 'hands_clear_sign_in_lock'; readonly bundle_id: string }}
  | {{
      readonly op: 'hands_fill_request';
      readonly bundle_id: string;
      readonly snapshot_id: string;
      readonly index: number;
      readonly kind: FillKind;
      readonly note?: string | null;
    }}
  | {{
      readonly op: 'hands_fill_allow';
      readonly card_id: string;
      readonly item: string;
    }}
  | {{
      readonly op: 'hands_secret_sheet';
      readonly session_id: string;
      readonly bundle_id: string;
    }}
  | {{ readonly op: 'hands_secret_sheet_state'; readonly sheet: string }}
  | {{
      readonly op: 'hands_code_panel';
      readonly session_id: string;
      readonly bundle_id: string;
      readonly item: string;
    }}
  | {{ readonly op: 'hands_vault_list'; readonly card_id?: string | null }}
  | {{ readonly op: 'hands_vault_remove'; readonly id: string }}
  | {{ readonly op: 'hands_vault_wipe' }}
  | {{ readonly op: 'hands_owner_stop'; readonly caller_key: string }}
  | {{
      readonly op: 'hands_witness_shot';
      readonly sha: string;
    }}
  | {{
      readonly op: 'hands_witness_pick';
      readonly bundle_id: string;
      readonly window_id?: number | null;
    }}
  | {{
      readonly op: 'hands_live_stream_start';
      readonly bundle_id: string;
      readonly window_id?: number | null;
    }}
  | {{
      readonly op: 'hands_live_stream_stop';
      readonly bundle_id?: string | null;
    }}
  | {{
      readonly op: 'hands_live_frame';
      readonly bundle_id?: string | null;
    }}
  | {{
      readonly op: 'hands_live_frame_push';
      readonly bundle_id: string;
      readonly window_title: string;
      readonly content_type: string;
      readonly frame_b64: string;
      readonly sha256: string;
      readonly width: number;
      readonly height: number;
      readonly seq: number;
      readonly stopped?: boolean;
    }};

export interface SitePlace {{
  readonly origin: string;
  readonly before?: string;
  readonly domain: string;
  readonly after?: string;
  readonly idn?: boolean;
}}

export interface VerifiedPlace {{
  readonly app_name: string;
  readonly bundle_id: string;
  readonly team_id: string;
  readonly signer?: string;
  readonly web?: {{
    readonly state: 'ok' | 'http' | 'frame_origin_mismatch' | 'unread';
    readonly site?: SitePlace;
    readonly outer?: SitePlace;
  }};
}}

export type FillKind = 'password' | 'code';

/** A saved sign-in by name. Its password and the key of its codes never leave the helper. */
export interface VaultItem {{
  readonly id: string;
  readonly label: string;
  readonly app_bundle_id: string;
  readonly team_id: string;
  readonly origin?: string;
  readonly has_password: boolean;
  readonly has_totp: boolean;
  readonly once?: boolean;
  readonly created_at_ms: number;
  readonly used_at_ms?: number;
}}

export type KnownHandsReplyType =
  | 'hands_pong'
  | 'hands_status'
  | 'hands_capabilities'
  | 'hands_tcc_check'
  | 'hands_job'
  | 'hands_ack'
  | 'hands_bridge_result'
  | 'hands_bridge_staged'
  | 'hands_shortcut_allowlist'
  | 'hands_batch'
  | 'hands_verb_result'
  | 'hands_app_allowlist'
  | 'hands_mac_apps'
  | 'hands_lease_requested'
  | 'hands_lease_list'
  | 'hands_pane_state'
  | 'hands_sign_in_place'
  | 'hands_vault_list'
  | 'hands_secret_sheet'
  | 'hands_kill_switch'
  | 'hands_witness_shot'
  | 'hands_witness_pick'
  | 'hands_live_stream_status'
  | 'hands_live_frame';

export type KnownHandsReply =
  | {{
      readonly type: 'hands_pong';
      readonly protocol_version: number;
    }}
  | {{
      readonly type: 'hands_status';
      readonly available: boolean;
      readonly helper_version?: string | null;
      readonly granted_apps: readonly string[];
    }}
  | {{
      readonly type: 'hands_capabilities';
      readonly protocol_version: number;
      readonly ops: readonly string[];
      readonly target?: string | null;
      readonly supported: boolean;
    }}
  | {{
      readonly type: 'hands_tcc_check';
      readonly warning: boolean;
      readonly held: readonly string[];
      readonly grants: Record<string, unknown>;
    }}
  | {{
      readonly type: 'hands_job';
      readonly job?: unknown;
    }}
  | {{ readonly type: 'hands_ack' }}
  | {{
      readonly type: 'hands_bridge_result';
      readonly op: string;
      readonly data: unknown;
    }}
  | {{
      readonly type: 'hands_bridge_staged';
      readonly card_id: string;
      readonly effect_id: string;
      readonly op: string;
      readonly args_hash: string;
    }}
  | {{
      readonly type: 'hands_shortcut_allowlist';
      readonly entries: readonly unknown[];
    }}
  | {{ readonly type: 'hands_batch'; readonly steps: readonly ('executed' | 'stopped' | 'not_run' | 'may_have_run')[]; readonly stop_reason: string | null; readonly snapshot: unknown }}
  | {{
      readonly type: 'hands_verb_result';
      readonly verb: string;
      readonly data: unknown;
    }}
  | {{
      readonly type: 'hands_app_allowlist';
      readonly entries: readonly unknown[];
    }}
  | {{
      readonly type: 'hands_mac_apps';
      readonly data: unknown;
    }}
  | {{
      readonly type: 'hands_lease_requested';
      readonly card_id: string;
      readonly bundle_id: string;
      readonly waiting: string;
    }}
  | {{
      readonly type: 'hands_lease_list';
      readonly leases: readonly unknown[];
    }}
  | {{
      readonly type: 'hands_pane_state';
      readonly available: boolean;
      readonly kill_switch_ready: boolean;
      readonly stopped?: boolean;
      readonly hotkey: string;
      readonly leases: readonly unknown[];
      readonly ax_outline?: unknown;
      readonly latest_witness?: unknown;
      readonly log: readonly unknown[];
      readonly takeovers?: readonly unknown[];
      readonly sign_in_locks?: readonly unknown[];
    }}
  | {{
      readonly type: 'hands_sign_in_place';
      readonly place: VerifiedPlace;
      readonly moved: boolean;
      readonly in_control: boolean;
    }}
  | {{
      readonly type: 'hands_vault_list';
      readonly items: readonly VaultItem[];
    }}
  | {{
      readonly type: 'hands_secret_sheet';
      readonly sheet: string;
      readonly state: string;
      readonly item?: VaultItem;
    }}
  | {{
      readonly type: 'hands_kill_switch';
      readonly leases_ended: number;
      readonly jobs_aborted: number;
      readonly cards_retired: number;
    }}
  | {{
      readonly type: 'hands_witness_shot';
      readonly png_b64: string;
      readonly content_type: string;
    }}
  | {{
      readonly type: 'hands_witness_pick';
      readonly bundle_id: string;
      readonly window_title: string;
      readonly png_sha256: string;
      readonly png_b64: string;
      readonly content_type: string;
      readonly width: number;
      readonly height: number;
    }}
  | {{
      readonly type: 'hands_live_stream_status';
      readonly active: boolean;
      readonly bundle_id?: string | null;
      readonly window_title?: string | null;
      readonly fps: number;
    }}
  | {{
      readonly type: 'hands_live_frame';
      readonly active: boolean;
      readonly bundle_id?: string | null;
      readonly window_title?: string | null;
      readonly content_type?: string | null;
      readonly frame_b64?: string | null;
      readonly sha256?: string | null;
      readonly width: number;
      readonly height: number;
      readonly seq: number;
      readonly ts_ms: number;
      readonly fps: number;
      readonly cursor?: unknown;
    }};

declare const unknownHandsReplyType: unique symbol;

export type UnknownHandsReply = {{
  readonly type: typeof unknownHandsReplyType;
  readonly [key: string]: unknown;
}};

export type HandsReply = KnownHandsReply | UnknownHandsReply;

export type KnownHandsRefusalCode =
{refusal_union};

export type HandsRefusalCode = KnownHandsRefusalCode | (string & {{}});
"#
    )
}

#[test]
fn hands_req_and_reply_round_trip_every_variant() {
    let reqs = [
        HandsReq::Ping,
        HandsReq::Status,
        HandsReq::Capabilities { target: None },
        HandsReq::Capabilities {
            target: Some("com.apple.TextEdit".into()),
        },
        HandsReq::TccCheck,
        HandsReq::HelperNext {
            helper_version: Some("0.1.0".into()),
            granted_apps: vec!["com.apple.Notes".into()],
            protocol_version: Some(HANDS_PROTOCOL_VERSION),
            kill_switch_ready: Some(true),
            control_only: false,
        },
        HandsReq::HelperNext {
            helper_version: None,
            granted_apps: vec![],
            protocol_version: Some(HANDS_PROTOCOL_VERSION),
            kill_switch_ready: Some(true),
            control_only: true,
        },
        HandsReq::HelperDone {
            id: 7,
            ok: true,
            result: Some(json!({"items": []})),
            error: None,
        },
        HandsReq::CalendarList {
            from: Some("2026-12-14T00:00:00Z".into()),
            to: Some("2026-12-15T00:00:00Z".into()),
            calendar: Some("Personal".into()),
        },
        HandsReq::CalendarGet {
            event_id: "evt-1".into(),
            calendar: None,
        },
        HandsReq::RemindersList {
            list: Some("Inbox".into()),
            include_completed: false,
        },
        HandsReq::NotesSearch {
            query: "standup".into(),
            limit: Some(10),
        },
        HandsReq::NotesRead {
            note_id: "note-1".into(),
        },
        HandsReq::ShortcutList,
        HandsReq::BridgeStage {
            op: "calendar_create".into(),
            args: json!({"summary": "Sync", "startTime": "2026-12-14T10:00:00Z", "endTime": "2026-12-14T10:30:00Z"}),
            source: Some("morning routine".into()),
        },
        HandsReq::BridgeExecute {
            effect_id: "eff-1".into(),
            op: "calendar_create".into(),
            args: json!({"summary": "Sync", "startTime": "2026-12-14T10:00:00Z", "endTime": "2026-12-14T10:30:00Z"}),
        },
        HandsReq::BridgeReconcile {
            effect_id: "eff-1".into(),
            applied: true,
        },
        HandsReq::ShortcutAllow {
            name: "Daily Note".into(),
            content_sha256: "a".repeat(64),
        },
        HandsReq::ShortcutRevoke {
            name: "Daily Note".into(),
        },
        HandsReq::ShortcutAllowlist,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 0 },
        },
        HandsReq::AppAllow {
            bundle_id: "com.apple.TextEdit".into(),
            team_id: "APPLE".into(),
            electron: false,
            allow_browser: false,
        },
        HandsReq::AppRevoke {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::AppAllowlist,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: Some("edit document".into()),
        },
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: None,
        },
        HandsReq::LeaseList,
        HandsReq::LeaseRevoke {
            lease_id: Some("hlease-1".into()),
            session_id: None,
            bundle_id: None,
        },
        HandsReq::LeaseRevoke {
            lease_id: None,
            session_id: None,
            bundle_id: None,
        },
        HandsReq::LeaseDone {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::StepAllow {
            card_id: "card-1".into(),
            remember: false,
        },
        HandsReq::MacApps,
        HandsReq::MacAppChange {
            change: nunchiro_wire::MacAppChange::Confirm { seen: None },
        },
        HandsReq::MacAppIcon {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::RunningApps,
        HandsReq::LeaseAllow {
            card_id: "card-1".into(),
            read_text: true,
        },
        HandsReq::CardWait {
            card_id: "card-1".into(),
            wait_ms: Some(0),
            left_ms: 45_000,
        },
        HandsReq::CardWait {
            card_id: "card-1".into(),
            wait_ms: None,
            left_ms: 45_000,
        },
        HandsReq::PaneState,
        HandsReq::KillSwitch {
            reason: Some("hotkey".into()),
        },
        HandsReq::KillSwitch { reason: None },
        HandsReq::Resume,
        HandsReq::Takeover {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::HandBack {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::HandoffRequest {
            bundle_id: "com.apple.TextEdit".into(),
            reason: "sign_in".into(),
            note: Some("to read the page".into()),
        },
        HandsReq::SignInPlace {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::ClearSignInLock {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::OwnerStop {
            caller_key: "sess-1".into(),
        },
        HandsReq::WitnessShot {
            sha: "a".repeat(64),
        },
        HandsReq::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: Some(42),
        },
        HandsReq::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStart {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: Some(42),
        },
        HandsReq::LiveStreamStart {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStop {
            bundle_id: Some("com.apple.TextEdit".into()),
        },
        HandsReq::LiveStreamStop { bundle_id: None },
        HandsReq::LiveFrame {
            bundle_id: Some("com.apple.TextEdit".into()),
        },
        HandsReq::LiveFrame { bundle_id: None },
        HandsReq::LiveFramePush {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "Draft.txt".into(),
            content_type: "image/jpeg".into(),
            frame_b64: "/9j/4AAQ".into(),
            sha256: "b".repeat(64),
            width: 800,
            height: 600,
            seq: 3,
            stopped: false,
        },
        HandsReq::LiveFramePush {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "".into(),
            content_type: "".into(),
            frame_b64: "".into(),
            sha256: "".into(),
            width: 0,
            height: 0,
            seq: 0,
            stopped: true,
        },
    ];
    for req in &reqs {
        let encoded = serde_json::to_string(req).expect("serialize HandsReq");
        let decoded: HandsReq = serde_json::from_str(&encoded).expect("deserialize HandsReq");
        assert_eq!(&decoded, req);
        let val: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(val["op"].as_str(), Some(req.op_name()));
    }
    for verb in [
        HandVerb::Apps,
        HandVerb::Windows {
            app: "com.apple.TextEdit".into(),
        },
        HandVerb::Snapshot {
            window: "Untitled".into(),
            tree: true,
        },
        HandVerb::Press { index: 3 },
        HandVerb::SetValue {
            index: 4,
            text: "hello".into(),
        },
        HandVerb::Select {
            index: 5,
            option: "UTF-8".into(),
        },
        HandVerb::Menu {
            path: vec!["File".into(), "New".into()],
        },
        HandVerb::Scroll { down: true },
        HandVerb::Screenshot {
            window: "Untitled".into(),
        },
        HandVerb::Handoff {
            reason: "secure_input_enabled".into(),
        },
    ] {
        let req = HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb,
        };
        let encoded = serde_json::to_string(&req).unwrap();
        let decoded: HandsReq = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, req);
    }
    for forbidden in [
        r#"{"op":"hands_verb","target":"com.apple.TextEdit","verb":{"verb":"apps","x":1}}"#,
        r#"{"op":"hands_verb","target":"com.apple.TextEdit","verb":{"verb":"press","index":0,"x":10,"y":20}}"#,
        r#"{"op":"hands_verb","target":"com.apple.TextEdit","verb":{"verb":"keystroke","key":"a"}}"#,
        r#"{"op":"hands_verb","target":"com.apple.TextEdit","verb":{"verb":"click_xy","x":100,"y":200}}"#,
        r#"{"op":"hands_verb","target":"com.apple.TextEdit","verb":{"verb":"virtual_display"}}"#,
    ] {
        assert!(
            serde_json::from_str::<HandsReq>(forbidden).is_err(),
            "forbidden non-closed verb or raw coordinate payload must fail closed: {forbidden}"
        );
    }
    assert_eq!(
        serde_json::to_value(HandsReq::Ping).unwrap(),
        json!({"op": "hands_ping"})
    );
    assert_eq!(
        serde_json::to_value(HandsReq::Capabilities { target: None }).unwrap(),
        json!({"op": "hands_capabilities"})
    );

    let env = WireEnvelope {
        token: "secret-tok".into(),
        request: HandsReq::Status,
    };
    let env_val = serde_json::to_value(&env).unwrap();
    assert_eq!(env_val["request"], json!({"op": "hands_status"}));

    let replies = [
        HandsReply::Pong {
            protocol_version: HANDS_PROTOCOL_VERSION,
        },
        HandsReply::Status {
            available: true,
            helper_version: Some("0.1.0".into()),
            granted_apps: vec!["com.apple.Finder".into()],
        },
        HandsReply::Status {
            available: false,
            helper_version: None,
            granted_apps: vec![],
        },
        HandsReply::Capabilities {
            protocol_version: HANDS_PROTOCOL_VERSION,
            ops: HANDS_ALL_OPS.iter().map(|s| (*s).to_string()).collect(),
            target: Some("com.apple.Finder".into()),
            supported: true,
        },
        HandsReply::TccCheck {
            warning: true,
            held: vec!["accessibility".into(), "calendar".into()],
            grants: json!({"accessibility": true, "calendar": true}),
        },
        HandsReply::HelperJob {
            job: Some(json!({"id": 1, "op": "calendar_list"})),
        },
        HandsReply::HelperJob { job: None },
        HandsReply::Ack,
        HandsReply::BridgeResult {
            op: "calendar_list".into(),
            data: json!({"events": []}),
        },
        HandsReply::BridgeStaged {
            card_id: "card-1".into(),
            effect_id: "eff-1".into(),
            op: "calendar_create".into(),
            args_hash: "b".repeat(64),
        },
        HandsReply::ShortcutAllowlist {
            entries: vec![json!({"name": "Daily Note", "content_sha256": "a".repeat(64)})],
        },
        HandsReply::VerbResult {
            verb: "apps".into(),
            data: json!({"apps": []}),
        },
        HandsReply::AppAllowlist {
            entries: vec![json!({"bundle_id": "com.apple.TextEdit", "team_id": "APPLE"})],
        },
        HandsReply::MacApps {
            data: json!({"standing": "sealed", "apps": []}),
        },
        HandsReply::LeaseRequested {
            card_id: "card-lease-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
            waiting: "OWNER_ASKED: lease card".into(),
        },
        HandsReply::LeaseList {
            leases: vec![json!({
                "lease_id": "hlease-1",
                "session_id": "sess-1",
                "bundle_id": "com.apple.TextEdit",
                "team_id": "APPLE",
                "ops_left": 20,
                "expires_at_ms": 1_700_000_000_000u64,
            })],
        },
        HandsReply::PaneState {
            available: true,
            kill_switch_ready: true,
            stopped: true,
            hotkey: "⌃⌥⌘.".into(),
            leases: vec![],
            ax_outline: Some(json!({"bundle_id": "com.apple.TextEdit", "nodes": []})),
            latest_witness: Some(json!({"png_sha256": "a".repeat(64)})),
            log: vec![],
            takeovers: vec![json!({"bundle_id": "com.apple.TextEdit"})],
            sign_in_locks: vec![json!({"bundle_id": "com.apple.TextEdit"})],
        },
        HandsReply::SignInPlace {
            place: nunchiro_vocab::VerifiedPlace {
                app_name: "TextEdit".into(),
                bundle_id: "com.apple.TextEdit".into(),
                team_id: "APPLE".into(),
                signer: None,
                web: None,
            },
            moved: true,
            in_control: false,
        },
        HandsReply::KillSwitch {
            leases_ended: 1,
            jobs_aborted: 1,
            cards_retired: 2,
        },
        HandsReply::WitnessShot {
            png_b64: "iVBORw0KGgo=".into(),
            content_type: "image/png".into(),
        },
        HandsReply::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "Draft.txt".into(),
            png_sha256: "a".repeat(64),
            png_b64: "iVBORw0KGgo=".into(),
            content_type: "image/png".into(),
            width: 800,
            height: 600,
        },
        HandsReply::LiveStreamStatus {
            active: true,
            bundle_id: Some("com.apple.TextEdit".into()),
            window_title: Some("Draft.txt".into()),
            fps: 3.0,
        },
        HandsReply::LiveStreamStatus {
            active: false,
            bundle_id: None,
            window_title: None,
            fps: 0.0,
        },
        HandsReply::LiveFrame {
            active: true,
            bundle_id: Some("com.apple.TextEdit".into()),
            window_title: Some("Draft.txt".into()),
            content_type: Some("image/jpeg".into()),
            frame_b64: Some("/9j/4AAQ".into()),
            sha256: Some("c".repeat(64)),
            width: 800,
            height: 600,
            seq: 5,
            ts_ms: 1_700_000_000_000,
            fps: 2.8,
            cursor: Some(json!({"x": 100.0, "y": 50.0, "active": true})),
        },
        HandsReply::LiveFrame {
            active: false,
            bundle_id: None,
            window_title: None,
            content_type: None,
            frame_b64: None,
            sha256: None,
            width: 0,
            height: 0,
            seq: 0,
            ts_ms: 0,
            fps: 0.0,
            cursor: None,
        },
    ];
    for reply in &replies {
        let resp: WireResponse<HandsReply> = Ok(reply.clone());
        let encoded = serde_json::to_string(&resp).expect("serialize HandsReply");
        let decoded: WireResponse<HandsReply> =
            serde_json::from_str(&encoded).expect("deserialize HandsReply");
        assert_eq!(decoded, Ok(reply.clone()));
    }
}

#[test]
fn hands_req_unknown_op_preserves_exact_serde_unknown_variant_wording() {
    let expected_list = HANDS_ALL_OPS
        .iter()
        .map(|op| format!("`{op}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let expected = format!("unknown variant `nope`, expected one of {expected_list}");
    let err_val = serde_json::from_value::<HandsReq>(json!({"op": "nope"})).unwrap_err();
    assert_eq!(err_val.to_string(), expected);

    let err_str = serde_json::from_str::<HandsReq>(r#"{"op":"nope"}"#).unwrap_err();
    assert!(
        err_str.to_string().starts_with(&expected),
        "expected exact serde unknown_variant wording prefix, got: {err_str}"
    );
}

#[test]
fn hands_req_rejects_duplicate_tags_and_malformed_known_ops() {
    let dup_op = serde_json::from_str::<HandsReq>(r#"{"op":"hands_ping","op":"hands_status"}"#)
        .unwrap_err()
        .to_string();
    assert!(
        dup_op.contains("duplicate field `op`"),
        "expected duplicate op error, got: {dup_op}"
    );

    let dup_target = serde_json::from_str::<HandsReq>(
        r#"{"op":"hands_capabilities","target":"a","target":"b"}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        dup_target.contains("duplicate field `target`"),
        "expected duplicate field error, got: {dup_target}"
    );

    let missing = serde_json::from_str::<HandsReq>(r#"{}"#)
        .unwrap_err()
        .to_string();
    assert!(
        missing.contains("missing field `op`"),
        "expected missing op error, got: {missing}"
    );

    let extra = serde_json::from_str::<HandsReq>(r#"{"op":"hands_ping","extra":1}"#)
        .unwrap_err()
        .to_string();
    assert!(
        extra.contains("unknown field `extra`"),
        "expected unknown field error, got: {extra}"
    );

    let bad_type = serde_json::from_str::<HandsReq>(r#"{"op":"hands_capabilities","target":42}"#)
        .unwrap_err()
        .to_string();
    assert!(
        bad_type.contains("target"),
        "expected target type error, got: {bad_type}"
    );
}

#[test]
fn hands_reply_and_refusal_code_decode_unknown_variants_forward_compatibly() {
    let future_reply = json!({
        "type": "hands_future_snapshot",
        "window_count": 3,
        "safe": true
    });
    let decoded: HandsReply =
        serde_json::from_value(future_reply.clone()).expect("unknown reply decodes");
    assert_eq!(
        decoded,
        HandsReply::Unknown(UnknownVariant {
            kind: "hands_future_snapshot".into(),
            raw: future_reply.clone(),
        })
    );
    assert_eq!(serde_json::to_value(&decoded).unwrap(), future_reply);

    let dup = serde_json::from_str::<HandsReply>(
        r#"{"type":"hands_pong","type":"hands_status","protocol_version":1}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(dup.contains("duplicate field `type`"), "got: {dup}");

    let known = [
        HandsRefusalCode::HelperOffline,
        HandsRefusalCode::LocalOnly,
        HandsRefusalCode::PermissionDenied,
        HandsRefusalCode::AppNotAllowed,
        HandsRefusalCode::UnsupportedOp,
        HandsRefusalCode::ReachDenied,
        HandsRefusalCode::ShortcutRevoked,
        HandsRefusalCode::EffectBlocked,
        HandsRefusalCode::PeerUntrusted,
    ];
    for code in &known {
        let encoded = serde_json::to_value(code).unwrap();
        let decoded: HandsRefusalCode = serde_json::from_value(encoded).unwrap();
        assert_eq!(&decoded, code);
        let line = code.format("helper unavailable");
        assert_eq!(HandsRefusalCode::parse(&line), Some(code.clone()));
        assert_eq!(code.format(&line), line);
    }
    assert_eq!(HandsRefusalCode::parse("hands_future: nope"), None);

    let future_code: HandsRefusalCode =
        serde_json::from_value(json!("hands_future_refusal")).unwrap();
    assert_eq!(
        future_code,
        HandsRefusalCode::Unknown {
            kind: "hands_future_refusal".into(),
            raw: json!("hands_future_refusal"),
        }
    );

    let future_obj = json!({"kind": "hands_rate_limited", "retry_after_ms": 500});
    let future_code_obj: HandsRefusalCode = serde_json::from_value(future_obj.clone()).unwrap();
    assert_eq!(
        future_code_obj,
        HandsRefusalCode::Unknown {
            kind: "hands_rate_limited".into(),
            raw: future_obj,
        }
    );
}

#[test]
fn hands_reply_ignores_unknown_fields_and_blocks_unknown_impersonation() {
    let pong_with_extra: HandsReply =
        serde_json::from_str(r#"{"type":"hands_pong","protocol_version":1,"helper_pid":7}"#)
            .expect("known HandsReply::Pong must ignore forward-compat extra fields");
    assert_eq!(
        pong_with_extra,
        HandsReply::Pong {
            protocol_version: 1
        }
    );

    let status_with_extra: HandsReply = serde_json::from_str(
        r#"{"type":"hands_status","available":true,"granted_apps":[],"helper_pid":7}"#,
    )
    .expect("known HandsReply::Status must ignore forward-compat extra fields");
    assert_eq!(
        status_with_extra,
        HandsReply::Status {
            available: true,
            helper_version: None,
            granted_apps: vec![],
        }
    );

    let caps_with_extra: HandsReply = serde_json::from_str(
        r#"{"type":"hands_capabilities","protocol_version":1,"ops":["hands_ping"],"supported":true,"extra_flag":true}"#,
    )
    .expect("known HandsReply::Capabilities must ignore forward-compat extra fields");
    assert_eq!(
        caps_with_extra,
        HandsReply::Capabilities {
            protocol_version: 1,
            ops: vec!["hands_ping".into()],
            target: None,
            supported: true,
        }
    );

    for known_kind in [
        "hands_pong",
        "hands_status",
        "hands_capabilities",
        "hands_tcc_check",
        "hands_job",
        "hands_ack",
        "hands_bridge_result",
        "hands_bridge_staged",
        "hands_shortcut_allowlist",
        "hands_batch",
        "hands_verb_result",
        "hands_app_allowlist",
        "hands_pane_state",
        "hands_sign_in_place",
        "hands_vault_list",
        "hands_secret_sheet",
        "hands_kill_switch",
        "hands_witness_shot",
        "hands_witness_pick",
    ] {
        let spoof = HandsReply::Unknown(UnknownVariant {
            kind: known_kind.into(),
            raw: json!({"type": known_kind, "protocol_version": 99}),
        });
        assert!(
            serde_json::to_string(&spoof).is_err(),
            "HandsReply::Unknown with known kind `{known_kind}` must refuse serialization"
        );
    }

    let no_type_raw = HandsReply::Unknown(UnknownVariant {
        kind: "hands_future_probe".into(),
        raw: json!({"k": 1}),
    });
    assert_eq!(
        serde_json::to_value(&no_type_raw).unwrap(),
        json!({"type": "hands_future_probe", "k": 1})
    );
}

#[test]
fn hands_refusal_code_rejects_non_string_non_object_and_duplicate_keys() {
    for bad in ["null", "42", "true", "false", "[]", "[1,2]"] {
        assert!(
            serde_json::from_str::<HandsRefusalCode>(bad).is_err(),
            "HandsRefusalCode must reject `{bad}`"
        );
    }
    let dup = serde_json::from_str::<HandsRefusalCode>(r#"{"kind":"hands_a","kind":"hands_b"}"#)
        .unwrap_err()
        .to_string();
    assert!(
        dup.contains("duplicate field `kind`"),
        "expected duplicate field error, got: {dup}"
    );
}

fn all_hands_variants() -> Vec<(&'static str, HandsReq)> {
    let mut all = vec![
        ("Ping", HandsReq::Ping),
        ("Status", HandsReq::Status),
        ("Capabilities", HandsReq::Capabilities { target: None }),
        ("TccCheck", HandsReq::TccCheck),
        (
            "HelperNext",
            HandsReq::HelperNext {
                helper_version: None,
                granted_apps: vec![],
                protocol_version: None,
                kill_switch_ready: None,
                control_only: false,
            },
        ),
        ("GuideHidden", HandsReq::GuideHidden { guide_id: 1 }),
        (
            "HelperDone",
            HandsReq::HelperDone {
                id: 1,
                ok: true,
                result: None,
                error: None,
            },
        ),
        (
            "CalendarList",
            HandsReq::CalendarList {
                from: None,
                to: None,
                calendar: None,
            },
        ),
        (
            "CalendarGet",
            HandsReq::CalendarGet {
                event_id: "e".into(),
                calendar: None,
            },
        ),
        (
            "RemindersList",
            HandsReq::RemindersList {
                list: None,
                include_completed: false,
            },
        ),
        (
            "NotesSearch",
            HandsReq::NotesSearch {
                query: "q".into(),
                limit: None,
            },
        ),
        (
            "NotesRead",
            HandsReq::NotesRead {
                note_id: "n".into(),
            },
        ),
        ("ShortcutList", HandsReq::ShortcutList),
        (
            "BridgeStage",
            HandsReq::BridgeStage {
                op: "calendar_create".into(),
                args: json!({}),
                source: None,
            },
        ),
        (
            "BridgeExecute",
            HandsReq::BridgeExecute {
                effect_id: "eff".into(),
                op: "calendar_create".into(),
                args: json!({}),
            },
        ),
        (
            "BridgeReconcile",
            HandsReq::BridgeReconcile {
                effect_id: "eff".into(),
                applied: true,
            },
        ),
        (
            "ShortcutAllow",
            HandsReq::ShortcutAllow {
                name: "s".into(),
                content_sha256: "a".repeat(64),
            },
        ),
        (
            "ShortcutRevoke",
            HandsReq::ShortcutRevoke { name: "s".into() },
        ),
        ("ShortcutAllowlist", HandsReq::ShortcutAllowlist),
        (
            "Batch",
            HandsReq::Batch {
                bundle_id: "app".into(),
                snapshot_id: "s".into(),
                steps: vec![nunchiro_wire::BatchStep::Press { index: 1 }],
                max_steps: None,
                session_id: None,
            },
        ),
        (
            "StepPreview",
            HandsReq::StepPreview {
                card_id: "c".into(),
                show: true,
            },
        ),
        (
            "Verb",
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: None,
                verb: HandVerb::Apps,
            },
        ),
        (
            "AppAllow",
            HandsReq::AppAllow {
                bundle_id: "com.apple.TextEdit".into(),
                team_id: "APPLE".into(),
                electron: false,
                allow_browser: false,
            },
        ),
        (
            "AppRevoke",
            HandsReq::AppRevoke {
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        ("AppAllowlist", HandsReq::AppAllowlist),
        (
            "LeaseRequest",
            HandsReq::LeaseRequest {
                bundle_id: "com.apple.TextEdit".into(),
                note: None,
            },
        ),
        ("LeaseList", HandsReq::LeaseList),
        (
            "LeaseRevoke",
            HandsReq::LeaseRevoke {
                lease_id: None,
                session_id: None,
                bundle_id: None,
            },
        ),
        (
            "LeaseDone",
            HandsReq::LeaseDone {
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            "StepAllow",
            HandsReq::StepAllow {
                card_id: "card-1".into(),
                remember: false,
            },
        ),
        ("MacApps", HandsReq::MacApps),
        (
            "MacAppChange",
            HandsReq::MacAppChange {
                change: nunchiro_wire::MacAppChange::Confirm { seen: None },
            },
        ),
        (
            "MacAppIcon",
            HandsReq::MacAppIcon {
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        ("RunningApps", HandsReq::RunningApps),
        (
            "LeaseAllow",
            HandsReq::LeaseAllow {
                card_id: "card-1".into(),
                read_text: false,
            },
        ),
        (
            "CardWait",
            HandsReq::CardWait {
                card_id: "card-1".into(),
                wait_ms: None,
                left_ms: 45_000,
            },
        ),
        ("PaneState", HandsReq::PaneState),
        ("KillSwitch", HandsReq::KillSwitch { reason: None }),
        ("Resume", HandsReq::Resume),
        (
            "Takeover",
            HandsReq::Takeover {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            "HandBack",
            HandsReq::HandBack {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            "HandoffRequest",
            HandsReq::HandoffRequest {
                bundle_id: "com.apple.TextEdit".into(),
                reason: "sign_in".into(),
                note: None,
            },
        ),
        (
            "SignInPlace",
            HandsReq::SignInPlace {
                session_id: "sess-1".into(),
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            "ClearSignInLock",
            HandsReq::ClearSignInLock {
                bundle_id: "com.apple.TextEdit".into(),
            },
        ),
        (
            "OwnerStop",
            HandsReq::OwnerStop {
                caller_key: "sess-1".into(),
            },
        ),
        (
            "WitnessShot",
            HandsReq::WitnessShot {
                sha: "a".repeat(64),
            },
        ),
        (
            "WitnessPick",
            HandsReq::WitnessPick {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: None,
            },
        ),
        (
            "LiveStreamStart",
            HandsReq::LiveStreamStart {
                bundle_id: "com.apple.TextEdit".into(),
                window_id: None,
            },
        ),
        (
            "LiveStreamStop",
            HandsReq::LiveStreamStop { bundle_id: None },
        ),
        ("LiveFrame", HandsReq::LiveFrame { bundle_id: None }),
        (
            "LiveFramePush",
            HandsReq::LiveFramePush {
                bundle_id: "com.apple.TextEdit".into(),
                window_title: "Draft.txt".into(),
                content_type: "image/jpeg".into(),
                frame_b64: "/9j/4AAQ".into(),
                sha256: "b".repeat(64),
                width: 800,
                height: 600,
                seq: 1,
                stopped: false,
            },
        ),
    ];
    // After the sign-in lock, as in `HANDS_ALL_OPS`.
    let at = all.iter().position(|(n, _)| *n == "OwnerStop").unwrap();
    let ask = HandsReq::FillRequest {
        bundle_id: "com.example.app".into(),
        snapshot_id: "snap-1".into(),
        index: 4,
        kind: nunchiro_vocab::FillKind::Password,
        note: None,
    };
    all.splice(
        at..at,
        [("FillRequest", ask)]
            .into_iter()
            .chain(vault_window_reqs()),
    );
    all
}

/// The requests of saved sign-ins that only the window on this Mac may send.
fn vault_window_reqs() -> Vec<(&'static str, HandsReq)> {
    vec![
        (
            "FillAllow",
            HandsReq::FillAllow {
                card_id: "card-1".into(),
                item: "item-1".into(),
            },
        ),
        (
            "SecretSheet",
            HandsReq::SecretSheet {
                session_id: "sess-1".into(),
                bundle_id: "com.example.app".into(),
            },
        ),
        (
            "SecretSheetState",
            HandsReq::SecretSheetState {
                sheet: "sheet-1".into(),
            },
        ),
        (
            "CodePanel",
            HandsReq::CodePanel {
                session_id: "sess-1".into(),
                bundle_id: "com.example.app".into(),
                item: "item-1".into(),
            },
        ),
        ("VaultList", HandsReq::VaultList { card_id: None }),
        (
            "VaultRemove",
            HandsReq::VaultRemove {
                id: "item-1".into(),
            },
        ),
        ("VaultWipe", HandsReq::VaultWipe),
    ]
}

fn saved_item() -> nunchiro_vocab::VaultItem {
    nunchiro_vocab::VaultItem {
        id: "item-1".into(),
        label: "Work".into(),
        app_bundle_id: "com.example.app".into(),
        team_id: "ABCDE12345".into(),
        origin: Some("https://a.com".into()),
        has_password: true,
        has_totp: false,
        once: true,
        created_at_ms: 1,
        used_at_ms: None,
    }
}

#[test]
fn saved_sign_ins_round_trip_and_never_carry_a_secret() {
    let mut reqs: Vec<HandsReq> = vault_window_reqs().into_iter().map(|(_, r)| r).collect();
    reqs.push(HandsReq::VaultList {
        card_id: Some("card-1".into()),
    });
    for note in [None, Some("to read the board".to_string())] {
        reqs.push(HandsReq::FillRequest {
            bundle_id: "com.example.app".into(),
            snapshot_id: "snap-1".into(),
            index: 4,
            kind: nunchiro_vocab::FillKind::Code,
            note,
        });
    }
    for req in reqs {
        let line = serde_json::to_string(&req).unwrap();
        assert_eq!(serde_json::from_str::<HandsReq>(&line).unwrap(), req);
        for word in [
            "password", "secret", "totp", "seed", "code", "value", "text", "item",
        ] {
            let mut more: Value = serde_json::from_str(&line).unwrap();
            if more.get(word).is_none() {
                more[word] = json!("hunter2");
                assert!(
                    serde_json::from_value::<HandsReq>(more).is_err(),
                    "{line} must refuse `{word}`"
                );
            }
        }
    }
    for reply in [
        HandsReply::VaultList {
            items: vec![saved_item()],
        },
        HandsReply::SecretSheet {
            sheet: "sheet-1".into(),
            state: "once".into(),
            item: Some(saved_item()),
        },
        HandsReply::SecretSheet {
            sheet: "sheet-1".into(),
            state: "open".into(),
            item: None,
        },
    ] {
        let line = serde_json::to_string(&reply).unwrap();
        assert_eq!(serde_json::from_str::<HandsReply>(&line).unwrap(), reply);
    }
    // What a helper adds beside the known fields is dropped on the way in.
    let item = json!({
        "id": "i", "label": "l", "app_bundle_id": "b", "team_id": "t", "created_at_ms": 1, "password": "hunter2",
    });
    let read: nunchiro_vocab::VaultItem = serde_json::from_value(item).unwrap();
    assert!(!serde_json::to_string(&read).unwrap().contains("hunter2"));
}

#[test]
fn only_the_window_on_this_mac_reaches_the_saved_sign_ins() {
    for (_, req) in vault_window_reqs() {
        let row = req.access();
        assert_eq!(row.owner, OwnerAccess::WindowOnly, "{req:?}");
        assert_eq!(row.agent_session, AgentAccess::Deny, "{req:?}");
        assert_eq!(row.home_locked, HomeLockedAccess::Deny, "{req:?}");
        assert_eq!(row.paired_browser, BrowserAccess::Deny, "{req:?}");
        assert_eq!(row.token_session, TokenAccess::Never, "{req:?}");
        assert_eq!(row.peer_machine, PeerAccess::LocalOnly, "{req:?}");
        assert_eq!(row.hands, HandsAccess::Deny, "{req:?}");
    }
}

#[test]
fn hands_req_access_is_exhaustive_and_local_only() {
    let all = all_hands_variants();
    let op_names: Vec<&str> = all.iter().map(|(_, r)| r.op_name()).collect();
    assert_eq!(op_names.as_slice(), HANDS_ALL_OPS);

    for (label, req) in &all {
        let row: AccessRow = req.access();
        assert_eq!(row.token_session, TokenAccess::Never, "{label}");
        assert_eq!(row.paired_browser, BrowserAccess::Deny, "{label}");
        assert_eq!(row.peer_machine, PeerAccess::LocalOnly, "{label}");
        assert_eq!(row.route, RouteKind::LocalOnly, "{label}");
        assert_eq!(row.nested_check, HUMAN_ONLY.nested_check, "{label}");
        assert_eq!(row.response_filter, HUMAN_ONLY.response_filter, "{label}");
        let expected_hands = match req {
            HandsReq::HelperNext { .. }
            | HandsReq::GuideHidden { .. }
            | HandsReq::HelperDone { .. }
            | HandsReq::LiveFramePush { .. }
            | HandsReq::OwnerStop { .. }
            | HandsReq::KillSwitch { .. } => HandsAccess::Allow,
            _ => HandsAccess::Deny,
        };
        assert_eq!(row.hands, expected_hands, "{label}");
    }

    // Helper polling and owner-only ops must always deny agent sessions.
    for req in [
        HandsReq::Ping,
        HandsReq::Status,
        HandsReq::Capabilities { target: None },
        HandsReq::TccCheck,
        HandsReq::HelperNext {
            helper_version: None,
            granted_apps: vec![],
            protocol_version: None,
            kill_switch_ready: None,
            control_only: false,
        },
        HandsReq::HelperDone {
            id: 1,
            ok: true,
            result: None,
            error: None,
        },
        HandsReq::BridgeReconcile {
            effect_id: "e".into(),
            applied: true,
        },
        HandsReq::ShortcutAllow {
            name: "s".into(),
            content_sha256: "a".repeat(64),
        },
        HandsReq::ShortcutRevoke { name: "s".into() },
        HandsReq::ShortcutAllowlist,
        HandsReq::AppAllow {
            bundle_id: "com.apple.TextEdit".into(),
            team_id: "APPLE".into(),
            electron: false,
            allow_browser: false,
        },
        HandsReq::AppRevoke {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::AppAllowlist,
        HandsReq::LeaseRevoke {
            lease_id: None,
            session_id: None,
            bundle_id: None,
        },
        HandsReq::StepAllow {
            card_id: "card-1".into(),
            remember: false,
        },
        HandsReq::MacApps,
        HandsReq::MacAppChange {
            change: nunchiro_wire::MacAppChange::Confirm { seen: None },
        },
        HandsReq::MacAppIcon {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::RunningApps,
        HandsReq::LeaseAllow {
            card_id: "card-1".into(),
            read_text: false,
        },
        HandsReq::PaneState,
        HandsReq::KillSwitch { reason: None },
        HandsReq::Resume,
        HandsReq::Takeover {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::HandBack {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::SignInPlace {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::ClearSignInLock {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::OwnerStop {
            caller_key: "sess-1".into(),
        },
        HandsReq::WitnessShot {
            sha: "a".repeat(64),
        },
        HandsReq::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStart {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStop { bundle_id: None },
        HandsReq::LiveFrame { bundle_id: None },
        HandsReq::LiveFramePush {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "Draft.txt".into(),
            content_type: "image/jpeg".into(),
            frame_b64: "/9j/4AAQ".into(),
            sha256: "b".repeat(64),
            width: 800,
            height: 600,
            seq: 1,
            stopped: false,
        },
    ] {
        let row = req.access();
        assert_eq!(row.agent_session, AgentAccess::Deny, "{req:?}");
        assert_eq!(row.home_locked, HomeLockedAccess::Deny, "{req:?}");
    }

    for req in [
        HandsReq::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStart {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStop { bundle_id: None },
        HandsReq::LiveFrame { bundle_id: None },
        HandsReq::AppAllow {
            bundle_id: "com.apple.TextEdit".into(),
            team_id: "APPLE".into(),
            electron: false,
            allow_browser: false,
        },
        HandsReq::StepAllow {
            card_id: "card-1".into(),
            remember: false,
        },
        HandsReq::MacApps,
        HandsReq::MacAppChange {
            change: nunchiro_wire::MacAppChange::Confirm { seen: None },
        },
        HandsReq::MacAppIcon {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::RunningApps,
        HandsReq::LeaseAllow {
            card_id: "card-1".into(),
            read_text: false,
        },
        HandsReq::Resume,
        HandsReq::Takeover {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::HandBack {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::SignInPlace {
            session_id: "sess-1".into(),
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::ClearSignInLock {
            bundle_id: "com.apple.TextEdit".into(),
        },
    ] {
        assert_eq!(req.access().owner, OwnerAccess::WindowOnly, "{req:?}");
    }

    assert_eq!(
        HandsReq::LiveFramePush {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "Draft.txt".into(),
            content_type: "image/jpeg".into(),
            frame_b64: "/9j/4AAQ".into(),
            sha256: "b".repeat(64),
            width: 800,
            height: 600,
            seq: 1,
            stopped: false,
        }
        .access()
        .owner,
        OwnerAccess::SocketOnly
    );

    assert_eq!(
        HandsReq::HelperNext {
            helper_version: None,
            granted_apps: vec![],
            protocol_version: None,
            kill_switch_ready: None,
            control_only: false,
        }
        .access()
        .owner,
        OwnerAccess::SocketOnly
    );
    assert_eq!(
        HandsReq::CalendarList {
            from: None,
            to: None,
            calendar: None,
        }
        .access()
        .lock_kind,
        LockKind::OffLock
    );
}

#[test]
fn hands_ts_is_current() {
    let target = repo_root().join("web/src/wire/hands.gen.ts");
    let generated = render_hands_ts();
    if std::env::var_os("NUNCHIRO_UPDATE_WIRE_TS").is_some() {
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&target).unwrap_or_default();
    assert_eq!(
        committed, generated,
        "web/src/wire/hands.gen.ts is stale; run NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire hands_ts_is_current"
    );
}

fn render_hands_access_snapshot() -> String {
    let mut rows = all_hands_variants();
    rows.sort_by_key(|(label, _)| *label);
    let mut lines = vec![
        "# Hands domain access table snapshot (generated by nunchiro-wire hands_wire; ADR 0002)."
            .to_string(),
        "# Do not hand-edit. Regenerate with: NUNCHIRO_UPDATE_ACCESS_SNAPSHOT=1 cargo test -p nunchiro-wire hands_access_snapshot_is_current".to_string(),
        "#".to_string(),
        "# Canonical variants (sorted, 100% exhaustive):".to_string(),
    ];
    for (label, req) in rows {
        lines.push(req.access().format_snapshot(label));
    }
    lines.join("\n") + "\n"
}

#[test]
fn hands_access_snapshot_is_current() {
    let target = repo_root().join("docs/api/access/hands.snap");
    let generated = render_hands_access_snapshot();
    if std::env::var_os("NUNCHIRO_UPDATE_ACCESS_SNAPSHOT").is_some() {
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&target).unwrap_or_default();
    assert_eq!(
        committed, generated,
        "docs/api/access/hands.snap is stale; run NUNCHIRO_UPDATE_ACCESS_SNAPSHOT=1 cargo test -p nunchiro-wire hands_access_snapshot_is_current"
    );
}

#[cfg(feature = "schema")]
#[test]
fn hands_schema_is_current() {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    let req_ref = generator.subschema_for::<HandsReq>();
    let reply_ref = generator.subschema_for::<HandsReply>();
    let refusal_ref = generator.subschema_for::<HandsRefusalCode>();
    let defs = serde_json::to_value(generator.definitions()).unwrap();
    let doc = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://raw.githubusercontent.com/nunchiro/nunchiro/main/docs/api/schema/hands.json",
        "title": "Nunchiro hands domain wire contract",
        "anyOf": [
            {"title": "request", "allOf": [req_ref]},
            {"title": "reply", "allOf": [reply_ref]},
            {"title": "refusal_code", "allOf": [refusal_ref]},
        ],
        "$defs": defs,
    });
    let generated = serde_json::to_string_pretty(&doc).unwrap() + "\n";
    let target = repo_root().join("docs/api/schema/hands.json");
    if std::env::var_os("NUNCHIRO_UPDATE_WIRE_SCHEMA").is_some() {
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&target).unwrap_or_default();
    assert_eq!(
        committed, generated,
        "docs/api/schema/hands.json is stale; run NUNCHIRO_UPDATE_WIRE_SCHEMA=1 cargo test -p nunchiro-wire --features schema hands_schema_is_current"
    );
}

#[test]
fn hands_revoke_rejects_explicit_null_or_blank_selectors() {
    for key in ["session_id", "bundle_id", "lease_id"] {
        for value in [Value::Null, json!(" "), json!("")] {
            let req = json!({"op":"hands_lease_revoke",key:value});
            assert!(
                serde_json::from_value::<HandsReq>(req.clone()).is_err(),
                "{req}"
            );
        }
    }
    assert!(serde_json::from_value::<HandsReq>(json!({"op":"hands_lease_revoke"})).is_ok());
}

#[test]
fn fast_guide_closed_inputs() {
    let read = |v| serde_json::from_value::<HandsReq>(v);
    for cue in ["look", "click_here", "type_here"] {
        let mut v = json!({"op":"hands_verb","verb":{"verb":"highlight","index":1,"cue":cue}});
        assert!(read(v.clone()).is_ok());
        v["verb"]["text"] = json!("Send");
        assert!(read(v).is_err());
    }
    assert!(
        read(json!({"op":"hands_verb","verb":{"verb":"highlight","index":1,"cue":"other"}}))
            .is_err()
    );
    assert!(
        read(json!({"op":"hands_verb","verb":{"verb":"highlight","index":1,"cue":{"look":null}}}))
            .is_err()
    );
    let hidden = read(json!({"op":"hands_guide_hidden","guide_id":1})).unwrap();
    assert_eq!(hidden.access().hands, HandsAccess::Allow);
    let step = json!({"verb":"press","index":1});
    for n in 0..=6 {
        let mut v = json!({"op":"hands_batch","bundle_id":"app","snapshot_id":"s","steps":vec![step.clone();n]});
        assert_eq!(read(v.clone()).is_ok(), (1..=3).contains(&n));
        v["max_steps"] = json!(5);
        assert_eq!(read(v).is_ok(), (1..=5).contains(&n));
    }
    for verb in ["apps", "scroll", "highlight", "handoff", "unexpected"] {
        assert!(read(json!({"op":"hands_batch","bundle_id":"app","snapshot_id":"s","steps":[{"verb":verb}]})).is_err());
    }
    let preview = read(json!({"op":"hands_step_preview","card_id":"open","show":true})).unwrap();
    assert_eq!(
        preview.access().owner,
        nunchiro_vocab::OwnerAccess::WindowOnly
    );
}
