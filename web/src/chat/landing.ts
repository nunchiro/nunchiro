// The start screen's composer (no tab in front): its words start a session and go in as that session's first prompt.
// The core keeps a prompt typed at an agent's start question (folder trust) until it is answered, and drops it when the
// session ends first, so the window keeps the words too until then and puts them back.
import { useEffect, useSyncExternalStore } from 'react';
import { CoreRefusal, type CoreClient } from '../api';
import { getDraft, setDraft } from '../composer-drafts';
import { errorNote, heldNote, notePlain, rawError, type Note } from '../errors';
import { withoutEnvValues } from '../features/pasted-server';
import type { T } from '../i18n';
import { askNew, quickStart, type QuickKind, type StartPicks } from '../NewSession';
import type { Pick } from '../picker/catalog';
import { agentOff } from '../settings/agents/newDefaults';
import { sessionName } from '../Sidebar';
import { makeWorktree, setupGate } from '../tree/setupGate';
import { agentState, type Session } from '../types';
import { agentName } from './conversation';
import { holdText } from './held';
import type { Mode } from './perm-chip';
import { GATE } from './useComposerSend';

/** The start screen's draft (composer-drafts.ts); no session has this id. */
const DRAFT = '@landing';
/** Prompts the core still holds; stored, so a reload behind the trust question keeps the words. */
const KEY = 'nunchiro.composer.landing.v1';
type Held = { id: string; send: string; text: string; at: number; seen?: boolean; cut?: number };
/** A session that no snapshot has shown for this long is gone: its words are not kept for ever. */
const UNSEEN_MS = 24 * 60 * 60_000;
/** The core cancels an ending session's row up to 300 ms before it shows the agent ended (refresh.rs ENDED_MARK_WAIT),
 *  so a cancel younger than this may be the end's own. */
const CUT_MS = 5_000;
/** Retries of a send the core refused before writing, each 150 ms longer than the last. */
const GATE_RETRIES = 4;

const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
let busy = false;
const isAcp = (k: QuickKind): k is `acp:${string}` => k.startsWith('acp:');

// Memory first, as composer-drafts.ts: blocked storage loses the words only on a reload, and env values stay in memory.
let mem: Held[] | undefined;
const load = (): Held[] => {
  if (mem) return mem;
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? '[]') as unknown;
    mem = Array.isArray(raw) ? (raw as Held[]).filter((h) => typeof h?.id === 'string' && typeof h.text === 'string') : [];
  } catch {
    mem = [];
  }
  return mem;
};
const save = (rows: Held[]) => {
  mem = rows.slice(-10);
  try {
    localStorage.setItem(KEY, JSON.stringify(mem.map((h) => ({ ...h, text: withoutEnvValues(h.text) }))));
  } catch {
    /* quota or blocked storage */
  }
};

export const setLanding = (text: string) => (setDraft(DRAFT, text), emit());
export const useLandingDraft = () => useSyncExternalStore(subscribe, () => getDraft(DRAFT));
export const useLandingBusy = () => useSyncExternalStore(subscribe, () => busy);
/** The owner took the held prompt back with its Cancel: its words are in that session's box now. */
export const forgetPrompt = (send: string) => save(load().filter((h) => h.send !== send));

/** What the start screen's chips say for the next start, kept while another tab is in front. Absent: the default. */
export type LandingPicks = {
  /** Picked while `over` was the tree's selected project: another selection there takes the start screen with it. */
  project?: { path: string; over: string | null };
  /** An agent the owner picked. Absent: the default, which Settings may change. */
  kind?: QuickKind;
  /** The agent `model`, `effort` and `mode` were picked for. */
  for?: QuickKind;
  model?: Pick;
  effort?: Pick;
  mode?: Mode;
};
let picks: LandingPicks = {};
export const pickLanding = (next: LandingPicks) => {
  // A pick for another agent starts over: the last agent's model, level and mode are not this one's.
  const other = next.for && next.for !== picks.for ? { model: undefined, effort: undefined, mode: undefined } : {};
  picks = { ...picks, ...other, ...next };
  emit();
};
export const useLandingPicks = () => useSyncExternalStore(subscribe, () => picks);

/** A worktree made for a start that then failed: the next press starts in it instead of making a second one. */
let made: { project: string; path: string } | undefined;

type Start = { core: CoreClient; ordered: Session[]; kind: QuickKind; picked?: StartPicks; /** Read again right before the start; false stops it, with why said. */ check?: () => Promise<boolean>; worktree?: boolean; onWorktree?: (path: string) => void; open: (s: Session) => void; setNote: (note: Note) => void; t: T };

/** The new worktree a start of `project` runs in, once its setup scripts let an agent start; else none, with why said. */
async function worktreeFor(d: Start, project: string) {
  const reuse = made?.project === project && (await d.core.worktree({ operation: 'list', project })).worktrees?.some((w) => w.path === made?.path);
  if (!reuse) {
    made = { project, path: await makeWorktree(d.core, project) };
    d.onWorktree?.(made.path);
  }
  const at = made!.path;
  return (await setupGate(d.core, at, () => d.setNote(d.t('setupScripts.agentLeft')))) ? at : undefined;
}

/** A screen not settled yet refuses before writing: a few retries get the words into the core's queue, tracked here. */
export async function firstPrompt(core: CoreClient, s: Session, text: string) {
  for (let tried = 1; ; tried++) {
    try {
      return (await core.agentPrompt(s.id, text, s.machine)) as { send?: { id: string; status: string } };
    } catch (e) {
      if (tried > GATE_RETRIES || !gated(e)) throw e;
      await new Promise((r) => setTimeout(r, 150 * tried));
    }
  }
}
export const gated = (e: unknown) => e instanceof CoreRefusal && GATE.test(rawError(e));

/** Starts a session in `project` and sends the draft to it. The draft goes only once a session has the words. */
export async function startFromLanding(d: Start, project: string, anyway = false): Promise<void> {
  const text = getDraft(DRAFT);
  if (busy || !text.trim()) return;
  busy = true;
  emit();
  try {
    let s: Session | undefined;
    try {
      if (d.check && !(await d.check())) return;
      const folder = d.worktree ? await worktreeFor(d, project) : undefined;
      if (d.worktree && !folder) return;
      s = await quickStart(d.core, d.ordered, null, d.kind, project, anyway, false, { ...d.picked, folder });
    } catch (e) {
      const agent = isAcp(d.kind) ? agentName('acp', d.kind.slice(4)) : agentName(d.kind);
      d.setNote(heldNote(d.t, e, agent, () => void startFromLanding(d, project, true)) ?? errorNote(d.t('composer.backgroundFailed', { error: notePlain(d.t, e) }), e));
      return;
    }
    // Nothing started: with the agent off, New tab says which are (an unapproved ACP default opens it by itself).
    if (!s) return void (agentOff(d.kind) && askNew(project));
    // The picks were for this start: the next one begins at the defaults again (a mode never carries over).
    made = undefined;
    picks = {};
    try {
      const reply = await firstPrompt(d.core, s, text);
      if (reply.send?.status === 'queued') save([...load(), { id: s.id, send: reply.send.id, text, at: Date.now() }]);
    } catch (e) {
      // Still not settled: the words wait as a first message does (held.ts).
      if (gated(e)) holdText(s.id, text);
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

/** A held prompt the agent did not take. Session ended: back to the start screen, and its dead tab closes. Still
 *  running: back to that session's box. */
export function useLandingReturn(sessions: Session[], ready: boolean, close: (ids: string[]) => void, toBox: (id: string, text: string) => void, setNote: (note: Note) => void, t: T) {
  useEffect(() => {
    if (!ready) return;
    const rows = load();
    if (!rows.length) return;
    const lost: Held[] = [];
    const unsent: [Held, Session][] = [];
    let changed = false;
    const kept = rows.filter((h) => {
      const s = sessions.find((x) => x.id === h.id) as (Session & { send_log?: { id: string; status: string }[] }) | undefined;
      const row = s && [...(s.send_queue ?? []), ...(s.send_log ?? [])].find((r) => r.id === h.send);
      if (row && !h.seen) changed = h.seen = true;
      if (row?.status === 'delivered') return false;
      if (row?.status === 'canceled') {
        // One that has stood past CUT_MS was someone taking the words back: never put back, also not at a later end.
        if (h.cut === undefined) changed = !!(h.cut = Date.now());
        else if (Date.now() - h.cut > CUT_MS) return false;
      }
      if (s && agentState(s) === 'running') {
        if (row?.status !== 'failed') return true;
        unsent.push([h, s]);
        return false;
      }
      // A session this window has not yet seen with the row may be missing from an older snapshot.
      if (!s && !h.seen) return Date.now() - h.at < UNSEEN_MS;
      lost.push(h);
      return false;
    });
    if (changed || kept.length !== rows.length) save(kept);
    for (const [h, s] of unsent) {
      toBox(h.id, h.text);
      setNote(t('composer.landing.unsent', { name: sessionName(s) }));
    }
    for (const h of lost) {
      const now = getDraft(DRAFT);
      setLanding(now ? `${h.text}\n${now}` : h.text);
      setNote(t('composer.landing.lost'));
    }
    if (lost.length) close(lost.map((h) => h.id));
  }, [sessions, ready]); // eslint-disable-line react-hooks/exhaustive-deps
}
