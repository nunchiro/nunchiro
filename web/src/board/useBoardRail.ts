// Board: the Board's rail toggle (split out of App.tsx, needs 183; v25f: it opens the Board modal) and the count of cards that need the owner on its icon
// (V2.5-60, ticket 219 B13).
import { useEffect, useRef, useSyncExternalStore, type Dispatch, type SetStateAction } from 'react';
import type { CoreClient } from '../api';
import type { Decision, Session } from '../types';
import type { OverlayKind } from '../chrome/Overlay';
import { kindOf, leaves, type Node } from '../layout/model';
import { keyOf, type Snapshot } from './model';
import { openRuns, useFailedRuns } from './runs';
import { isTypingTarget } from './shortcuts';
import { bucketOf } from './watch';
import { BOARD_OPEN } from '../decisions/useDecisionJump';
import { placeOfCard, waitingCount, waitingItems } from '../tree/decisions';
import { dailyAge, dueToday, fetchDaily, freshOf, lastDaily, onDaily } from '../digest/digest';
import { BOARD_PANEL, openBoardPanel, takeBoardPanel, type BoardPanelRequest } from './boardPanel';
export { BOARD_PANEL, openBoardPanel, takeBoardPanel, type BoardPanelRequest };

/** A node that holds a Board (the fold treats it as a side panel). */
export const hasBoard = (n: Node) => leaves(n).some((z) => z.widgets.some((w) => kindOf(w) === 'board'));

/** The cards the watch view puts in Needs you (the same `bucketOf` rule), over the whole board: no chip, project or search narrows it. */
const attention = (snap: Pick<Snapshot, 'cards' | 'columns'>) => snap.cards.filter((c) => bucketOf(c, snap.columns) === 'attention');

/** The Board already shows a waiting seat or merge on its own card. Count the remaining
 * Decisions once, including items from another Mac with no card on this Board. */
export function cardlessWaiting(sessions: Session[], owner: Decision[], cards: Snapshot['cards'], project: string | null = null) {
  const seats = new Set(cards.flatMap(c => [c.session_id, ...(c.attachments ?? []).map(a => a.session_id)]));
  return waitingItems(sessions, owner).filter(({ d, s }) => {
    if (project !== null && (s?.project ?? placeOfCard(d)) !== project) return false;
    if (s) return !seats.has(s.id);
    const merge = d.owner?.type === 'merge' ? d.owner : null;
    return !merge || !cards.some(c => c.source === 'item' && c.id === merge.task && c.project === placeOfCard(d));
  }).map(({ d }) => d);
}

// The icon bar reads the count from here, so the bar needs no new prop: the hook below writes it, `useNeedsYou` reads it.
// `narrowed`: the Board widget's chips, project or search hide a card that needs the owner, so its shown number is lower.
type Rail = { cards: Snapshot['cards']; narrowed: boolean };
let rail: Rail = { cards: [], narrowed: false };
export const snapshotRequest = { op: 'board_snapshot' } as const;
let links = new Map<string, string>();
let requested: string | null = null;
let requestedProject: string | null | undefined;
let requestedConv: string | null | undefined;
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

/** Opens the Board filtered to `project` (or `null` for All projects), optionally setting the default Conversation project. */
export function openBoardForProject(project: string | null, conv?: string | null) {
  requested = null;
  requestedProject = project;
  requestedConv = conv;
  window.dispatchEvent(new Event(BOARD_OPEN));
}
export function requestedBoardProject() { return requestedProject; }
export function clearBoardProject() { requestedProject = undefined; }
export function requestedBoardConv() { return requestedConv; }
export function clearBoardConv() { requestedConv = undefined; }

let sharedAt = 0; // when the Board widget last handed over its snapshot
let askedAt = 0; // when the rail last asked the core itself
/** The rail asks on its own at most this often (ms) while the Board widget is not polling: each ask reads the board files. */
export const RAIL_EVERY = 4000;
const listeners = new Set<() => void>();
const publish = (cards: Snapshot['cards'], narrowed = false) => {
  if (narrowed === rail.narrowed && cards.length === rail.cards.length && cards.every((c, i) => c === rail.cards[i])) return;
  rail = { cards, narrowed };
  listeners.forEach((l) => l());
};
/** The count over the whole board (chips and search never change it) and whether the widget's view shows fewer. */
export const useNeedsYou = () => useSyncExternalStore((l) => (listeners.add(l), () => void listeners.delete(l)), () => rail);

export function useWaitingIcons(sessions: Session[], owner: Decision[], board: Decision[]) {
  const { cards } = useNeedsYou();
  const decisionsCount = waitingCount(sessions, owner);
  const boardCount = cardlessWaiting(sessions, owner, cards).length;
  return (w: string) => {
    if (kindOf(w) === 'decisions') return { n: decisionsCount, dot: decisionsCount > 0 };
    if (kindOf(w) === 'board') return { n: boardCount, dot: boardCount > 0 || board.length > 0 };
    return { n: 0, dot: false };
  };
}

/**
 * The Board widget hands over the snapshot it polled (V2.5-60 B13 follow-up): the rail counts it and does not ask the core
 * again while the widget keeps polling. `shown` is what the widget's chips, project and search leave on screen.
 */
export function shareBoard(snap: Pick<Snapshot, 'cards' | 'columns'>, shown: Snapshot['cards']) {
  indexItems(snap);
  sharedAt = Date.now();
  const cards = attention(snap);
  publish(cards, attention({ cards: shown, columns: snap.columns }).length !== cards.length);
}

type Deps = { core: CoreClient; overlay: OverlayKind; setOverlay: Dispatch<SetStateAction<OverlayKind>>; sessions: Session[]; owner: Decision[] };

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
export function useBoardRail({ core, overlay, setOverlay, sessions, owner }: Deps) {
  const overlayRef = useRef(overlay);
  overlayRef.current = overlay;
  const openIfDue = () => {
    const d = lastDaily();
    if (!d || document.visibilityState !== 'visible' || freshOf(d) === 0) return;
    // Opening the Board by hand counts for today. Keep the user's chosen panel.
    if (overlayRef.current === 'board') {
      dueToday(d.shows);
      return;
    }
    if (overlayRef.current !== null) return;
    if (document.querySelector('[role="dialog"], [role="alertdialog"], dialog[open]') || isTypingTarget(document.activeElement)) return;
    if (dueToday(d.shows)) openBoardPanel('act', null);
  };
  useFailedRuns(core, sessions, owner);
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
            if (live && board) { indexItems(board); publish(attention({ ...board, cards: [...board.cards, ...openRuns()] })); }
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
      publish([]);
    };
  }, [core]);
  /** v25f (D-20261108-10): the Board icon and `board.toggle` open the Board modal over the workspace, or close it. */
  const toggleBoard = () => setOverlay((o) => (o === 'board' ? null : 'board'));
  // Ticket 197: a board item's jump with no strip card or tree row to land on.
  useEffect(() => {
    const open = () => setOverlay('board');
    window.addEventListener(BOARD_OPEN, open);
    window.addEventListener(BOARD_PANEL, open);
    return () => {
      window.removeEventListener(BOARD_OPEN, open);
      window.removeEventListener(BOARD_PANEL, open);
    };
  }, [setOverlay]);
  // Once-a-day Activity opening (DigestSettings `shows`) & 60 s poll, owned at App level so it works with Tree closed (Focus preset) and never interrupts dialogs, Settings, Bots or a focused input.
  useEffect(() => {
    let settleTimer: ReturnType<typeof setTimeout> | null = null;
    const deferCheck = () => {
      if (settleTimer !== null) clearTimeout(settleTimer);
      settleTimer = setTimeout(() => {
        settleTimer = null;
        openIfDue();
      }, 0);
    };
    if (!lastDaily() || dailyAge() >= 55_000) void fetchDaily(core).catch(() => {});
    openIfDue();
    const off = onDaily(openIfDue);
    const onVis = () => {
      if (document.visibilityState === 'visible') {
        if (dailyAge() >= 55_000) void fetchDaily(core).catch(() => {});
        deferCheck();
      }
    };
    window.addEventListener('focusout', deferCheck, true);
    document.addEventListener('visibilitychange', onVis);
    const timer = setInterval(() => {
      if (document.visibilityState === 'visible' && dailyAge() >= 55_000) void fetchDaily(core).catch(() => {});
    }, 60_000);
    return () => {
      if (settleTimer !== null) clearTimeout(settleTimer);
      off();
      window.removeEventListener('focusout', deferCheck, true);
      document.removeEventListener('visibilitychange', onVis);
      clearInterval(timer);
    };
  }, [core]);
  useEffect(() => {
    if (overlay === 'board') return openIfDue();
    if (overlay !== null) return;
    const id = setTimeout(openIfDue, 0);
    return () => clearTimeout(id);
  }, [overlay]);
  return { toggleBoard };
}
