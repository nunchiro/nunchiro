// Board: the Board's rail toggle (split out of App.tsx, needs 183; v25f: it opens the Board modal) and the count of cards that need the owner on its icon
// (V2.5-60, ticket 219 B13).
import { useEffect, useSyncExternalStore, type Dispatch, type SetStateAction } from 'react';
import type { CoreClient } from '../api';
import type { OverlayKind } from '../chrome/Overlay';
import { kindOf, leaves, type Node } from '../layout/model';
import { keyOf, type Snapshot } from './model';
import { openRuns, useFailedRuns } from './runs';
import { bucketOf } from './watch';
import { BOARD_OPEN } from '../decisions/useDecisionJump';

/** A node that holds a Board (the fold treats it as a side panel). */
export const hasBoard = (n: Node) => leaves(n).some((z) => z.widgets.some((w) => kindOf(w) === 'board'));

/** The cards the watch view puts in Needs you (the same `bucketOf` rule), over the whole board: no chip, project or search narrows it. */
export const needsYouCount = (snap: Pick<Snapshot, 'cards' | 'columns'>) => snap.cards.filter((c) => bucketOf(c, snap.columns) === 'attention').length;

// The icon bar reads the count from here, so the bar needs no new prop: the hook below writes it, `useNeedsYou` reads it.
// `narrowed`: the Board widget's chips, project or search hide a card that needs the owner, so its shown number is lower.
type Rail = { n: number; narrowed: boolean };
let rail: Rail = { n: 0, narrowed: false };
export const snapshotRequest = { op: 'board_snapshot' } as const;
let links = new Map<string, string>();
let requested: string | null = null;
const linkListeners = new Set<() => void>();
function indexItems(snap: Pick<Snapshot, 'cards'>) {
  const next = new Map<string, string>();
  for (const c of snap.cards) {
    if (c.source !== 'item') continue;
    for (const a of c.attachments ?? []) next.set(a.session_id, keyOf(c));
    if (c.session_id) next.set(c.session_id, keyOf(c));
  }
  links = next;
  linkListeners.forEach(f => f());
}

export const useSessionCard = (id?: string) => useSyncExternalStore(
  f => { linkListeners.add(f); return () => { linkListeners.delete(f); }; },
  () => id && links.get(id)
);
export function returnToCard(key: string) {
  requested = key;
  window.dispatchEvent(new Event(BOARD_OPEN));
}
export function requestedCard() { return requested; }
export function clearRequest() { requested = null; }

let sharedAt = 0; // when the Board widget last handed over its snapshot
let askedAt = 0; // when the rail last asked the core itself
/** The rail asks on its own at most this often (ms) while the Board widget is not polling: each ask reads the board files. */
export const RAIL_EVERY = 4000;
const listeners = new Set<() => void>();
const publish = (n: number, narrowed = false) => {
  if (n === rail.n && narrowed === rail.narrowed) return;
  rail = { n, narrowed };
  listeners.forEach((l) => l());
};
/** The count over the whole board (chips and search never change it) and whether the widget's view shows fewer. */
export const useNeedsYou = () => useSyncExternalStore((l) => (listeners.add(l), () => void listeners.delete(l)), () => rail);

/**
 * The Board widget hands over the snapshot it polled (V2.5-60 B13 follow-up): the rail counts it and does not ask the core
 * again while the widget keeps polling. `shown` is what the widget's chips, project and search leave on screen.
 */
export function shareBoard(snap: Pick<Snapshot, 'cards' | 'columns'>, shown: Snapshot['cards']) {
  indexItems(snap);
  sharedAt = Date.now();
  const n = needsYouCount(snap);
  publish(n, needsYouCount({ cards: shown, columns: snap.columns }) !== n);
}

type Deps = { core: CoreClient; setOverlay: Dispatch<SetStateAction<OverlayKind>> };

/**
 * Schedules a single timeout at the exact next `every` ms deadline instead of polling each second.
 * Cancels while hidden, defers if `lastActivity()` advanced (e.g. Board widget shared a snapshot),
 * and holds back overlapping asks until `ask` settles.
 */
export function railScheduler(opts: {
  every: number;
  visible: () => boolean;
  lastActivity: () => number;
  ask: () => Promise<void>;
  now?: () => number;
  setTimer?: (fn: () => void, ms: number) => ReturnType<typeof setTimeout>;
  clearTimer?: (id: ReturnType<typeof setTimeout>) => void;
}) {
  const now = opts.now ?? Date.now;
  const setTimer = opts.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
  const clearTimer = opts.clearTimer ?? ((id) => clearTimeout(id));
  let live = true;
  let asking = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const clear = () => {
    if (timer !== null) {
      clearTimer(timer);
      timer = null;
    }
  };
  const schedule = () => {
    clear();
    if (!live || !opts.visible() || asking) return;
    const wait = Math.max(0, opts.lastActivity() + opts.every - now());
    timer = setTimer(tick, wait);
  };
  const tick = () => {
    timer = null;
    if (!live || !opts.visible() || asking) return;
    const wait = opts.lastActivity() + opts.every - now();
    if (wait > 0) {
      timer = setTimer(tick, wait);
      return;
    }
    asking = true;
    opts.ask().finally(() => {
      asking = false;
      schedule();
    });
  };
  return {
    start() {
      tick();
    },
    onVisibility() {
      if (opts.visible()) schedule();
      else clear();
    },
    stop() {
      live = false;
      clear();
    },
  };
}

/** The Board's rail control (bar icon, palette `board.toggle`). */
export function useBoardRail({ core, setOverlay }: Deps) {
  useFailedRuns(core);
  // The Board widget polls only while it shows and hands its snapshot over (`shareBoard`); the rail icon is there with no
  // Board placed, or with it behind another tab, so it asks on its own once the widget and the rail itself have been quiet for
  // RAIL_EVERY (a hidden window does not). A single timeout wakes at the exact deadline instead of polling each second.
  useEffect(() => {
    let live = true;
    const sched = railScheduler({
      every: RAIL_EVERY,
      visible: () => document.visibilityState === 'visible',
      lastActivity: () => Math.max(sharedAt, askedAt),
      ask: () => {
        askedAt = Date.now();
        return core.request(snapshotRequest).then(
          (r) => {
            const board = (r as { board?: Snapshot }).board; // a reply without a board keeps the last count
            if (live && board) { indexItems(board); publish(needsYouCount({ ...board, cards: [...board.cards, ...openRuns()] })); }
          },
          () => {
            // keep the last count; the next tick tries again
          },
        );
      },
    });
    const onVisibility = () => sched.onVisibility();
    document.addEventListener('visibilitychange', onVisibility);
    sched.start();
    return () => {
      live = false;
      sched.stop();
      document.removeEventListener('visibilitychange', onVisibility);
      links.clear();
      publish(0);
    };
  }, [core]);
  /** v25f (D-20261108-10): the Board icon and `board.toggle` open the Board modal over the workspace, or close it. */
  const toggleBoard = () => setOverlay((o) => (o === 'board' ? null : 'board'));
  // Ticket 197: a board item's jump with no strip card or tree row to land on.
  useEffect(() => {
    const open = () => setOverlay('board');
    window.addEventListener(BOARD_OPEN, open);
    return () => window.removeEventListener(BOARD_OPEN, open);
  }, [setOverlay]);
  return { toggleBoard };
}
