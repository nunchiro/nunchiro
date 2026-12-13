// V2-CF4: the sub-agents under a session row, read-only. One `subagents` read per session, refreshed on a timer while
// its children can change; the request only ever reads the core's copy of the agent's own transcript, so opening or
// folding a row writes nothing.
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import { sessionKids, type Linked, type T } from './state';
import { openSession } from '../tree';
import type { CoreClient } from '../api';
import { agentState, status, type Kid, type Session } from '../types';

/** A working child can change without the snapshot moving, so the count is re-read at this pace while the window is connected. */
export const REFRESH_MS = 5000;

/** One `subagents` read of a session's children; a reply that is not a list says "none" (the board card's read does the same). */
export const readKids = (core: CoreClient, id: string): Promise<Kid[]> =>
  core.request({ op: 'subagents', id }).then((r) => {
    const got = (r as { kids?: unknown }).kids;
    return Array.isArray(got) ? (got as Kid[]) : [];
  });

/** V2.5-30: a child session carries its own children, so a worker's workers nest under it to any depth. `session`:
 *  the row comes from a `parent` link, so it is a session of its own (it opens as one), not a transcript child. */
export type Nest = Kid & { kids?: Nest[]; session?: true };

export type KidMap = ReadonlyMap<string, Nest[]>;

/** A child session in the words a transcript child uses: an idle one claims nothing, like an undated launch. */
const sessionState = (s: Linked): Kid['state'] =>
  s.state === 'failed' ? 'failed' : agentState(s) !== 'running' ? 'done' : s.attention.working ? 'working' : 'unknown';

/** The children, and the moment they were last read: a child's age moves with this read, not with a timer of its own. */
export type KidRead = { map: KidMap; now: number };

/** Idle CPU: a Claude or Codex session at rest (its turn over, nothing in the background) writes nothing to its
 *  transcript, so its children cannot change until its state does. An ACP agent reports children on its own, at any time. */
const atRest = (s: Session) => s.kind !== 'acp' && status(s) === 'idle' && !s.pending.length; // a background note is a pending item

/** A session whose state just changed is read at once and on the timer for this long, whatever it says of itself: the
 *  timed read catches a child whose last record landed just after its turn's end. */
const SETTLE_MS = REFRESH_MS * 1.5;

type Row = { id: string; line: string; rest: boolean };
const sorted = (m: KidMap) => JSON.stringify([...m].sort(([a], [b]) => (a < b ? -1 : 1)));

export function useKids(core: CoreClient, connected: boolean, sessions: Session[]): KidRead {
  const [kids, setKids] = useState<KidMap>(new Map());
  const [now, setNow] = useState(() => Date.now());
  // A shell never reports children, and neither does an ACP agent that sends no `subagent_update`: no read for them.
  // A line per session, `id state`: a turn that starts or ends (or one finished between two snapshots) changes its line.
  const key = sessions
    .filter((s) => s.kind !== 'shell' && s.state === 'running')
    .map((s) => `${s.id} ${atRest(s) ? (s.completion_seq ?? 0) : 'live'}`)
    .sort()
    .join('\n');
  // What the one timer reads from: the sessions now, when each one's line last changed, and which had a child still
  // running at their last read (those are read on, whatever the session says of itself).
  const rows = useRef<Row[]>([]);
  const changed = useRef(new Map<string, { line: string; at: number }>());
  const running = useRef(new Set<string>());
  const link = useRef(0); // grows when the connection or the core goes: a reply to an older one is dropped
  const ask = useCallback(
    (ids: string[]) => {
      if (!ids.length) return;
      const asked = link.current;
      void Promise.all(
        ids.map((id) =>
          readKids(core, id).then(
            (list): readonly [string, Kid[]] => [id, list],
            (): readonly [string, Kid[]] => [id, []],
          ),
        ),
      ).then((read) => {
        if (asked !== link.current) return;
        const known = new Set(rows.current.map((s) => s.id));
        for (const [id, list] of read) (known.has(id) && list.some((k) => shown(k) === 'running') ? running.current.add(id) : running.current.delete(id));
        // The same read dates the ages: one timer, so a child's "1m" never ticks on a frame of its own. Only a running
        // child shows an age, so a read that found none leaves the clock (and the tree it would redraw) alone.
        if (running.current.size) setNow(Date.now());
        setKids((old) => {
          // A session not read this time keeps the children of its last read; one that is gone keeps none.
          const next = new Map<string, Nest[]>([...old].filter(([id]) => known.has(id)));
          for (const [id, list] of read) if (known.has(id)) (list.length ? next.set(id, list) : next.delete(id));
          return sorted(old) === sorted(next) ? old : next;
        });
      });
    },
    [core],
  );
  // Idle CPU: one timer for all sessions. It reads the ones whose children can still change; with every session at rest
  // a tick sends nothing and draws nothing.
  useEffect(() => {
    if (!connected) return;
    const due = (s: Row, t: number) => !s.rest || running.current.has(s.id) || t - (changed.current.get(s.id)?.at ?? 0) < SETTLE_MS;
    const timer = window.setInterval(() => ask(rows.current.filter((s) => due(s, Date.now())).map((s) => s.id)), REFRESH_MS);
    return () => {
      window.clearInterval(timer);
      link.current++;
      changed.current.clear(); // the next connection reads every session again
      running.current.clear();
    };
  }, [ask, connected]);
  // The sessions whose line changed (all of them on a new connection) are read at once; the others are left to the timer.
  useEffect(() => {
    if (!connected) return;
    rows.current = (key ? key.split('\n') : []).map((line) => ({ id: line.split(' ')[0], line, rest: line.split(' ')[1] !== 'live' }));
    const known = new Set(rows.current.map((s) => s.id));
    for (const id of [...changed.current.keys()]) if (!known.has(id)) (changed.current.delete(id), running.current.delete(id));
    const fresh = rows.current.filter((s) => changed.current.get(s.id)?.line !== s.line);
    for (const s of fresh) changed.current.set(s.id, { line: s.line, at: Date.now() });
    setKids((old) => ([...old.keys()].every((id) => known.has(id)) ? old : new Map([...old].filter(([id]) => known.has(id)))));
    ask(fresh.map((s) => s.id));
  }, [ask, connected, key]);
  // V2.5-30: the sessions each session started (its `parent` link) join its transcript's children, after them.
  const map = useMemo(() => {
    const tree = sessionKids(sessions);
    const nest = (s: Linked): Nest => ({ id: s.id, label: s.label || s.kind, state: sessionState(s), session: true, kids: (tree.get(s.id) ?? []).map(nest) });
    const all = new Map<string, Nest[]>(kids);
    for (const [id, list] of tree) all.set(id, [...(all.get(id) ?? []), ...list.map(nest)]);
    return all;
  }, [kids, sessions]);
  return { map, now };
}

/**
 * What a row says. `running` is a child the core saw launched, has not seen end, and dated: the transcript's own record
 * of a launch still in flight, so the row reads "working 1m". A child the agent reported none of that for stays
 * `unknown`: no word, a neutral rail, and no working count, rather than a guess that it is running.
 */
type Show = 'running' | 'done' | 'failed' | 'unknown';

const shown = (k: Kid): Show => {
  if (k.state === 'unknown') return k.started_at === undefined ? 'unknown' : 'running';
  return k.state === 'working' ? 'running' : k.state;
};

export const WORD = { running: 'tree.subagents.working', done: 'tree.subagents.done', failed: 'tree.subagents.failed' } as const;

/** A row's state word with its age ("working 1m"); nothing for a child nobody said anything about. The panel reads it too. */
export const wordOf = (k: Kid, now: number, t: T) => {
  const s = shown(k);
  if (s === 'unknown') return '';
  return s === 'running' && k.started_at !== undefined ? [t(WORD[s]), age(k.started_at, now)].join(' ') : t(WORD[s]);
};

/** The age since a launch, coarse (s under a minute, then m, then h): the mockup's "working 1m", not a stopwatch. */
const age = (startedAt: number, now: number) => {
  const s = Math.max(0, Math.floor(now / 1000 - startedAt));
  return s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m` : `${Math.floor(s / 3600)}h`;
};

/**
 * The session's `↳ N`, at the right end of its own row (option A: no extra row while folded). The words sit in the
 * tooltip and the label only, so the number reads once; the control is a button, so pointer and keyboard open alike.
 * A row that is itself a button cannot hold one: `over` places it over that row's right end instead.
 */
export function KidCount({ ids, name, kids, open, onToggle, over = false, t }: { ids: string[]; name: string; kids: Kid[]; open: boolean; onToggle: () => void; over?: boolean; t: T }) {
  const working = kids.filter((k) => shown(k) === 'running').length;
  return (
    <button
      type="button"
      className={`kidcount${over ? ' over' : ''}`}
      data-hint-skip // ticket 389: hover-only, and its row opens the same
      data-kids={ids.join(' ')}
      aria-expanded={open}
      aria-label={t(open ? 'tree.subagents.collapse' : 'tree.subagents.expand', { name, n: kids.length, working })}
      title={t('tree.subagents.count', { n: kids.length, working })}
      onClick={(e) => (e.stopPropagation(), onToggle())}
    >
      ↳ {kids.length}
    </button>
  );
}

/**
 * The session's children, under its row while open: indented one step past the row, dimmed, each with its own state
 * word (the option A mockup's proportions: a smaller row, a thinner rail). Finished rows stay dimmed. `now` is the
 * read the ages come from, so "working 1m" moves only when the tree next reads the children.
 */
export function Kids({ id, kids, open, now, onOpen, t }: { id: string; kids: Nest[]; open: boolean; now: number; onOpen: (kid: Nest) => void; t: T }) {
  if (!kids.length) return null;
  // V2.5-30: a child session's own children follow its row, one step further in.
  const rows = (list: Nest[], depth: number): ReactNode[] =>
    list.flatMap((k) => {
      const s = shown(k);
      // A child nobody has dated or ended shows no word at all: nothing to say is not the same as running.
      const word = wordOf(k, now, t);
      // needs 169: the row is a button. A child session opens as the session it is (SESSION_OPEN); a transcript child opens
      // its own output beside the parent (KidPeek). Pointer and keyboard alike; the click stops here as KidCount's does.
      const go = () => (k.session ? openSession(k.id) : onOpen(k));
      const press = (e: KeyboardEvent) => {
        if (e.target !== e.currentTarget || (e.key !== 'Enter' && e.key !== ' ')) return;
        e.preventDefault();
        e.stopPropagation();
        go();
      };
      const name = t('tree.subagents.open', { name: k.label });
      return [
        <div
          key={k.id}
          className="row kid"
          role="button"
          tabIndex={0}
          aria-label={name}
          title={name}
          data-kid={k.id}
          data-state={s}
          data-label={k.label}
          data-depth={depth}
          style={depth ? ({ '--depth': depth } as CSSProperties) : undefined}
          onClick={(e) => (e.stopPropagation(), go())}
          onKeyDown={press}
        >
          {/* design book: the state dot; a child nobody reported rests as an idle ring */}
          <i className="sdot" data-dot={s === 'running' ? 'run' : s === 'failed' ? 'bad' : s === 'done' ? 'done' : 'idle'} aria-hidden />
          <span className="n">{k.label}</span>
          {word && (
            <span className="s" aria-hidden="true">
              {word}
            </span>
          )}
        </div>,
        ...rows(k.kids ?? [], depth + 1),
      ];
    });
  return (
    <div className="kids" data-session={id} data-open={open ? 'true' : 'false'}>
      {open && rows(kids, 0)}
    </div>
  );
}
