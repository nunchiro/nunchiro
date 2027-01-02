// Forward-compatible typed refusal parsing and WebSocket response envelope decoding (ADR 0004).
// Mirrors `crates/nunchiro-wire/src/refusal.rs` and `crates/nunchiro-wire/src/hands.rs`.
import type { KnownHandsRefusalCode } from './hands.gen';

export type RemoteRefusalCode =
  | 'offline'
  | 'unsupported_version'
  | 'project_not_allowed'
  | 'approval_required'
  | 'capacity_full'
  | 'read_only_link'
  | 'local_only'
  | 'no_ready_machine'
  | 'needs_unmet'
  | 'start_outcome_unknown';

export type CoreRefusalCode =
  | 'uncertain'
  | 'agent_ended'
  | 'no_interrupt'
  | 'agent_blocked'
  | 'step_stale'
  | 'caps_escalation_denied'
  | 'profile_revoked'
  | 'reach_denied'
  | 'outward_approval_required'
  | 'core_stopping'
  | 'core_quitting'
  | 'core_busy'
  | 'too_many_requests'
  | 'malformed_request'
  | 'session_not_found'
  | 'screen_not_current'
  | 'worktree_busy'
  | 'screen_redrawing'
  | 'trust_window_only'
  | 'own_account_only'
  | 'no_teammate'
  | 'may_have_run'
  | 'search_canceled'
  | 'unsupported_operation'
  | 'project_not_registered';

export type KnownRefusalCode = RemoteRefusalCode | KnownHandsRefusalCode | CoreRefusalCode;
export type WireRefusalCode = KnownRefusalCode | (string & {});

export interface WsRefusal {
  code: WireRefusalCode;
  params: Record<string, unknown>;
}

export const REMOTE_REFUSAL_CODES: readonly RemoteRefusalCode[] = [
  'offline',
  'unsupported_version',
  'project_not_allowed',
  'approval_required',
  'capacity_full',
  'read_only_link',
  'local_only',
  'no_ready_machine',
  'needs_unmet',
  'start_outcome_unknown',
];

export const HANDS_REFUSAL_CODES: readonly KnownHandsRefusalCode[] = [
  'hands_helper_offline',
  'hands_local_only',
  'hands_permission_denied',
  'hands_app_not_allowed',
  'hands_unsupported_op',
  'hands_reach_denied',
  'hands_shortcut_revoked',
  'hands_effect_blocked',
  'hands_peer_untrusted',
  'hands_app_denied',
  'hands_handoff',
  'hands_vault_locked',
];

export const CORE_REFUSAL_CODES: readonly CoreRefusalCode[] = [
  'uncertain',
  'agent_ended',
  'no_interrupt',
  'agent_blocked',
  'step_stale',
  'caps_escalation_denied',
  'profile_revoked',
  'reach_denied',
  'outward_approval_required',
  'core_stopping',
  'core_quitting',
  'core_busy',
  'too_many_requests',
  'malformed_request',
  'session_not_found',
  'screen_not_current',
  'worktree_busy',
  'screen_redrawing',
  'trust_window_only',
  'own_account_only',
  'no_teammate',
  'may_have_run',
  'search_canceled',
  'unsupported_operation',
  'project_not_registered',
];

const KNOWN_CODE_SET = new Set<string>([
  ...REMOTE_REFUSAL_CODES,
  ...HANDS_REFUSAL_CODES,
  ...CORE_REFUSAL_CODES,
]);

const REMOTE_CODE_SET = new Set<string>(REMOTE_REFUSAL_CODES);

const LEGACY_EXACT_MAP = new Map<string, CoreRefusalCode>([
  ['agent_blocked', 'agent_blocked'],
  ['core is stopping; request not served', 'core_stopping'],
  ['core is quitting; request not served', 'core_quitting'],
  ['core is busy; not exiting', 'core_busy'],
  ['too many requests in flight; try again', 'too_many_requests'],
  ['malformed request', 'malformed_request'],
  ['session not found', 'session_not_found'],
  ['screen not current, try again', 'screen_not_current'],
  ['worktree operation in progress', 'worktree_busy'],
  ['decision is redrawing after a resize; answer again', 'screen_redrawing'],
  ['trust this folder in the Nunchiro window', 'trust_window_only'],
  ['a session can start sessions only on its own account', 'own_account_only'],
  ['Nunchiro Hands took this job but did not reply in time; outcome is unknown', 'may_have_run'],
  ['search canceled', 'search_canceled'],
  ['unknown task operation', 'unsupported_operation'],
  ['choose a registered project', 'project_not_registered'],
]);

export function isRemoteRefusalCode(code: string): code is RemoteRefusalCode {
  return REMOTE_CODE_SET.has(code);
}

export function isKnownRefusalCode(code: string): code is KnownRefusalCode {
  return KNOWN_CODE_SET.has(code);
}

/** Parse an exact leading `<code>: ` prefix (or canonical legacy wire wording from an older core). */
export function parseWireRefusalCode(message: string): KnownRefusalCode | null {
  if (message.startsWith('hands_handoff: may_have_run:')) return 'may_have_run';
  for (const code of KNOWN_CODE_SET) {
    if (message.startsWith(`${code}: `)) return code as KnownRefusalCode;
  }
  const exact = LEGACY_EXACT_MAP.get(message);
  if (exact) return exact;
  if (message.startsWith('no teammate ')) return 'no_teammate';
  return null;
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

/** Parse the optional WebSocket sibling `refusal: { code, params }` (preserving unknown future codes). */
export function parseWsRefusalSibling(raw: unknown): WsRefusal | null {
  if (!isPlainObject(raw)) return null;
  let code: string | null = null;
  if (typeof raw.code === 'string' && raw.code.length > 0) {
    code = raw.code;
  } else if (isPlainObject(raw.code)) {
    const kind = raw.code.kind ?? raw.code.code;
    if (typeof kind === 'string' && kind.length > 0) code = kind;
  }
  if (!code) return null;
  const params = isPlainObject(raw.params) ? { ...raw.params } : {};
  return { code, params };
}

export type ParsedWsResponse =
  | { kind: 'ok'; value: unknown }
  | { kind: 'err'; raw: string; code: WireRefusalCode | null; params: Record<string, unknown>; hasExplicitRefusal: boolean }
  | { kind: 'invalid' };

/** Decode a WebSocket reply frame (`{ id, response, refusal? }`): when `refusal` is present on the
 *  frame, trusts it exclusively (failing closed with `code: null` if malformed, never scraping
 *  `response.Err`); falls back to string prefix / legacy parsing only when `refusal` is absent. */
export function parseWsResponse(msg: Record<string, unknown>): ParsedWsResponse {
  const response = msg.response;
  if (!isPlainObject(response)) return { kind: 'invalid' };
  if ('Ok' in response) return { kind: 'ok', value: response.Ok };
  if ('Err' in response) {
    const raw = String(response.Err);
    if (msg.refusal !== undefined) {
      const sibling = parseWsRefusalSibling(msg.refusal);
      if (sibling) return { kind: 'err', raw, code: sibling.code, params: sibling.params, hasExplicitRefusal: true };
      return { kind: 'err', raw, code: null, params: {}, hasExplicitRefusal: true };
    }
    return { kind: 'err', raw, code: parseWireRefusalCode(raw), params: {}, hasExplicitRefusal: false };
  }
  return { kind: 'invalid' };
}
