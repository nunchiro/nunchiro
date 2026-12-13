// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/hands.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire hands_ts_is_current

export const HANDS_PROTOCOL_VERSION = 1 as const;

export const HANDS_OPS = [
  'hands_ping',
  'hands_status',
  'hands_capabilities',
] as const;

export type HandsOp = 'hands_ping' | 'hands_status' | 'hands_capabilities';

export type HandsReq =
  | { readonly op: 'hands_ping' }
  | { readonly op: 'hands_status' }
  | { readonly op: 'hands_capabilities'; readonly target?: string | null };

export interface UnknownWireVariant {
  readonly kind: string;
  readonly raw: unknown;
}

export type HandsReply =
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
      readonly type: string;
      readonly [key: string]: unknown;
    };

export type KnownHandsRefusalCode =
  | 'hands_helper_offline'
  | 'hands_local_only'
  | 'hands_permission_denied'
  | 'hands_app_not_allowed'
  | 'hands_unsupported_op';

export type HandsRefusalCode =
  | KnownHandsRefusalCode
  | { readonly kind: string; readonly raw: unknown };
