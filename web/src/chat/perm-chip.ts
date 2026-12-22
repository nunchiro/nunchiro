// CHAT-PERMCHIP: when the permission-mode chip shows and when a click is allowed (the core re-checks every press).
// CHAT-MODELIST (ticket 285): the rows of the mode list. Order is least to most access, as Orca's picker orders its
// permission modes (MIT, orca-src/orca/src/shared/agent-chat-permission-mode.ts `AGENT_CHAT_PERMISSION_MODES`).
import { asks, type CanonicalMode, type Session } from '../types';

/** Running Claude sessions (local or remote over the owner's SSH relay). */
export const chipShown = (s: Session | null): s is Session => !!s && s.kind === 'claude' && s.state === 'running';

/** Ticket 991 (B6 chip): Codex's modes by the core's names (`permission_mode` of a Codex session: the stored choice its
 *  start applied), each under the words Settings > Providers lists it with. */
export const CODEX_MODES = { own: 'agents.new.permOwn', ask: 'agents.new.permAsk', auto: 'mode.auto', 'full-access': 'agents.new.permYolo' } as const;
export type CodexMode = keyof typeof CODEX_MODES;

/** The mode a running Codex session (local or remote) was started in, or none: an older row, a start whose own arguments
 *  stated the permission, or one the owner did not make. Shown read-only: Nunchiro cannot change it in a running session. */
export const codexMode = (s: Session | null): CodexMode | null =>
  s && s.kind === 'codex' && s.state === 'running' && s.permission_mode && Object.hasOwn(CODEX_MODES, s.permission_mode) ? (s.permission_mode as CodexMode) : null;

/** A press needs the composer: not while the agent works, a decision waits, or the last press is in flight. */
export const chipDisabled = (s: Session, connected: boolean, busy: boolean) => !connected || busy || s.attention.working || asks(s.pending).length > 0;

/** Claude's footer names, as the core reads them (`permission_mode`); the list shows each under a window name. */
export const MODES = ['manual', 'accept edits', 'plan', 'auto', 'bypass permissions'] as const;
export type Mode = (typeof MODES)[number];
export const SKIP: Mode = 'bypass permissions';
export const isSkip = (mode?: string) => mode === SKIP;

/** Translates a core-derived `CanonicalMode` into its i18n key (single source of truth in core `caps::canonical`). */
export const CANONICAL_KEYS: Record<CanonicalMode, 'mode.manual' | 'mode.accept edits' | 'mode.plan' | 'mode.auto' | 'mode.bypass permissions'> = {
  manual: 'mode.manual',
  'accept-edits': 'mode.accept edits',
  plan: 'mode.plan',
  auto: 'mode.auto',
  'full-access': 'mode.bypass permissions',
};

export interface ModeRow {
  mode: Mode;
  current: boolean;
  /** Listed but not pickable: the reason is a catalogue key. */
  disabled?: 'mode.skipUnavailable' | 'mode.skipDisabled' | 'mode.skipSetting' | 'mode.skipLocked';
}

/** The live footer wins. Core preserves the canonical mode while the footer is absent.
 * With neither source available the menu has no checkmark. */
function currentMode(s: Session) {
  if (s.permission_mode) return s.permission_mode;
  if (s.canonical_mode) return MODES.find((m) => `mode.${m}` === CANONICAL_KEYS[s.canonical_mode!]);
}

/** Only the label can fall back to the last mode while a turn or dialog obscures the footer. */
export function displayedMode(s: Session, cached?: string) {
  return currentMode(s) ?? (s.attention.working || asks(s.pending).length ? cached : undefined);
}

/** Every mode of a Claude session, current marked. Full access goes last and is disabled when this session's
 *  Shift+Tab cycle does not contain it, Claude's settings turn it off, or synced `Allow Full access` is off. */
export function modeRows(s: Session): ModeRow[] {
  const skip = s.mode_state?.skip ?? 'unavailable';
  const current = currentMode(s);
  return MODES.map((mode) => ({
    mode,
    current: current === mode,
    disabled:
      mode !== SKIP || s.permission_mode === SKIP || skip === 'available'
        ? undefined
        : skip === 'locked'
          ? 'mode.skipLocked'
          : skip === 'disabled'
            ? 'mode.skipDisabled'
            : skip === 'needs_setting'
              ? 'mode.skipSetting'
              : 'mode.skipUnavailable',
  }));
}

export interface AcpModeRow {
  canonical: CanonicalMode;
  current: boolean;
  live: boolean;
  appliesAfterRestart: boolean;
  pendingRestart: boolean;
  disabled?: 'mode.skipUnavailable' | 'mode.skipLocked';
}

/** Running local ACP sessions that report canonical mode capabilities (`mode_state.available`). */
export const acpChipShown = (s: Session | null): boolean =>
  !!s && s.kind === 'acp' && s.state === 'running' && !s.machine && (s.mode_state?.available?.length ?? 0) > 0;

/** Canonical mode rows for a running ACP session, marking live-switchable vs launch-only (`Applies after restart`). */
export function acpModeRows(s: Session): AcpModeRow[] {
  const skip = s.mode_state?.skip ?? 'unavailable';
  const pending = s.mode_state?.pending_restart_mode;
  return (s.mode_state?.available ?? []).map((opt) => ({
    canonical: opt.canonical,
    current: s.canonical_mode === opt.canonical,
    live: opt.live,
    appliesAfterRestart: !!opt.applies_after_restart,
    pendingRestart: pending === opt.canonical,
    disabled:
      opt.canonical !== 'full-access'
        ? undefined
        : skip === 'locked'
          ? 'mode.skipLocked'
          : s.canonical_mode === 'full-access' || skip === 'available'
            ? undefined
            : 'mode.skipUnavailable',
  }));
}


