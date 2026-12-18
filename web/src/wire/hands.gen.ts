// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/hands.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire hands_ts_is_current

export const HANDS_PROTOCOL_VERSION = 2 as const;

export const HANDS_OPS = [
  'hands_ping',
  'hands_status',
  'hands_capabilities',
  'hands_tcc_check',
  'hands_next',
  'hands_guide_hidden',
  'hands_done',
  'hands_calendar_list',
  'hands_calendar_get',
  'hands_reminders_list',
  'hands_notes_search',
  'hands_notes_read',
  'hands_shortcut_list',
  'hands_bridge_stage',
  'hands_bridge_execute',
  'hands_bridge_reconcile',
  'hands_shortcut_allow',
  'hands_shortcut_revoke',
  'hands_shortcut_allowlist',
  'hands_batch',
  'hands_step_preview',
  'hands_verb',
  'hands_app_allow',
  'hands_app_revoke',
  'hands_app_allowlist',
  'hands_lease_request',
  'hands_lease_list',
  'hands_lease_revoke',
  'hands_lease_done',
  'hands_step_allow',
  'hands_mac_apps',
  'hands_mac_app_change',
  'hands_mac_app_icon',
  'hands_running_apps',
  'hands_lease_allow',
  'hands_card_wait',
  'hands_pane_state',
  'hands_kill_switch',
  'hands_resume',
  'hands_takeover',
  'hands_hand_back',
  'hands_handoff_request',
  'hands_sign_in_place',
  'hands_clear_sign_in_lock',
  'hands_fill_request',
  'hands_fill_allow',
  'hands_secret_sheet',
  'hands_secret_sheet_state',
  'hands_code_panel',
  'hands_vault_list',
  'hands_vault_remove',
  'hands_vault_wipe',
  'hands_owner_stop',
  'hands_witness_shot',
  'hands_witness_pick',
  'hands_live_stream_start',
  'hands_live_stream_stop',
  'hands_live_frame',
  'hands_live_frame_push',
] as const;

export type HandsOp = 'hands_ping' | 'hands_status' | 'hands_capabilities' | 'hands_tcc_check' | 'hands_next' | 'hands_guide_hidden' | 'hands_done' | 'hands_calendar_list' | 'hands_calendar_get' | 'hands_reminders_list' | 'hands_notes_search' | 'hands_notes_read' | 'hands_shortcut_list' | 'hands_bridge_stage' | 'hands_bridge_execute' | 'hands_bridge_reconcile' | 'hands_shortcut_allow' | 'hands_shortcut_revoke' | 'hands_shortcut_allowlist' | 'hands_batch' | 'hands_step_preview' | 'hands_verb' | 'hands_app_allow' | 'hands_app_revoke' | 'hands_app_allowlist' | 'hands_lease_request' | 'hands_lease_list' | 'hands_lease_revoke' | 'hands_lease_done' | 'hands_step_allow' | 'hands_mac_apps' | 'hands_mac_app_change' | 'hands_mac_app_icon' | 'hands_running_apps' | 'hands_lease_allow' | 'hands_card_wait' | 'hands_pane_state' | 'hands_kill_switch' | 'hands_resume' | 'hands_takeover' | 'hands_hand_back' | 'hands_handoff_request' | 'hands_sign_in_place' | 'hands_clear_sign_in_lock' | 'hands_fill_request' | 'hands_fill_allow' | 'hands_secret_sheet' | 'hands_secret_sheet_state' | 'hands_code_panel' | 'hands_vault_list' | 'hands_vault_remove' | 'hands_vault_wipe' | 'hands_owner_stop' | 'hands_witness_shot' | 'hands_witness_pick' | 'hands_live_stream_start' | 'hands_live_stream_stop' | 'hands_live_frame' | 'hands_live_frame_push';

export type HandVerb =
  | { readonly verb: 'apps' }
  | { readonly verb: 'windows'; readonly app: string }
  | { readonly verb: 'snapshot'; readonly window: string; readonly tree?: boolean }
  | { readonly verb: 'highlight'; readonly index: number; readonly cue: 'look' | 'click_here' | 'type_here' }
  | { readonly verb: 'press'; readonly index: number }
  | { readonly verb: 'set_value'; readonly index: number; readonly text: string }
  | { readonly verb: 'select'; readonly index: number; readonly option: string }
  | { readonly verb: 'menu'; readonly path: readonly string[] }
  | { readonly verb: 'scroll'; readonly down: boolean }
  | { readonly verb: 'screenshot'; readonly window: string }
  | { readonly verb: 'handoff'; readonly reason: string };

export type HandsProfile = 'careful' | 'smooth' | 'trusted_app';

export type MacAppChange =
  | { readonly kind: 'profile'; readonly bundle_id: string; readonly profile: HandsProfile }
  | { readonly kind: 'read_text'; readonly bundle_id: string; readonly on: boolean }
  | {
      readonly kind: 'bot';
      readonly bundle_id: string;
      readonly bot: string;
      readonly start: 'auto' | 'ask' | 'remove';
    }
  | { readonly kind: 'forget'; readonly rule_id: string }
  | { readonly kind: 'add'; readonly bundle_id: string }
  | { readonly kind: 'confirm'; readonly seen?: string | null };

export type HandsReq =
  | { readonly op: 'hands_ping' }
  | { readonly op: 'hands_status' }
  | { readonly op: 'hands_capabilities'; readonly target?: string | null }
  | { readonly op: 'hands_tcc_check' }
  | {
      readonly op: 'hands_next';
      readonly helper_version?: string | null;
      readonly granted_apps: readonly string[];
      readonly protocol_version?: number | null;
      readonly kill_switch_ready?: boolean | null;
      readonly control_only?: boolean;
    }
  | { readonly op: 'hands_guide_hidden'; readonly guide_id: number }
  | {
      readonly op: 'hands_done';
      readonly id: number;
      readonly ok: boolean;
      readonly result?: unknown;
      readonly error?: string | null;
    }
  | {
      readonly op: 'hands_calendar_list';
      readonly from?: string | null;
      readonly to?: string | null;
      readonly calendar?: string | null;
    }
  | {
      readonly op: 'hands_calendar_get';
      readonly event_id: string;
      readonly calendar?: string | null;
    }
  | {
      readonly op: 'hands_reminders_list';
      readonly list?: string | null;
      readonly include_completed: boolean;
    }
  | {
      readonly op: 'hands_notes_search';
      readonly query: string;
      readonly limit?: number | null;
    }
  | { readonly op: 'hands_notes_read'; readonly note_id: string }
  | { readonly op: 'hands_shortcut_list' }
  | {
      readonly op: 'hands_bridge_stage';
      readonly bridge_op: string;
      readonly args: unknown;
      readonly source?: string | null;
    }
  | {
      readonly op: 'hands_bridge_execute';
      readonly effect_id: string;
      readonly bridge_op: string;
      readonly args: unknown;
    }
  | {
      readonly op: 'hands_bridge_reconcile';
      readonly effect_id: string;
      readonly applied: boolean;
    }
  | {
      readonly op: 'hands_shortcut_allow';
      readonly name: string;
      readonly content_sha256: string;
    }
  | { readonly op: 'hands_shortcut_revoke'; readonly name: string }
  | { readonly op: 'hands_shortcut_allowlist' }
  | { readonly op: 'hands_step_preview'; readonly card_id: string; readonly show: boolean }
  | { readonly op: 'hands_batch'; readonly bundle_id: string; readonly snapshot_id: string; readonly steps: readonly Extract<HandVerb, { verb: 'press' | 'set_value' | 'select' }>[]; readonly max_steps?: number; readonly session_id?: string }
  | {
      readonly op: 'hands_verb';
      readonly target?: string | null;
      readonly snapshot_id?: string | null;
      readonly verb: HandVerb;
    }
  | {
      readonly op: 'hands_app_allow';
      readonly bundle_id: string;
      readonly team_id: string;
      readonly electron: boolean;
      readonly allow_browser: boolean;
    }
  | { readonly op: 'hands_app_revoke'; readonly bundle_id: string }
  | { readonly op: 'hands_app_allowlist' }
  | {
      readonly op: 'hands_lease_request';
      readonly bundle_id: string;
      readonly note?: string | null;
    }
  | { readonly op: 'hands_lease_list' }
  | {
      readonly op: 'hands_lease_revoke';
      readonly lease_id?: string | null;
      readonly session_id?: string | null;
      readonly bundle_id?: string | null;
    }
  | { readonly op: 'hands_lease_done'; readonly bundle_id: string }
  | {
      readonly op: 'hands_lease_allow';
      readonly card_id: string;
      readonly read_text: boolean;
    }
  | {
      readonly op: 'hands_step_allow';
      readonly card_id: string;
      readonly remember: boolean;
    }
  | { readonly op: 'hands_mac_apps' }
  | { readonly op: 'hands_mac_app_change'; readonly change: MacAppChange }
  | { readonly op: 'hands_mac_app_icon'; readonly bundle_id: string }
  | { readonly op: 'hands_running_apps' }
  | {
      readonly op: 'hands_card_wait';
      readonly card_id: string;
      readonly wait_ms?: number | null;
      readonly left_ms: number;
    }
  | { readonly op: 'hands_pane_state' }
  | {
      readonly op: 'hands_kill_switch';
      readonly reason?: string | null;
    }
  | { readonly op: 'hands_resume' }
  | {
      readonly op: 'hands_takeover';
      readonly session_id: string;
      readonly bundle_id: string;
    }
  | {
      readonly op: 'hands_hand_back';
      readonly session_id: string;
      readonly bundle_id: string;
    }
  | {
      readonly op: 'hands_handoff_request';
      readonly bundle_id: string;
      readonly reason: string;
      readonly note?: string | null;
    }
  | {
      readonly op: 'hands_sign_in_place';
      readonly session_id: string;
      readonly bundle_id: string;
    }
  | { readonly op: 'hands_clear_sign_in_lock'; readonly bundle_id: string }
  | {
      readonly op: 'hands_fill_request';
      readonly bundle_id: string;
      readonly snapshot_id: string;
      readonly index: number;
      readonly kind: FillKind;
      readonly note?: string | null;
    }
  | {
      readonly op: 'hands_fill_allow';
      readonly card_id: string;
      readonly item: string;
    }
  | {
      readonly op: 'hands_secret_sheet';
      readonly session_id: string;
      readonly bundle_id: string;
    }
  | { readonly op: 'hands_secret_sheet_state'; readonly sheet: string }
  | {
      readonly op: 'hands_code_panel';
      readonly session_id: string;
      readonly bundle_id: string;
      readonly item: string;
    }
  | { readonly op: 'hands_vault_list'; readonly card_id?: string | null }
  | { readonly op: 'hands_vault_remove'; readonly id: string }
  | { readonly op: 'hands_vault_wipe' }
  | { readonly op: 'hands_owner_stop'; readonly caller_key: string }
  | {
      readonly op: 'hands_witness_shot';
      readonly sha: string;
    }
  | {
      readonly op: 'hands_witness_pick';
      readonly bundle_id: string;
      readonly window_id?: number | null;
    }
  | {
      readonly op: 'hands_live_stream_start';
      readonly bundle_id: string;
      readonly window_id?: number | null;
    }
  | {
      readonly op: 'hands_live_stream_stop';
      readonly bundle_id?: string | null;
    }
  | {
      readonly op: 'hands_live_frame';
      readonly bundle_id?: string | null;
    }
  | {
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
    };

export interface SitePlace {
  readonly origin: string;
  readonly before?: string;
  readonly domain: string;
  readonly after?: string;
  readonly idn?: boolean;
}

export interface VerifiedPlace {
  readonly app_name: string;
  readonly bundle_id: string;
  readonly team_id: string;
  readonly signer?: string;
  readonly web?: {
    readonly state: 'ok' | 'http' | 'frame_origin_mismatch' | 'unread';
    readonly site?: SitePlace;
    readonly outer?: SitePlace;
  };
}

export type FillKind = 'password' | 'code';

/** A saved sign-in by name. Its password and the key of its codes never leave the helper. */
export interface VaultItem {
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
}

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
  | {
      readonly type: 'hands_pong';
      readonly protocol_version: number;
    }
  | {
      readonly type: 'hands_status';
      readonly available: boolean;
      readonly helper_version?: string | null;
      readonly granted_apps: readonly string[];
    }
  | {
      readonly type: 'hands_capabilities';
      readonly protocol_version: number;
      readonly ops: readonly string[];
      readonly target?: string | null;
      readonly supported: boolean;
    }
  | {
      readonly type: 'hands_tcc_check';
      readonly warning: boolean;
      readonly held: readonly string[];
      readonly grants: Record<string, unknown>;
    }
  | {
      readonly type: 'hands_job';
      readonly job?: unknown;
    }
  | { readonly type: 'hands_ack' }
  | {
      readonly type: 'hands_bridge_result';
      readonly op: string;
      readonly data: unknown;
    }
  | {
      readonly type: 'hands_bridge_staged';
      readonly card_id: string;
      readonly effect_id: string;
      readonly op: string;
      readonly args_hash: string;
    }
  | {
      readonly type: 'hands_shortcut_allowlist';
      readonly entries: readonly unknown[];
    }
  | { readonly type: 'hands_batch'; readonly steps: readonly ('executed' | 'stopped' | 'not_run' | 'may_have_run')[]; readonly stop_reason: string | null; readonly snapshot: unknown }
  | {
      readonly type: 'hands_verb_result';
      readonly verb: string;
      readonly data: unknown;
    }
  | {
      readonly type: 'hands_app_allowlist';
      readonly entries: readonly unknown[];
    }
  | {
      readonly type: 'hands_mac_apps';
      readonly data: unknown;
    }
  | {
      readonly type: 'hands_lease_requested';
      readonly card_id: string;
      readonly bundle_id: string;
      readonly waiting: string;
    }
  | {
      readonly type: 'hands_lease_list';
      readonly leases: readonly unknown[];
    }
  | {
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
    }
  | {
      readonly type: 'hands_sign_in_place';
      readonly place: VerifiedPlace;
      readonly moved: boolean;
      readonly in_control: boolean;
    }
  | {
      readonly type: 'hands_vault_list';
      readonly items: readonly VaultItem[];
    }
  | {
      readonly type: 'hands_secret_sheet';
      readonly sheet: string;
      readonly state: string;
      readonly item?: VaultItem;
    }
  | {
      readonly type: 'hands_kill_switch';
      readonly leases_ended: number;
      readonly jobs_aborted: number;
      readonly cards_retired: number;
    }
  | {
      readonly type: 'hands_witness_shot';
      readonly png_b64: string;
      readonly content_type: string;
    }
  | {
      readonly type: 'hands_witness_pick';
      readonly bundle_id: string;
      readonly window_title: string;
      readonly png_sha256: string;
      readonly png_b64: string;
      readonly content_type: string;
      readonly width: number;
      readonly height: number;
    }
  | {
      readonly type: 'hands_live_stream_status';
      readonly active: boolean;
      readonly bundle_id?: string | null;
      readonly window_title?: string | null;
      readonly fps: number;
    }
  | {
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
    };

declare const unknownHandsReplyType: unique symbol;

export type UnknownHandsReply = {
  readonly type: typeof unknownHandsReplyType;
  readonly [key: string]: unknown;
};

export type HandsReply = KnownHandsReply | UnknownHandsReply;

export type KnownHandsRefusalCode =
  | 'hands_helper_offline'
  | 'hands_local_only'
  | 'hands_permission_denied'
  | 'hands_app_not_allowed'
  | 'hands_unsupported_op'
  | 'hands_reach_denied'
  | 'hands_shortcut_revoked'
  | 'hands_effect_blocked'
  | 'hands_peer_untrusted'
  | 'hands_app_denied'
  | 'hands_handoff'
  | 'hands_vault_locked';

export type HandsRefusalCode = KnownHandsRefusalCode | (string & {});
