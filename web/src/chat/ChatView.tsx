// Chat view of one session tab (spec v1b B1, R8-final frame 1): a virtualised list over the chat feed. Needs 26:
// once the user scrolls up, nothing that arrives moves what they see; a "new ↓" chip offers the way back down.
import { Icon } from '../icons/Icon';
import { claimReturn, seenCursor, STOP_RETURN_EVENT, stoppedAt } from './stopped';
import { claimControls } from './commandRecord';
import { useVirtualizer, type VirtualItem } from '@tanstack/react-virtual';
import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from 'react';
import { parseRefusalCode, type Boot } from '../api';
import { Tr, type T } from '../i18n';
import { ErrorDetails, plainError, rawError } from '../errors';
import { agentState, shownStatus, status as stateOf, type Session } from '../types';

/** Agent sessions have a transcript (local or remote over the owner's SSH relay): a running one has a live chat and side pane, an ended or closed one shows its chat read-only (V1A-59, REMOTE-CHAT-01). */
export const hasTranscript = (s: Session | null | undefined): boolean => !!s && s.kind !== 'shell';
const isLive = (s: Session | null | undefined): s is Session => !!s && hasTranscript(s) && agentState(s) === 'running'; // ticket 286: read-only once the agent ends
import { chatFeed, type ChatEvent, type ChatFeed, type Page, type PageKind } from './feed';
import { buildRows, countUnknownKinds, mergeEvents, viewRows, type Row } from './model';
import { markOlderRemoteChat, useOlderRemoteChat } from './remoteFallback';
import { cycleView, useView, VIEW_LABEL } from './view'; // CHROME
import { PlanStrip } from './PlanStrip'; // needs 168
import { matches, Pending } from './pending'; // v1b-12; ticket 212
import { publishPrompts, recallable } from './promptHistory'; // ticket 371
import { baseName } from '../files/open';
import { elapsed, Open, RowView } from './Rows';
import { SelectionQuote } from './SelectionQuote';
import { PR_CHIP_EVENT, PrChip, type PrChipData } from './PrChip'; // v2-8b
import { useWarm } from '../warm';
import { blocked, show as paneShow } from '../pane/store';
import { trustYes } from '../queue/answer';
import { doneJump, useJump } from '../search/jump'; // v2-7
import { chain } from './conversation';
import { HandoffLine, sections, startOf, type Section } from './HandoffLine';
import { RowIcon, StatusMark } from '../tree/RowIcon'; // v25-design-chat: the tree's working arc
import { openInspector } from '../inspector/open';
import { readyParts, type ReadyPart } from './readyLine';
import './chat.css';
import './handoff.css'; // v2-3b
import { keyText } from '../keys';
import { freshSeats } from '../lead/lead';
import { FirstChat } from '../bots/FirstChat';
import { TurnoverCard, TurnoverLine } from '../lead/Turnover';
import { DesignFirst } from '../projectnotes/DesignFirst';
import { ReplyAsks } from '../ask/ReplyAsk';
import { turnsOf, type Turn } from './turnRail';
import { TurnRail } from './TurnRailView';

interface State {
  generation: number | null;
  events: ChatEvent[];
  /** Exclusive cursor of the next older page; null when history is complete. */
  before: number | null;
  banner: ChatEvent | null;
  skipped: number;
  error: string | null;
  /** Ticket 480: the failure was an older page's read, not the live feed. */
  older?: boolean;
  /** Ticket 212 (A5): the core's reason for having no transcript to read, from the latest page. */
  noTranscript: string | null;
}
type Action = { type: 'page'; page: Page; kind: PageKind } | { type: 'older'; page: Page } | { type: 'error'; error: string; older?: boolean };

/** What a session's chat list keeps across an unmount (a tab cold for 30 s, warm.ts): pages loaded, expanded rows, where the reader was (need 26). */
interface Kept {
  state: State;
  open: Set<string>;
  follow: boolean;
  anchor: { key: string | number; offset: number } | null;
  history: Map<string, State>;
  lastKey: number | undefined;
  /** Measured row sizes, so the restored anchor lands where it was instead of on 36 px estimates. */
  sizes: VirtualItem[];
}
/** Oldest dropped first: a window that cycles through many sessions does not keep every transcript it ever showed. */
const KEPT_MAX = 8;
const kept = new Map<string, Kept>();

const EMPTY: State = { generation: null, events: [], before: null, banner: null, skipped: 0, error: null, noTranscript: null };

function reduce(s: State, a: Action): State {
  if (a.type === 'error') return { ...s, error: a.error, older: a.older };
  const p = a.page;
  // Fail closed on a schema this window was not built for: show nothing rather than misread it.
  if (p.schema_version !== 1) return { ...s, error: `chat schema ${p.schema_version} is not supported by this window` };
  if (a.type === 'older') {
    if (p.generation !== s.generation) return s;
    return { ...s, events: mergeEvents(s.events, p.events), before: p.before };
  }
  const last = s.events.length ? s.events[s.events.length - 1].cursor : null;
  // A reconnect page that starts past what we hold may hide a gap: start over from it.
  const gap = a.kind === 'open' && last !== null && p.before !== null && p.events.length > 0 && p.events[0].cursor > last + 1;
  if (a.kind === 'reset' || s.generation === null || p.generation !== s.generation || gap)
    return { generation: p.generation, events: p.events, before: p.before, banner: p.banner, skipped: p.skipped, error: null, noTranscript: p.no_transcript ?? null };
  return { ...s, events: mergeEvents(s.events, p.events), banner: p.banner ?? s.banner, skipped: p.skipped, error: null, noTranscript: p.no_transcript ?? null };
}

/** `catchUp` runs before rows change: see ChatList. */
function useChat(feed: ChatFeed, session: string, catchUp: () => void, remote: boolean, shown: boolean, initial = kept.get(session)?.state) {
  const [state, dispatchNow] = useReducer(reduce, initial, (s): State => s ? { ...s, error: null } : EMPTY);
  const dispatch = useCallback((a: Action) => (catchUp(), dispatchNow(a)), [catchUp]);
  const watching = !remote || shown;
  useEffect(
    () =>
      watching ? feed.open(session, {
        remote,
        page: (page, kind) => dispatch({ type: 'page', page, kind }),
        error: (error) => dispatch({ type: 'error', error }),
      }) : undefined,
    [feed, session, dispatch, remote, watching],
  );
  const loading = useRef(false);
  const older = useCallback(() => {
    if (loading.current || state.before === null) return;
    loading.current = true;
    feed
      .older(session, state.before, state.generation)
      .then((page) => dispatch({ type: 'older', page }))
      // Retry resubscribes and clears it; the next scroll asks for the page again.
      .catch((e: Error) => dispatch({ type: 'error', error: rawError(e), older: true }))
      .finally(() => (loading.current = false));
  }, [feed, session, state.before, state.generation, dispatch]);
  return { state, older };
}

type History = { state: State; older?: () => void };

/** A reader has its own cursor and generation, but draws into the current list, never another scroller. */
function Earlier({ feed, session, shown, catchUp, initial, publish }: {
  feed: ChatFeed; session: Session; shown: boolean; catchUp: () => void; initial: State;
  publish: (id: string, history: History) => void;
}) {
  const { state, older } = useChat(feed, session.id, catchUp, !!session.machine, shown, initial);
  useLayoutEffect(() => publish(session.id, { state, older }), [publish, session.id, state, older]);
  return null;
}

type EarlierItem =
  | { key: string; session: Session; row: Row; generation: number | null }
  | { key: string; from: Section; to: Section };
const NO_HISTORY: EarlierItem[] = [];

/** Work backwards only through pages already requested. The first missing page is the next scroll's target. */
function earlierItems(parts: Section[], history: Map<string, History>, current: State, rows: Row[], view: ReturnType<typeof useView>) {
  // A snapshot alone must not look like a prepend and mask a scroll awaiting its browser event.
  if (parts.length === 1) return { items: NO_HISTORY, active: rows, next: undefined };
  const items: EarlierItem[] = [];
  const last = parts.at(-1)!;
  const start = startOf(rows, last);
  const active = start > 0 ? rows.slice(start) : rows;
  let next: Session | undefined;
  if (current.generation === null || (current.before !== null && (!last.incoming || start < 0))) return { items, active, next };
  for (let i = parts.length - 2; i >= 0; i--) {
    const part = parts[i];
    const to = parts[i + 1];
    const session = part.session;
    const page = session.id === last.session.id ? current : history.get(session.id)?.state;
    items.unshift({ key: `switch:${session.id}:${to.session.id}:${to.incoming?.id ?? ''}`, from: part, to });
    if (!page || page.generation === null) {
      next = session;
      break;
    }
    const all = page === current ? rows : viewRows(buildRows(page.events), view);
    const first = startOf(all, part);
    // When the same agent gets the conversation back, its previous visit ends at its next incoming message.
    const later = parts.slice(i + 1).find((p) => p.session.id === session.id);
    const until = later ? startOf(all, later) : all.length;
    if (until < 0) {
      next = session;
      break;
    }
    const visible = all.slice(Math.max(0, first), until);
    items.unshift(...visible.map((row) => ({ key: `${session.id}:${page.generation}:${row.key}`, session, row, generation: page.generation })));
    if (page.before !== null && (!part.incoming || first < 0)) {
      next = session;
      break;
    }
  }
  return { items, active, next };
}

/** v25-design-chat (needs 140 motion): the working row. Mounted when the turn starts and dropped when it ends, so each
 * turn counts from 0. Ticket 1094: keyed by the turn's start, so a turn that follows another between two snapshots
 * counts from its own start too, never from the first turn the row saw. */
// q67 look (new 7): counts from the core's turn start (`attention.working_since`), the moment the tree row's time counts
// from, so a tab opened mid-turn does not start again at 0 beside a row that says "2 min". A start the window's clock has
// not reached (an older core's 0, another machine's clock) counts from when this list saw the turn.
function Working({ t, since, activity }: { t: T; since?: number; activity?: string }) {
  const [start] = useState(() => (since && since <= Date.now() ? since : Date.now()));
  const [now, setNow] = useState(Date.now); // not `start`: a list drawn mid-turn shows the turn's time at once
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);
  const s = Math.floor((now - start) / 1000);
  return (
    <div className="wline">
      <RowIcon kind="work" />
      {/* The live region says "Working" once; the ticking time is for the eye only, not announced every second. */}
      <span className="sr">{t('chat.v25.working')}</span>
      <span className="wtime" aria-hidden>{s < 1 ? t('chat.v25.working') : t('chat.v25.workingFor', { time: elapsed(s) })}</span>
      {activity && (
        <span className="wact" aria-hidden="true" title={activity}>
          · {activity}
        </span>
      )}
    </div>
  );
}

/** CMD-CHAT-01: the line while the core says a compaction runs (`attention.compacting`), in the working row's place. */
function Compacting({ t }: { t: T }) {
  return (
    <div className="wline">
      <RowIcon kind="work" />
      <span>{t('chat.command.compacting')}</span>
    </div>
  );
}

/** Static ready-to-chat strip above the composer while active descendants work or wait on a person; no timer. */
function ReadyStrip({ parts, onOpen }: { parts: ReadyPart[]; onOpen: () => void }) {
  return (
    <button type="button" className="wline ready" onClick={onOpen}>
      <StatusMark state="idle" />
      <span>
        {parts.map((p, i) => (
          <Fragment key={i}>
            {i > 0 && ' · '}
            {p.need ? <span className="ready-need">{p.text}</span> : p.text}
          </Fragment>
        ))}
      </span>
      <span className="ready-go">
        <Icon name="chevron-right" size={12} />
      </span>
    </button>
  );
}

/** A headline holding a project's name: a name longer than the line breaks after its own "-" or "_" before it breaks
 *  inside a word. */
function Headline({ text }: { text: string }) {
  return (
    <h3>
      {text.split(/([-_]+)/).map((part, i) => (
        <Fragment key={i}>
          {part}
          {i % 2 === 1 && <wbr />}
        </Fragment>
      ))}
    </h3>
  );
}

/** Pixels from the end that still count as "at the bottom" (rounding and sub-pixel scroll positions). */
const BOTTOM = 8;
/** Quiet time after the last tool result before the PR chip is fetched again. */
const PR_CHIP_DELAY = 2000;

// v1b-12: `boot` and the session's decisions, for the diff cards' Accept/Reject.
function ChatList({ boot, feed, session, shown, readOnly, parts, isLead, onSelect, t }: { t: T; boot: Boot; feed: ChatFeed; session: Session; shown: boolean; readOnly: boolean; parts: Section[]; isLead?: (s: Session) => boolean; onSelect?: (id: string) => void }) {
  const scroller = useRef<HTMLDivElement>(null);
  const lastTop = useRef(0);
  const lastHeight = useRef(0);
  // V1A-50: a scroll event fires a frame after the scroll. Rows that change in between would be placed from the
  // position of the last event (the anchor below, and the list's own size adjustments) and undo the user's scroll,
  // so a scroll not yet reported is reported first.
  const catchUp = useCallback(() => {
    const el = scroller.current;
    if (el && el.scrollTop !== lastTop.current) el.dispatchEvent(new Event('scroll'));
  }, []);
  const { state, older } = useChat(feed, session.id, catchUp, !!session.machine, shown);
  // REMOTE-CHAT-01: typed unsupported_version from an older remote host falls back cleanly to raw PTY (never loops).
  useEffect(() => {
    if (session.machine && state.error && parseRefusalCode(state.error) === 'unsupported_version') {
      markOlderRemoteChat(session.id);
    }
  }, [session.id, session.machine, state.error]);
  const skipped = useMemo(() => state.skipped + countUnknownKinds(state.events), [state.skipped, state.events]);
  const built = useMemo(() => buildRows(state.events), [state.events]);
  useEffect(() => publishPrompts(session.id, built), [session.id, built]); // ticket 371: the composer's Up and Down read these
  useEffect(() => claimControls(session.id, built), [session.id, built]); // ticket 1019: the picker's own commands
  const view = useView(); // CHROME: Verbose shows `built` as is; Normal and Thinking fold each turn
  const asking = session.pending.filter((d) => d.kind === 'permission').length; // sixth look: a command whose request waits has not run
  const turnOn = session.attention.working;
  const shownRows = useMemo(() => viewRows(built, view, asking, turnOn), [built, view, asking, turnOn]);
  useEffect(() => void (state.events.length && seenCursor(session.id, state.events[state.events.length - 1].cursor)), [session.id, state.events]);
  // N27: the user's own Stop before any output: Claude writes no record, so the message it stopped reads as interrupted.
  const stop = stoppedAt(session.id);
  const tail = shownRows[shownRows.length - 1];
  const transcript = stop !== undefined && (tail?.kind === 'user' || tail?.kind === 'wakes') && tail.key <= stop && !session.attention.working ? [...shownRows, { kind: 'interrupted' as const, key: tail.key + 0.5 }] : shownRows;
  const stopped = transcript !== shownRows && tail?.kind === 'user' ? tail : null;
  const was = kept.get(session.id);
  const [history, setHistory] = useState(() => new Map<string, History>([...(was?.history ?? [])].map(([id, state]) => [id, { state }])));
  const publish = useCallback((id: string, entry: History) => setHistory((old) => new Map(old).set(id, entry)), []);
  const { items, active: rows, next } = useMemo(() => earlierItems(parts, history, state, transcript, view), [parts, history, state, transcript, view]);
  const previousError = next && history.get(next.id)?.state.error;
  const offset = items.length;
  const loadOlder = () => {
    if (!shown || state.generation === null) return;
    if (!next || next.id === session.id) return older();
    const entry = history.get(next.id);
    if (!entry) publish(next.id, { state: kept.get(next.id)?.state ?? EMPTY });
    else if (!entry.state.error) entry.older?.();
  };
  useEffect(() => {
    const text = stopped && claimReturn(session.id, stopped.key) ? recallable(stopped.text) : '';
    if (text) window.dispatchEvent(new CustomEvent(STOP_RETURN_EVENT, { detail: { id: session.id, text } }));
  }, [session.id, stopped?.key]); // eslint-disable-line react-hooks/exhaustive-deps
  // v2-8b: one fetch when the chat opens, then one 2 s after the last tool result (the core reads up to 20 chat pages per
  // fetch). The timer exists only after a result arrived; a late reply of an older fetch is dropped.
  const results = useMemo(() => state.events.filter((e) => e.data.kind === 'tool_result').length, [state.events]);
  const [prChip, setPrChip] = useState<PrChipData | null>(null);
  const seen = useRef({ session: session.id, results });
  useEffect(() => {
    let live = true;
    const fetch = () => feed.prChip(session.id).then((c) => live && setPrChip(c), () => {});
    const first = seen.current.session !== session.id || seen.current.results === results;
    seen.current = { session: session.id, results };
    const timer = first ? undefined : setTimeout(fetch, PR_CHIP_DELAY);
    if (first) fetch();
    // A PR the Diff panel created for this session: read the chip now.
    const changed = (e: Event) => (e as CustomEvent<{ session: string }>).detail?.session === session.id && fetch();
    window.addEventListener(PR_CHIP_EVENT, changed);
    return () => {
      live = false;
      clearTimeout(timer);
      window.removeEventListener(PR_CHIP_EVENT, changed);
    };
  }, [feed, session.id, results]);
  // Ticket 212 (A9): the queue keeps `working` set while a PermissionRequest or question waits, so a pending decision
  // would read "Working for 1m". A decision that needs the person shows no timer; the tree mark, the header status and the Decisions widget say it (needs 205).
  const asks = !readOnly && session.state === 'running' && session.pending.some((d) => d.kind !== 'stale' && d.kind !== 'background');
  // Look 1117 v13 B N13-S3-1: a turn blocked in `agent ask --wait` waits for an answer, as the tab and header say: no timer either.
  const working = !readOnly && session.attention.working && !session.attention.asking && session.state === 'running' && !asks;
  const compacting = !readOnly && !!session.attention.compacting && session.state === 'running';
  const ready = !readOnly && shownStatus(session) === 'ready' ? readyParts(t, session, !!isLead?.(session)) : null;
  const pending = useMemo(() => ({ session, boot, matched: matches(built, session.pending) }), [session, boot, built]);
  const turns = useMemo(() => turnsOf(rows, !!asks, pending.matched).map((turn) => ({ ...turn, index: turn.index + offset })), [rows, asks, pending.matched, offset]);
  const follow = useRef(was?.follow ?? true);
  const anchor = useRef<Kept['anchor']>(was?.anchor ?? null);
  const [unseen, setUnseen] = useState(false);
  // v2-7: a Search hit to show; older pages load until its event is in, then its row is scrolled to and marked.
  const jump = useJump(session.id);
  const [marked, setMarked] = useState<number | null>(null);
  const [open, setOpen] = useState<Set<string>>(() => new Set(was?.open));
  const openCtx = useMemo(
    () => ({
      has: (k: string) => open.has(k),
      toggle: (k: string) =>
        setOpen((o) => {
          const n = new Set(o);
          if (!n.delete(k)) n.add(k);
          return n;
        }),
    }),
    [open],
  );

  const v = useVirtualizer({
    count: offset + rows.length,
    getScrollElement: () => scroller.current,
    // Hover actions overlay the next row; measurements refine this one-line estimate for wrapped text.
    estimateSize: () => 36,
    getItemKey: (i) => i < offset ? items[i].key : rows[i - offset].key,
    overscan: 8,
    initialMeasurementsCache: was?.sizes,
  });

  /** The first row at the top edge and how far into it the view starts: what must stay put. */
  const remember = () => {
    const el = scroller.current;
    if (!el) return;
    const top = el.scrollTop;
    // All measurements, not the rendered range: right after a prepend that range still describes the old offset.
    const all = v.measurementsCache;
    let lo = 0;
    let hi = all.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (all[mid].end > top) hi = mid;
      else lo = mid + 1;
    }
    const item = all[lo];
    anchor.current = item && item.end > top ? { key: item.key as string | number, offset: top - item.start } : null;
  };

  const onScroll = () => {
    const el = scroller.current;
    if (!el) return;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < BOTTOM;
    // Growth below never changes scrollTop, so only the user moving up leaves follow mode. The list's own correction
    // for rows measured above the view also lowers scrollTop, but always with a new content height (V1A-60b).
    if (atBottom) {
      follow.current = true;
      setUnseen(false);
    } else if (el.scrollTop < lastTop.current && el.scrollHeight === lastHeight.current) follow.current = false;
    lastTop.current = el.scrollTop;
    lastHeight.current = el.scrollHeight;
    remember();
    if (el.scrollTop < 400) loadOlder();
  };

  const total = v.getTotalSize();
  const prevLast = useRef<number | undefined>(was?.lastKey);
  const placed = useRef({ rows, items });
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    // Rows change only through the feed, which reports a pending scroll first (catchUp). A re-measure alone (same rows,
    // positions already consistent with scrollTop) reports it here, or the anchor below would undo it.
    if (placed.current.rows === rows && placed.current.items === items) catchUp();
    placed.current = { rows, items };
    // Something new at the bottom (an older page prepends at the top and does not count).
    const lastKey = rows[rows.length - 1]?.key;
    const grew = prevLast.current !== undefined && lastKey !== prevLast.current;
    prevLast.current = lastKey;
    if (follow.current) {
      el.scrollTop = el.scrollHeight;
      lastTop.current = el.scrollTop;
      lastHeight.current = el.scrollHeight;
      // A short destination has no scroll event until its first earlier page fills the view.
      if (next && el.scrollTop < 400) loadOlder();
      return;
    }
    if (grew) setUnseen(true);
    const a = anchor.current;
    if (!a) return;
    // Older pages and re-measured rows above shift positions: keep the anchor row where it was.
    const key = a.key;
    const i = typeof key === 'string' ? items.findIndex((r) => r.key === key) : rows.findLastIndex((r) => r.key <= key);
    const index = typeof key === 'number' && i >= 0 ? i + offset : i;
    const m = index >= 0 ? v.measurementsCache[index] : undefined;
    if (!m) return;
    const want = m.start + a.offset;
    if (Math.abs(el.scrollTop - want) >= 1) {
      el.scrollTop = want;
      lastTop.current = el.scrollTop;
      lastHeight.current = el.scrollHeight;
    }
    if (next && el.scrollTop < 400) loadOlder();
  }, [rows, items, total, v, catchUp, working, compacting, shown]);

  // The turn rail's jump: the reader leaves the end, the turn's first row goes to the top and is marked for a moment.
  const unmark = useRef<ReturnType<typeof setTimeout>>(undefined);
  const toTurn = (turn: Turn) => {
    follow.current = false;
    anchor.current = null;
    v.scrollToIndex(turn.index, { align: 'start' });
    scroller.current?.dispatchEvent(new Event('scroll')); // as the Search jump below: WebKit reports a scroll late
    setMarked(turn.key);
    clearTimeout(unmark.current);
    unmark.current = setTimeout(() => setMarked((m) => (m === turn.key ? null : m)), 1500);
  };

  // The frame that first shows the newest row inside the view after this chat opened: the long-chat open figure reads this mark (scripts/measure/measurelib.py chat_open).
  // Checked once a frame for 5 s at most (a reader scrolled up in a kept chat never shows it).
  const drawn = useRef(false);
  const lastIndex = offset + rows.length - 1;
  useEffect(() => {
    if (drawn.current || !shown || lastIndex < 0) return;
    const until = performance.now() + 5000;
    const look = () => {
      const el = scroller.current;
      const a = el?.getBoundingClientRect();
      const b = el?.querySelector(`.crow[data-index="${lastIndex}"]`)?.getBoundingClientRect();
      if (a && b && b.bottom > a.top && b.top < a.bottom) {
        drawn.current = true;
        performance.mark(`nunchiro:chat-drawn ${session.id}`);
      } else if (performance.now() < until) frame = requestAnimationFrame(look);
    };
    let frame = requestAnimationFrame(look);
    return () => cancelAnimationFrame(frame);
  }, [shown, lastIndex, session.id]);

  // v2-7
  useEffect(() => {
    if (!jump || state.generation === null || !shown) return;
    if ((state.events[0]?.cursor ?? 1) > jump.cursor && state.before !== null) return older();
    // Cards follow the reply visually; resolve the source cursor before looking in display order.
    const hit = built.findLast((r) => r.key <= jump.cursor);
    const i = hit ? rows.findIndex((r) => r.key === hit.key || (r.kind === 'summary' && r.rows.some((step) => step.key === hit.key))) : -1;
    if (i >= 0) {
      follow.current = false;
      anchor.current = null;
      v.scrollToIndex(offset + i, { align: 'center' });
      // The list reads its offset from scroll events, which WebKit delivers a frame late. A row measured in between is
      // then corrected from the old offset (near the bottom) and undoes the jump, and the list never retries. Tell it now.
      scroller.current?.dispatchEvent(new Event('scroll'));
      setMarked(rows[i].key);
    }
    doneJump(session.id, jump);
  }, [jump, state, built, rows, v, older, shown, session.id, offset]);

  // The latest of everything kept, written on unmount (the cleanup must not close over a stale render).
  const now = useRef({ state, open, v, history });
  now.current = { state, open, v, history };
  useEffect(() => {
    const id = session.id;
    return () => {
      const c = now.current;
      // follow, anchor and prevLast change without a render (onScroll), so they are read here, not at render time.
      kept.delete(id);
      const history = new Map([...c.history].map(([id, entry]) => [id, entry.state]));
      kept.set(id, { state: c.state, history, open: c.open, follow: follow.current, anchor: anchor.current, lastKey: prevLast.current, sizes: c.v.measurementsCache });
      if (kept.size > KEPT_MAX) kept.delete(kept.keys().next().value!);
    };
  }, [session.id]);

  // The box changes height (the answer strip appears or goes, V1A-60b) or width (the lines under the rows wrap taller, and
  // the rows' total does not say so): a chat that follows stays at the bottom.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    // Reading scrollHeight here lays the page out again. While a lazy stylesheet loads, WebKit holds style changes back from
    // its own frames, so that layout applies the waiting ones and resizes other observed boxes in the same pass: WebKit then
    // reports a ResizeObserver loop. The first report carries no change (the chat is already placed), so it reads nothing.
    let height = el.offsetHeight;
    let width = el.offsetWidth;
    const ro = new ResizeObserver(([entry]) => {
      const box = entry.borderBoxSize[0];
      const nextHeight = box?.blockSize ?? el.offsetHeight;
      const nextWidth = box?.inlineSize ?? el.offsetWidth;
      if (Math.abs(nextHeight - height) < 1 && Math.abs(nextWidth - width) < 1) return;
      height = nextHeight;
      width = nextWidth;
      if (!follow.current) return;
      el.scrollTop = el.scrollHeight;
      lastTop.current = el.scrollTop;
      lastHeight.current = el.scrollHeight;
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const toBottom = () => {
    follow.current = true;
    setUnseen(false);
    v.scrollToIndex(lastIndex, { align: 'end' });
    requestAnimationFrame(() => scroller.current && (scroller.current.scrollTop = scroller.current.scrollHeight));
  };

  // Ticket 603: a session that failed before any turn (its agent is not installed) has no version to warn about. Ticket 605:
  // after a core restart that session reads `exited`, so any ended session with no row drops the band.
  const banner = state.banner?.data.kind === 'version_banner' && !(session.state !== 'running' && rows.length === 0) ? state.banner.data : null;
  // v25-empty: a live session with no messages shows the empty-state block above the composer. An ended session keeps
  // the plain sentence: it invites no typing. A working turn clears the block at once: the first message is in flight.
  const emptyChat = !readOnly && state.generation !== null && rows.length === 0 && !banner && !session.attention.working && !offset;
  // Ticket 212 (A5): a session that works but has no transcript to read says why, instead of an empty chat. A fresh
  // session that has not been asked anything yet keeps the start screen above: it has no transcript either, by design.
  const notranscript = !readOnly && session.state === 'running' && session.attention.working && state.generation !== null && rows.length === 0 && !banner && state.noTranscript !== null;
  return (
    <Tr.Provider value={t}>
    <div className="chat" data-off={shown ? undefined : ''} data-readonly={readOnly ? '' : undefined} inert={!shown} aria-hidden={!shown} data-session={session.id}>
      {banner && (
        <div className="vbanner" role="status">
          <span>
            <b>
              {banner.agent} {banner.version}
            </b>{' '}
            {t('chat.banner.tail', { extra: skipped ? ` · ${t('chat.skipped')}` : '' })}
          </span>
          {!readOnly && (
            <button className="btn p" onClick={() => paneShow(session.id, 'pty', true)}>
              {t('chat.openTerminal')}
            </button>
          )}
        </div>
      )}
      <PrChip chip={prChip} now={Date.now()} from={{ id: session.id, shell: session.kind === 'shell' }} t={t} />
      <div className="cview">
        {!banner && skipped > 0 && <span className="skipped dim">{t('chat.skipped')}</span>}
        {/* Ticket 473: a session with no transcript has nothing to view in another way, so the view switch is not shown. */}
        {built.length > 0 && (
          <button className="btn" aria-label={t('chat.view.aria', { view: t(VIEW_LABEL[view]) })} data-tip={t('chat.view.tip', { key: keyText('chat.cycleView') })} onClick={cycleView}>
            {/* b2-S3-2 (look 1117 v4f): a list mark says this is how the transcript is shown, not a permission mode. */}
            <Icon name="list-unordered" size={12} />
            {t(VIEW_LABEL[view])}
          </button>
        )}
      </div>
      {parts.map(({ session: previous }, i) => previous.id !== session.id && history.has(previous.id) && parts.findIndex((part) => part.session.id === previous.id) === i && (
        <Earlier key={previous.id} feed={feed} session={previous} shown={shown} catchUp={catchUp} initial={history.get(previous.id)!.state} publish={publish} />
      ))}
      {next && previousError && (
        <div className="chaterr light-bad light-edge" role="alert">
          <span>{t('err.olderNotLoaded', { error: plainError(t, previousError) })}</span>
          <button className="btn" onClick={() => feed.retry(next.id)}>{t('chat.retry')}</button>
          <ErrorDetails t={t} details={previousError} />
        </div>
      )}
      {state.error && (
        <div className="chaterr light-bad light-edge" role="alert">
          <span>{t(state.older ? 'err.olderNotLoaded' : 'chat.error', { error: plainError(t, state.error) })}</span>
          <button className="btn" onClick={() => feed.retry(session.id)}>
            {t('chat.retry')}
          </button>
          {!readOnly && (
            <button className="btn" onClick={() => paneShow(session.id, 'pty', true)}>
              {t('chat.terminal')}
            </button>
          )}
          <ErrorDetails t={t} details={state.error} />
        </div>
      )}
      <div className="cscroll" ref={scroller} onScroll={onScroll}>
        {emptyChat && (
          <div className="empty">
            <div className="ehead">
              {/* Verify look 11-16 (A9, C7): an agent that asks before anything else (Claude's folder-trust question)
                  left "What should we build?" over a composer that could not send; a teammate's seat is asked what
                  it should do, not what to build in its folder. */}
              <Headline text={stateOf(session) === 'waiting' ? t('chat.empty.waitTitle', { name: session.label || t('chat.theAgent') }) : session.teammate ? t('chat.empty.seatTitle', { name: session.label || t('chat.theAgent') }) : t('chat.empty.title', { project: baseName(session.project) })} />
              {/* Ticket 1097: the terminal at the side opens only for what the card above the composer cannot answer (pane/store.ts blocked). */}
              {/* Ticket 1130 B-L3: a conversation "New conversation" just opened says what it keeps (the mockup's quiet line). */}
              <p>{stateOf(session) !== 'waiting' && freshSeats.has(session.id) ? t('lead.newConvSame', { name: session.label || t('chat.theAgent') }) : t(stateOf(session) !== 'waiting' ? 'chat.empty.hint' : session.pending.some((d) => d.kind === 'question' || d.kind === 'permission') && !blocked(session) ? 'chat.empty.waitCard' : session.pending.some((d) => trustYes(d) >= 0) && !blocked(session) ? 'chat.empty.waitAnswer' : 'chat.empty.waitHint')}</p>
            </div>
          </div>
        )}
        {/* An ended session invites no typing: it keeps the plain sentence. Ticket 603: not when the problem card above says why
            it failed ("the transcript shows here once written" is never true for an agent that did not start). */}
        {!emptyChat && !offset && readOnly && state.generation !== null && rows.length === 0 && !banner && !(session.state === 'failed' && session.problem) && (
          <div className="empty ro">{t('chat.empty', { name: session.label || t('chat.theAgent') })}</div>
        )}
        {/* Coordinator turnover: the session that took over says so above its first row (lead/Turnover.tsx). */}
        <TurnoverLine t={t} session={session} />
        <Open.Provider value={openCtx}>
          <Pending.Provider value={pending}>{/* v1b-12 */}
          <div className="clist" role="feed" aria-label={t('chat.feed')} aria-busy={state.generation === null} style={{ height: total }}>
            {v.getVirtualItems().map((it) => {
              const earlier = items[it.index];
              const row = rows[it.index - offset];
              return (
                <div key={it.key} ref={v.measureElement} data-index={it.index} data-key={it.key} data-hit={it.key === marked ? '' : undefined /* v2-7 */} className="crow" role="article" style={{ transform: `translateY(${it.start}px)` }}>
                  <div className="cin">
                    {!earlier ? (
                      <RowView row={row} session={session.id} messageId={`${state.generation}:${row.key}`} live={turnOn && it.index === lastIndex} />
                    ) : 'from' in earlier ? (
                      <HandoffLine from={earlier.from} to={earlier.to} />
                    ) : (
                      <Pending.Provider value={{ session: earlier.session, boot, matched: new Map() }}>
                        <RowView row={earlier.row} session={earlier.session.id} messageId={`${earlier.generation}:${earlier.row.key}`} historical />
                      </Pending.Provider>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
          </Pending.Provider>{/* v1b-12 */}
        </Open.Provider>
      {/* A new bot's first chat: its SOUL card and its seat card follow the last row (bots/FirstChat.tsx). */}
      {!readOnly && session.teammate && !session.machine && <FirstChat t={t} session={session} working={session.attention.working} />}
      {/* Coordinator turnover: the old session writes its note, or its handoff check failed and waits for a pick. */}
      {!readOnly && <TurnoverCard t={t} session={session} shown={shown} />}
      {/* Project notes: design first's line and the coordinator's open question (projectnotes/DesignFirst.tsx). */}
      {!readOnly && <DesignFirst t={t} session={session} />}
      {/* A question the core asks the owner in this conversation (an item question): option chips and own words. */}
      {!readOnly && <ReplyAsks t={t} session={session} boot={boot} />}
      {/* Always present, so a screen reader hears the row that appears in it (a live region added with its text is often skipped). */}
      <div className="wlive" role="status">
        {compacting ? <Compacting t={t} /> : working && !emptyChat ? <Working key={session.attention.working_since ?? 0} t={t} since={session.attention.working_since} activity={session.attention.activity} /> : null}
      </div>
      {!compacting && !(working && !emptyChat) && ready && (
        <ReadyStrip
          parts={ready}
          onOpen={() => {
            onSelect?.(session.id);
            openInspector('lineage');
          }}
        />
      )}
      {notranscript && (
        <div className="wline notrans" role="status">
          {t('chat.noTranscript', { reason: state.noTranscript! })}
        </div>
      )}
      </div>
      <TurnRail t={t} turns={turns} scroller={scroller} measured={() => v.measurementsCache} total={total} more={state.before !== null || !!next} older={loadOlder} onJump={toTurn} />
      <PlanStrip events={state.events} session={session.id} /> {/* needs 168: above the composer, in the chat column */}
      {shown && !readOnly && <SelectionQuote session={session} scroller={scroller} t={t} />}
      {unseen && (
        <button className="newchip" onClick={toBottom}>
          {t('chat.newBelow')}
        </button>
      )}
    </div>
    </Tr.Provider>
  );
}

/** Mounted per open agent tab: its chat (kept, hidden, for 30 s after it was shown, then dropped; pages, expanded rows and place are kept in `kept`). An
 * ended session has no terminal: its chat is all there is, read-only, and App disables the composer with a reason (V1A-59). */
function ChatPane({ boot, session, active, all, isLead, onSelect, t }: { t: T; boot: Boot; session: Session; active: boolean; all: Session[]; isLead?: (s: Session) => boolean; onSelect?: (id: string) => void }) {
  const olderRemote = useOlderRemoteChat(session.id);
  const live = isLive(session);
  const warm = useWarm(active && !olderRemote);
  const parts = useMemo(() => sections(chain(session, all)), [session, all]);
  if (olderRemote || !warm) return null;
  return <ChatList boot={boot} feed={chatFeed(boot)} session={session} shown={active} readOnly={!live} parts={parts} isLead={isLead} onSelect={onSelect} t={t} />;
}

/** One ChatPane per open tab whose session has a transcript (07a's pane mounts this beside its terminals). */
export function ChatPanes({ boot, sessions, active, all = [], isLead, onSelect, t }: { t: T; boot: Boot; sessions: (Session | undefined)[]; active: string | null; all?: Session[]; isLead?: (s: Session) => boolean; onSelect?: (id: string) => void }) {
  return sessions.filter((s): s is Session => hasTranscript(s)).map((s) => <ChatPane key={s.id} boot={boot} session={s} active={active === s.id} all={all} isLead={isLead} onSelect={onSelect} t={t} />);
}

