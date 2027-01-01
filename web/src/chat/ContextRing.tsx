// CHAT-USAGE: informational context fill, refreshed only for the visible active conversation.
import { useEffect, useRef, useState, useSyncExternalStore, type CSSProperties } from 'react';
import { busyRetry, type CoreClient, type SessionContext } from '../api';
import { status, type Session } from '../types';
import type { T } from '../i18n';
import { useOlderRemoteChat } from './remoteFallback';

type Entry = { at: number; value: SessionContext | null; live?: boolean; pending?: Promise<SessionContext> };
const REFRESH_MS = 30_000;
const TICK_MIN_MS = REFRESH_MS - 1_000;
const caches = new WeakMap<CoreClient, Map<string, Entry>>();
const rounded = (n: number) => n >= 1_000_000 ? `${Math.round(n / 100_000) / 10}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n);

export function contextFillPercent(value: Extract<SessionContext, { type: 'session_context' }>): number {
  if (typeof value.used_percentage === 'number' && Number.isFinite(value.used_percentage)) {
    return Math.min(Math.max(value.used_percentage, 0), 100);
  }
  return (Math.min(value.used, value.window) / value.window) * 100;
}

/** The scale of the number people read. Claude's own percent runs up to the point where it compacts, which is before the
 *  whole window; `limit` is that point, computed from it, so it is only about right, and left out when it is close to the
 *  whole window or cannot be computed (0). An agent that reports no such percent is counted on the whole window. */
export function contextScale(value: Extract<SessionContext, { type: 'session_context' }>): { pct: number; limit?: number } {
  const pct = contextFillPercent(value);
  const limit = Number.isFinite(value.used_percentage) && pct > 0 ? value.used / (pct / 100) : 0;
  return limit > 0 && limit < value.window * 0.95 ? { pct, limit } : { pct };
}

function readContext(core: CoreClient, id: string, mode: 'view' | 'ended' | 'tick', deliver: (value: SessionContext | null) => void) {
  let cache = caches.get(core);
  if (!cache) { cache = new Map(); caches.set(core, cache); }
  let entry = cache.get(id);
  // Nothing kept (forgetContext, or its first new read still runs): what is on the screen stays until the answer comes.
  if (entry?.value) deliver(entry.value);
  // B15 (ticket 991): a value still unknown is read again at a turn end inside the 30 s bound: a new session's first turn
  // writes the transcript that names its model, and a quick first turn left the model chip without it.
  // A turn end after a mid-turn tick also reads once so the resting ring shows the final post-turn fill.
  const staleMs = mode === 'tick' ? TICK_MIN_MS : REFRESH_MS;
  const ended = mode === 'ended';
  if (!entry || (!entry.pending && (Date.now() - entry.at >= staleMs || (ended && (entry.live || (entry.value ?? { type: 'unknown' }).type === 'unknown'))))) {
    // Keep every recent session's timestamp so switching many tabs cannot bypass the 30-second bound.
    for (const [key, old] of cache) if (key !== id && !old.pending && Date.now() - old.at >= REFRESH_MS) cache.delete(key);
    entry = { at: Date.now(), value: entry?.value ?? null, live: mode === 'tick' };
    cache.set(id, entry);
    const saved = entry;
    // The window's connect can fill the core's job places: a refusal is no reading, and kept it hid the ring for 30 s.
    saved.pending = busyRetry(() => core.sessionContext(id)).catch(() => ({ type: 'unknown' as const })).then((value) => {
      saved.value = value;
      saved.pending = undefined;
      // Codex look w16: newest last, at most 500 sessions kept (a long day of opened chats must not grow it forever).
      // v11-A-S3-5: a read that cannot tell (a core restarting, a dropped socket) keeps what the agent last reported.
      const known = value.type !== 'unknown' ? value : reported.get(id);
      reported.delete(id);
      if (known) reported.set(id, known);
      if (reported.size > 500) reported.delete(reported.keys().next().value!);
      heard.forEach((f) => f());
      return value;
    });
  }
  entry.pending?.then(deliver);
}

// Ticket 994: the model a session's agent reported, for a level chip whose slot leaves the model to the agent
// ("Default · Opus 5.5"), and the effort it ran at (look v9 S2-6: "effort high", "Opus · high", not "effort default").
// Known once this session's context was read (it is the visible conversation's read); kept by id for the tree's rows.
const heard = new Set<() => void>();
const hear = (f: () => void) => (heard.add(f), () => void heard.delete(f));
const reported = new Map<string, SessionContext>();
export function readReported(id: string | undefined, part: 'model' | 'effort'): string {
  const value = id ? reported.get(id) : undefined;
  return value && value.type !== 'unknown' ? (value[part] ?? '') : '';
}
export function useReported(id: string | undefined, part: 'model' | 'effort'): string {
  const get = () => readReported(id, part);
  // The same getter as the server snapshot: a row rendered to a string (a11y-names) threw without one.
  return useSyncExternalStore(hear, get, get);
}

/** Ticket 1059: drops this session's cached read, so the next view of it reads the core again (after a /context). */
export function forgetContext(core: CoreClient, id: string) {
  caches.get(core)?.delete(id);
}

export const readsContext = (s: Session) => s.kind === 'claude' || s.kind === 'codex' || s.kind === 'acp';

/** The context read for the visible active conversation; B15 (ticket 991): the composer's model chip reads its `model` too.
 *  `opened`: a place that shows more of it opens, which reads again when the last read is old enough. */
export function useSessionContext(core: CoreClient, session: Session | null, active: boolean, connected: boolean, opened = false): SessionContext | null {
  const [visible, setVisible] = useState(document.visibilityState === 'visible');
  const [result, setResult] = useState<{ id: string; value: SessionContext | null } | null>(null);
  const current = useRef<{ core: CoreClient; id: string | undefined } | null>(null);
  const before = useRef<{ id: string | undefined; eligible: boolean; working: boolean; opened: boolean } | null>(null);
  const id = session?.id;
  const olderRemote = useOlderRemoteChat(id);
  const supported = !!session && !olderRemote && readsContext(session);
  const eligible = supported && active && connected && visible;
  const activity = session ? status(session) : null;
  const working = activity === 'working';
  useEffect(() => {
    const change = () => setVisible(document.visibilityState === 'visible');
    document.addEventListener('visibilitychange', change);
    return () => document.removeEventListener('visibilitychange', change);
  }, []);
  useEffect(() => {
    current.current = { core, id };
    return () => { current.current = null; };
  }, [core, id]);
  useEffect(() => {
    const previous = before.current;
    before.current = { id, eligible, working, opened };
    if (!id || !eligible) return;
    if (previous?.id === id && previous.eligible && (!opened || previous.opened) && !(previous.working && (activity === 'idle' || activity === 'waiting'))) return;
    const mode = previous?.id === id && previous.working && !working ? 'ended' : 'view';
    readContext(core, id, mode, (value) => {
      if (current.current?.core === core && current.current.id === id) setResult({ id, value });
    });
  }, [core, id, eligible, activity, working, opened]);
  useEffect(() => {
    if (!id || !eligible || !working) return;
    const timer = window.setInterval(() => {
      readContext(core, id, 'tick', (value) => {
        if (current.current?.core === core && current.current.id === id) setResult({ id, value });
      });
    }, REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [core, id, eligible, working]);
  return supported && active && result && result.id === id ? result.value : null;
}

/** `onOpen`: the ring is a button that shows the Inspector's Context section (the composer's ring). */
export function ContextRing({ value, t, onOpen }: { value: SessionContext | null; t: T; onOpen?: () => void }) {
  if (value?.type !== 'session_context' || value.window <= 0 || value.used < 0 || value.used > value.window) return null;
  const label = t('chat.context', { used: rounded(value.used), window: rounded(value.window) });
  const ring = <span className="context-ring" role="img" title={label} aria-label={label} style={{ '--context-fill': `${contextFillPercent(value)}%` } as CSSProperties} />;
  return onOpen ? (
    <button type="button" className="context-ring-btn" aria-label={t('inspector.contextOpen', { context: label })} onClick={onOpen}>
      {ring}
    </button>
  ) : (
    ring
  );
}
