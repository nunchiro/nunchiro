// The start screen's composer (no tab in front): its words start a session and go in as that session's first prompt.
// The core keeps a prompt typed at an agent's start question (folder trust) until it is answered, and drops it when the
// session ends first, so the window keeps the words too until then and puts them back.
import { useEffect, useSyncExternalStore } from 'react';
import { CoreRefusal, type CoreClient } from '../api';
import { getDraft, setDraft } from '../composer-drafts';
import { errorNote, heldNote, notePlain, rawError, type Note } from '../errors';
import type { T } from '../i18n';
import { askNew, quickStart, type QuickKind } from '../NewSession';
import { agentOff } from '../settings/agents/newDefaults';
import { agentState, type Session } from '../types';
import { agentName } from './conversation';
import { holdText } from './held';
import { GATE } from './useComposerSend';

/** The start screen's draft (composer-drafts.ts); no session has this id. */
const DRAFT = '@landing';
/** Prompts the core still holds; stored, so a reload behind the trust question keeps the words. */
const KEY = 'nunchiro.composer.landing.v1';
type Held = { id: string; send: string; text: string; seen?: boolean };

const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
let busy = false;
const isAcp = (k: QuickKind): k is `acp:${string}` => k.startsWith('acp:');

const load = (): Held[] => {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown;
    return Array.isArray(raw) ? (raw as Held[]).filter((h) => typeof h?.id === 'string' && typeof h.text === 'string') : [];
  } catch {
    return [];
  }
};
const save = (rows: Held[]) => {
  try {
    localStorage.setItem(KEY, JSON.stringify(rows.slice(-10)));
  } catch {
    /* blocked storage: a reload behind the question then loses the words */
  }
};

export const setLanding = (text: string) => (setDraft(DRAFT, text), emit());
export const useLandingDraft = () => useSyncExternalStore(subscribe, () => getDraft(DRAFT));
export const useLandingBusy = () => useSyncExternalStore(subscribe, () => busy);
/** The owner took the held prompt back with its Cancel: its words are in that session's box now. */
export const forgetPrompt = (send: string) => save(load().filter((h) => h.send !== send));

type Start = { core: CoreClient; ordered: Session[]; kind: QuickKind; open: (s: Session) => void; setNote: (note: Note) => void; t: T };

/** Starts a session in `project` and sends the draft to it. The draft goes only once a session has the words. */
export async function startFromLanding(d: Start, project: string, anyway = false): Promise<void> {
  const text = getDraft(DRAFT);
  if (busy || !text.trim()) return;
  busy = true;
  emit();
  try {
    let s: Session | undefined;
    try {
      s = await quickStart(d.core, d.ordered, null, d.kind, project, anyway);
    } catch (e) {
      const agent = isAcp(d.kind) ? agentName('acp', d.kind.slice(4)) : agentName(d.kind);
      d.setNote(heldNote(d.t, e, agent, () => void startFromLanding(d, project, true)) ?? errorNote(d.t('composer.backgroundFailed', { error: notePlain(d.t, e) }), e));
      return;
    }
    // Nothing started: with the agent off, New tab says which are (an unapproved ACP default opens it by itself).
    if (!s) return void (agentOff(d.kind) && askNew(project));
    try {
      const reply = (await d.core.agentPrompt(s.id, text)) as { send?: { id: string; status: string } };
      if (reply.send?.status === 'queued') save([...load(), { id: s.id, send: reply.send.id, text }]);
    } catch (e) {
      // A screen not settled yet refuses before writing: the words wait as a first message does (held.ts).
      if (e instanceof CoreRefusal && GATE.test(rawError(e))) holdText(s.id, text);
      else {
        setDraft(s.id, text); // the new session's own box takes what its prompt did not
        d.setNote(errorNote(d.t('composer.queue.notSent', { error: notePlain(d.t, e) }), e));
      }
    }
    setLanding('');
    d.open(s);
  } finally {
    busy = false;
    emit();
  }
}

/** A held prompt whose session ended before the agent took it: back to the start screen, and its dead tab closes. */
export function useLandingReturn(sessions: Session[], ready: boolean, active: string | null, close: (id: string) => void, setNote: (note: Note) => void, t: T) {
  useEffect(() => {
    if (!ready) return;
    const rows = load();
    if (!rows.length) return;
    const lost: Held[] = [];
    const kept = rows.filter((h) => {
      const s = sessions.find((x) => x.id === h.id) as (Session & { send_log?: { id: string; status: string }[] }) | undefined;
      const row = s && [...(s.send_queue ?? []), ...(s.send_log ?? [])].find((r) => r.id === h.send);
      if (row) h.seen = true;
      if (row?.status === 'delivered' || row?.status === 'failed') return false;
      // A session this window has not yet seen with the row may be missing from an older snapshot.
      if (s ? agentState(s) === 'running' : !h.seen) return true;
      lost.push(h);
      return false;
    });
    save(kept);
    for (const h of lost) {
      const now = getDraft(DRAFT);
      setLanding(now ? `${h.text}\n${now}` : h.text);
      setNote(t('composer.landing.lost'));
      if (active === h.id) close(h.id);
    }
  }, [sessions, ready]); // eslint-disable-line react-hooks/exhaustive-deps
}
