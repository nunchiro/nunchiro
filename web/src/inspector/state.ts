// The Inspector's state line: one line, the most urgent state that is true, with the reason the core itself gives. Pure, so
// the order is read in one place. The word for a state is the one the tree and the tab use (`statusKey`). A state without a known reason has no second line; it never guesses one.
import { agentName } from '../chat/conversation';
import { causeText } from '../chat/problemCause';
import { resetTime } from '../chat/LimitBand';
import type { Key } from '../i18n';
import type { MarkState } from '../tree/RowIcon';
import type { T } from '../tree/state';
import { agentState, asks, status, statusKey, type Session } from '../types';
import { sessionRow } from './rows';

export type StateMark = MarkState | 'held' | 'limit';
export interface StateView {
  mark: StateMark;
  title: string;
  /** How long it has been so; absent when the core sent no time. */
  ms?: number;
  why?: string;
  act?: { decide: string } | 'chat' | 'message';
}

/** Why something holds a queued message. A message that waits for the running turn only (`turn`) is ordinary work. */
const HOLDS = ['typing', 'direct', 'terminal_text', 'later', 'attached', 'stuck'];

/** "3 workers running, 1 needs you", from the core's own counts; undefined with none. */
function team(t: T, s: Session, lead: boolean): string | undefined {
  const { running = 0, needs_you = 0, failed = 0 } = s.children ?? {};
  const n = (kind: 'worker' | 'agent' | 'needs', count: number) => t(`mw.ready.${kind}.${count === 1 ? 'one' : 'other'}`, { n: count });
  return [running && n(lead ? 'worker' : 'agent', running), needs_you && n('needs', needs_you), failed && t('mw.ready.failed', { n: failed })].filter(Boolean).join(', ') || undefined;
}

/** `first`: this window holds the first message until the agent shows its input box (chat/held.ts). */
export function stateView(t: T, s: Session, now: number, { lead, first }: { lead: boolean; first: boolean }): StateView {
  const row = sessionRow(s, now);
  const st = status(s);
  if (st === 'waiting') {
    const open = asks(s.pending);
    return { mark: 'need', title: t('palette.state.you'), ms: row.ms, ...(open.length ? { why: open.length === 1 ? t('inspector.questionOne') : t('inspector.questionN', { n: open.length }), act: { decide: open[0].id } } : {}) };
  }
  if (st === 'limited') return { mark: 'limit', title: t('limit.reached', { time: resetTime(s.limit!.until) }) };
  if (st === 'failed') {
    const name = s.kind === 'shell' ? null : agentName(s.kind, s.acp_agent);
    const why = s.problem && causeText(t, s.problem, { name, program: s.kind === 'claude' || s.kind === 'codex' ? s.kind : null, machine: s.machine });
    return { mark: 'fail', title: t(statusKey(s)), ms: row.ms, why, act: 'chat' };
  }
  if (agentState(s) !== 'running') {
    const at = s.ended_at ?? s.closed_at;
    return { mark: 'done', title: t(statusKey(s)), ms: at && now - at };
  }
  const held = (s.send_queue ?? []).filter((r) => r.status === 'queued' && HOLDS.includes(s.send_waits?.[r.id] ?? ''));
  const n = held.length + (first ? 1 : 0);
  if (n) return { mark: 'held', title: n === 1 ? t('inspector.messageOne') : t('inspector.messageN', { n }), ms: held.length ? now - Math.min(...held.map((r) => r.at)) : undefined, why: held.length ? t(`knock.why.${s.send_waits![held[0].id]}` as Key) : undefined, act: 'message' };
  if (st === 'working') return { mark: 'work', title: t(statusKey(s)), ms: row.ms, why: team(t, s, lead) };
  // Only this Mac's core is known to send its counts: an older one on another Mac may have workers and say nothing.
  return { mark: 'idle', title: t(statusKey(s)), ms: row.ms, why: team(t, s, lead) ?? (lead && !s.machine ? t('inspector.noWorker') : undefined) };
}
