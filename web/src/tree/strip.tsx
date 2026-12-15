// Ticket 388: a session's colour tone and the urgent "]" queue. The head's coloured bars moved to HeadBars.tsx; the
// tone words stay here for the history and tests.
import { leaves, rowState, type Worktree, type WorktreeFact } from '../tree';
import { shownStatus, type Session } from '../types';
import { asks } from './decisions';
import type { T } from './state';

/** r failed, o your turn, w usage limit, y stale, b working, g idle or resting. A finished session folded into "N done" has no bar. */
export type Tone = 'r' | 'o' | 'w' | 'y' | 'b' | 'g';
export const TONES: readonly Tone[] = ['r', 'o', 'w', 'y', 'b', 'g'];
const WORD = { r: 'tree.strip.r', o: 'tree.strip.o', w: 'tree.strip.w', y: 'tree.strip.y', b: 'tree.strip.b', g: 'tree.strip.g' } as const;
const ONE: Partial<Record<string, 'look8.strip.w1' | 'look8.strip.y1' | 'look8.strip.g1' | 'look8.strip.gDone1'>> = { 'tree.strip.w': 'look8.strip.w1', 'tree.strip.y': 'look8.strip.y1', 'tree.strip.g': 'look8.strip.g1', 'tree.strip.gDone': 'look8.strip.gDone1' };
/** "2 failed", "3 idle": a colour's word and count. Ticket 991 A7: grey also counts finished sessions whose row still shows
 *  (ticket 462), so its words say which are idle and which finished ("2 idle, 1 finished"). */
export const word = (t: T, x: Tone, list: StripSession[]) => {
  const done = x === 'g' ? list.filter((s) => s.rest).length : 0;
  const live = list.length - done;
  // Eighth look (C): Spanish read "1 inactivas". The words that take a number in es, fr and pt have a form for one.
  const say = (key: (typeof WORD)[Tone] | 'tree.strip.gDone', n: number) => t((n === 1 && ONE[key]) || key, { n });
  if (!done) return say(WORD[x], live);
  return live ? `${say(WORD[x], live)}, ${say('tree.strip.gDone', done)}` : say('tree.strip.gDone', done);
};
// Keyed by the status word, not the type: v29-limit's `limited` status lands its own tone here whether or not it is on main yet.
// A turn waiting for an answer (`agent ask --wait`) is no working bar: grey, as its row (look 1117 v13 B N13-S3-6).
const OF: Partial<Record<string, Tone>> = { failed: 'r', waiting: 'o', limited: 'w', stale: 'y', working: 'b', asked: 'g', ready: 'g', idle: 'g' };
/** `rest`: a finished session whose row still shows (the mockup's 쉬는 중, grey rail and check icon); see `stripSessions`. */
export type StripSession = Session & { rest?: true };
export const toneOf = (s: StripSession): Tone | undefined => {
  const st = shownStatus({ ...s, pending: asks(s.pending) });
  return OF[st] ?? (st === 'done' && s.rest ? 'g' : undefined);
};

/** A head's strip: every main-folder session of the project, one bar per worktree row, and (ticket 462, owner 11-12) one grey
 * bar for each visible worktree row with no coloured session. Main-folder finished sessions fold into "N done" and merged or gone rows leave: no bar. */
export function stripSessions(g: { main: Session[]; worktrees: Worktree[] }, facts?: ReadonlyMap<string, WorktreeFact>): StripSession[] {
  const rest = new Set(g.worktrees.flatMap((w) => (!w.sessions.length || w.sessions.some((s) => toneOf(s)) || leaves(rowState(w, w.sessions, facts?.get(w.path))) ? [] : [w.sessions[0].id])));
  const mark = (s: Session): StripSession => (rest.has(s.id) ? { ...s, rest: true } : s);
  // Look 1117 v10 A-N6: a worktree's sessions share its one row (TREEROWS), so it is one bar too: its most urgent session's.
  const rank = (s: StripSession) => TONES.indexOf(toneOf(s)!);
  const one = (w: Worktree) => w.sessions.map(mark).filter((s) => toneOf(s)).sort((a, b) => rank(a) - rank(b) || since(a) - since(b)).slice(0, 1);
  return [...g.main.map(mark), ...g.worktrees.flatMap(one)];
}
/** When it began waiting: its oldest ask, else its last output. Smaller waited longer. */
export const since = (s: Session) => {
  const a = asks(s.pending).map((d) => d.observed_at);
  return a.length ? Math.min(...a) : s.attention.last_activity;
};

/** Sessions by tone, each list longest-waiting first; tones with none are absent. */
export function byTone(sessions: StripSession[]): Map<Tone, StripSession[]> {
  const m = new Map<Tone, StripSession[]>();
  for (const s of [...sessions].sort((a, b) => since(a) - since(b))) {
    const t = toneOf(s);
    if (t) m.set(t, [...(m.get(t) ?? []), s]);
  }
  return new Map(TONES.filter((t) => m.has(t)).map((t) => [t, m.get(t)!]));
}

/** The "]" queue: your turn first, then failed, each longest-waiting first. */
export const urgentQueue = (sessions: Session[]) => {
  const m = byTone(sessions);
  return [...(m.get('o') ?? []), ...(m.get('r') ?? [])];
};

const vis = (e: Element) => e.getClientRects().length > 0;
/** Where a session shows in the tree: its own row, else the innermost head bar that counts it (a hidden child: its Lead's bars). */
export function placeOf(nav: Element, id: string): HTMLElement | undefined {
  const row = [...nav.querySelectorAll<HTMLElement>(`button.row.wt2[data-menu-session="${CSS.escape(id)}"]`)].find(vis);
  return row ?? [...nav.querySelectorAll<HTMLElement>('.row .hbars .hb')].filter((e) => vis(e) && e.dataset.ids!.split(' ').includes(id)).at(-1);
}
