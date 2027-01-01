// V2.5-69 (ticket 289, needs 208): the watch grid. Four columns derived from state (watch.ts), a lane per project when
// more than one project shows, glanceable cards, and a click that opens the card's detail in place (WatchDetail).
// Column layout and "None" for an empty column follow Orca's agent board (dashboard-popout, MIT, Lovecast Inc.; notice and
// commit in watch.ts).
import { Fragment, useContext, useEffect, useState, useSyncExternalStore, type FocusEvent, type KeyboardEvent, type PointerEvent, type ReactNode, type RefObject } from 'react';
import { Route } from './Route';
import type { CoreClient, PrView } from '../api';
import { pullUrl, type PrChipData } from '../chat/PrChip';
import type { Key } from '../i18n';
import { Icon } from '../icons/Icon';
import { composing } from '../keys';
import { sessionName } from '../Sidebar';
import { REFRESH_MS, wordOf } from '../tree/kids';
import { status, type Kid, type Session } from '../types';
import type { T } from './Board';
import { base, broken, cardAgent, doneAt, inReview, unmark, yourTurn, type Lane } from './tasks';
import { imageLink, MockupMark } from './CardDetailExtras';
import { PrView as PrDialog } from '../pr/PrView';
import { agentSession, Bdot, hasGlyph, Logo, type CardCtx } from './CardView';
import { RefLink, WaitsOn } from './CardParts';
import { failedWords } from './FailedRun';
import { CardProgress, itemPull, type CardPrLook } from './CardProgress';
import { keyOf, type Card, type Column } from './model';
import { RoadCardContext } from './road';
import { startCard } from './CardEditor';
import { elapsed, firstRequestOf, morph, summaryOf, type Bucket } from './watch';
import { kindOf, kindOfChip, peekPrView, readChip, STATE_PRESENTATION } from './prFacts';
import { Archive, DoneDays } from './Archive';
import { ColIcon, type ColIconKind } from './Columns';
import './watch.css';

export const BUCKET_ICON: Record<Bucket, ColIconKind> = {
  attention: 'needs_decision',
  working: 'working',
  next: 'todo',
  done: 'done',
  idle: 'idle',
};

/** A subagent's mark; `unknown` with a start time reads as working, as its word does (tree/kids.tsx). */
const KID_MARK: Record<Kid['state'], string> = { working: 'working', done: 'done', failed: 'failed', unknown: 'working' };

export const bucketWord = (t: T, b: Bucket) => t(`board.watch.col.${b}`);
/** "1 card", "2 cards": the singular form for one, the plural otherwise (other languages pick by their own rules in `t`). */
export const cardCount = (t: T, n: number) => t(n === 1 ? 'board.watch.cards.one' : 'board.watch.cards.other', { n });
export function ago(t: T, ms: number) {
  const { unit, n } = elapsed(ms);
  return t(`board.watch.ago.${unit}`, { n });
}

const chipCache = new WeakMap<CoreClient, Map<string, PrChipData | null>>();
let chipVersion = 0;
const chipWatchers = new Set<() => void>();
const watchChips = (f: () => void) => (chipWatchers.add(f), () => void chipWatchers.delete(f));
const chipTick = () => chipVersion;
function rememberChip(core: CoreClient, sid: string, value: PrChipData | null) {
  let map = chipCache.get(core);
  if (!map) chipCache.set(core, (map = new Map()));
  map.set(sid, value);
  chipVersion++;
  chipWatchers.forEach((f) => f());
}
const peekChip = (core: CoreClient, sid: string) => chipCache.get(core)?.get(sid) ?? null;

const CHECKS_LOOK = {
  pass: { label: 'pr.checks.pass' as Key, tone: 'var(--ok)', bad: false },
  fail: { label: 'pr.checks.fail' as Key, tone: 'var(--bad)', bad: true },
  pending: { label: 'pr.checks.pending' as Key, tone: 'var(--run)', bad: false },
};
function workingPrLook(chip: PrChipData | null, view: PrView | null): { label: Key; tone: string; bad?: boolean } | null {
  if (view) {
    const kind = kindOf(view);
    if (kind === 'open' && view.checks !== 'none') return CHECKS_LOOK[view.checks];
    return { ...STATE_PRESENTATION[kind], bad: kind === 'closed' };
  }
  if (!chip) return null;
  const { kind, checks } = kindOfChip(chip);
  if (kind === 'open' && checks && checks !== 'none') return CHECKS_LOOK[checks];
  return { ...STATE_PRESENTATION[kind], bad: kind === 'closed' };
}

/** Pull request chip on any card (all columns) from snapshot or cached window data (no extra request). */
function useCardPr(core: CoreClient, card: Card, bucket: Bucket, donePr: ReturnType<typeof usePrChip>): CardPrLook | null {
  useSyncExternalStore(watchChips, chipTick);
  if (card.source === 'item') return itemPull(card);
  const sid = card.source === 'session' ? card.session_id : card.source === 'manual' ? (card.attachments?.[0]?.session_id ?? card.session_id) : null;
  const cached = (bucket === 'done' ? donePr?.chip : null) ?? (sid ? peekChip(core, sid) : null);
  const url = (cached && pullUrl(cached.url)) || (card.ref ? pullUrl(card.ref) : null);
  if (!url) return null;
  const look = workingPrLook(cached, peekPrView(core, url));
  return { number: url.split('/').pop()!, url, look, bad: look?.bad };
}

/** A card's pull-request chip (ticket 177's `pr_chip`), asked once per change of the card: from its session, or its first attached one. */
export function usePrChip(core: CoreClient, card: Card, on = true): { chip: PrChipData; url: string; number: string } | null {
  const sid = card.source === 'session' ? card.session_id : card.source === 'manual' ? (card.attachments?.[0]?.session_id ?? card.session_id) : null;
  const [chip, setChip] = useState<PrChipData | null>(() => (on && sid ? peekChip(core, sid) : null));
  useEffect(() => {
    setChip(on && sid ? peekChip(core, sid) : null);
    if (!on || !sid) return;
    let active = true;
    void readChip(core, sid).then(
      (value) => {
        rememberChip(core, sid, value);
        if (active) setChip(value);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [core, sid, on, card.updated_at]);
  const url = chip && pullUrl(chip.url);
  return chip && url ? { chip: { ...chip, url }, url, number: url.split('/').pop()! } : null;
}

/** The card's summary and first user request from its agent's transcript, asked once per change; null on any failure. */
/** The session whose last message a card may show: a session card's own, a task card's first attached agent. */
export const agentOf = (card: Card) => (card.source === 'manual' ? (card.attachments?.[0]?.session_id ?? null) : (card.session_id ?? card.attachments?.[0]?.session_id ?? null));
export function useTranscriptBrief(core: CoreClient, sessionId: string | null, refresh: string): { summary: string | null; goal: string | null } {
  const [brief, setBrief] = useState<{ summary: string | null; goal: string | null }>({ summary: null, goal: null });
  useEffect(() => {
    setBrief({ summary: null, goal: null });
    if (!sessionId) return;
    let active = true;
    void core.request({ op: 'chat_page', id: sessionId }).then(
      (reply) => {
        if (!active) return;
        const events = (reply as { page?: { events?: { data?: Record<string, unknown> }[] } }).page?.events ?? [];
        setBrief({ summary: summaryOf(events), goal: firstRequestOf(events) });
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [core, sessionId, refresh]);
  return brief;
}
export function useSummary(core: CoreClient, sessionId: string | null, refresh: string): string | null {
  return useTranscriptBrief(core, sessionId, refresh).summary;
}

/**
 * The card's subagents (the tree's `subagents` read, ticket 297 item 2): asked for a running agent session only (a shell reports
 * none), once and then at the tree's own pace while the card shows. Read only; the same list the session row folds under itself.
 * Child sessions linked by `parent` are not here: the card does not know the session list.
 */
export function useCardKids(core: CoreClient, session: Session | undefined): Kid[] {
  const [kids, setKids] = useState<Kid[]>([]);
  const id = session && session.kind !== 'shell' && session.state === 'running' ? session.id : null;
  useEffect(() => {
    setKids([]);
    if (!id) return;
    let live = true;
    const read = () =>
      void core.request({ op: 'subagents', id }).then(
        (r) => {
          const got = (r as { kids?: unknown }).kids;
          const next = Array.isArray(got) ? (got as Kid[]) : []; // a reply that is not a list says "none", as the tree's read does
          if (live) setKids((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
        },
        () => live && setKids([]), // an unanswered read drops the list, as the tree's does: no stale children
      );
    read();
    const timer = window.setInterval(read, REFRESH_MS);
    return () => ((live = false), window.clearInterval(timer));
  }, [core, id]);
  return kids;
}

export function WatchCard({ t, core, card, session, bucket, open, showProject, showMockup, ctx, road, hideWaits, onOpen, onKeyDown }: { t: T; core: CoreClient; card: Card; session?: Session; bucket: Bucket; open: boolean; showProject: boolean; showMockup?: boolean; ctx: Pick<CardCtx, 'cards' | 'columns' | 'coordinator' | 'fields' | 'sessions'>; road?: boolean; hideWaits?: ReadonlySet<string>; onOpen: () => void; onKeyDown: (e: KeyboardEvent) => void }) {
  const roadCard = useContext(RoadCardContext);
  const deferred = !!roadCard?.place.deferred;
  const numbered = !deferred && !roadCard?.showStage && roadCard?.place.position != null && bucket === 'next';
  const key = keyOf(card);
  const title = card.source === 'session' && session ? sessionName(session) : card.title;
  const pr = usePrChip(core, card, bucket === 'done');
  const cardPr = useCardPr(core, card, bucket, pr);
  const [prOpen, setPrOpen] = useState<string | null>(null);
  const live = card.source === 'session' && session ? status(session) : null;
  const dot = live ?? (card.stale ? 'stale' : card.state ?? (bucket === 'done' || bucket === 'working' ? BUCKET_ICON[bucket] : card.source === 'manual' ? 'todo' : undefined));
  const you = yourTurn(card, session);
  const named = agentSession(card, ctx.sessions);
  const bad = broken(card, session);
  // The one fact line of a Done card (V2.5-34h keeps the outcome): the PR's state and number, else the receipt.
  const prFact = pr && `${t(STATE_PRESENTATION[kindOfChip(pr.chip).kind].label)} #${pr.number}`;
  // Look 1117 v13 Home S3: a task closed by the core has no commit (`sha` "-", board/mod.rs `move_task_cards`): no "- ·".
  const receipt = card.receipt && [card.receipt.sha === '-' ? '' : card.receipt.sha.slice(0, 7), card.receipt.result].filter(Boolean).join(' · ');
  const fact = bucket === 'done' ? [prFact, receipt].filter(Boolean).join(' · ') : '';
  // A Done card's age is the age of its close or arrival; without one its head says so, and no other time stands in.
  const since = bucket === 'done' && !inReview(card, ctx.columns) ? doneAt(card) : (card.last_moved_at ?? card.updated_at);
  const meta = [card.source === 'session' ? cardAgent(session) : card.source !== 'run' && t('board.word.manual'), since !== null && ago(t, Date.now() - since)].filter(Boolean).join(' · ');
  const kids = useCardKids(core, session);
  // Look 1117 v5 (B-S2-1): a task card's own session is the one that made it (a lead), whose last words are about another
  // task. A card shows the core's words for it (its note, its task's outcome), never a session's last message; the title
  // alone is not said twice. Plain words, never raw markdown.
  const words = card.source === 'run' ? failedWords(t, card) : unmark(card.note || card.text || '');
  const note = words === card.title ? '' : words;
  const [subs, setSubs] = useState(false);
  // Click and Enter/Space open the detail through the card's morph (watch.ts): the card is the old state, the panel the new one.
  const launch = (from: HTMLElement) => morph(from, onOpen, () => document.querySelector<HTMLElement>('.wdetail'));
  const press = (e: KeyboardEvent<HTMLElement>) => {
    if (e.target === e.currentTarget && (e.code === 'Enter' || e.code === 'Space') && !composing(e.nativeEvent) && !e.altKey && !e.metaKey && !e.ctrlKey) {
      e.preventDefault();
      launch(e.currentTarget.closest<HTMLElement>('.wcard') ?? e.currentTarget);
    } else onKeyDown(e);
  };
  // Look v35 b S3-3 (inventory 4.5.17/4.5.18): the ref link and "waits on" as on the columns card; outside the card's
  // button, so a link is never nested in it.
  const ref = ctx.fields.ref && card.ref;
  const waits = ctx.fields.waits ? (card.waits_on ?? []).filter((id) => !hideWaits?.has(id)) : [];
  const count = t(kids.length === 1 ? 'board.watch.subagents.one' : 'board.watch.subagents.other', { n: kids.length });
  const prUrl = cardPr?.url ?? null;
  const cardAria = t('board.watch.cardAria', { title, bucket: bucketWord(t, bucket) });
  const cardData = {
    'data-menu': card.source === 'run' ? undefined : 'board', // none of the menu's commands fits a run
    'data-menu-session': session?.id,
    'data-menu-arg': key,
    'data-card': key,
    'data-source': card.source,
    'data-bucket': bucket,
    'data-you': (!deferred && you) || undefined,
    'data-bad': bad || undefined,
    'data-open': open || undefined,
  };
  const body = (
    <>
      <span className="wt">
        {/* Inventory N011: your turn is the shield the columns view and the tree row draw (CardView, V2.5-82), also for a task
            under Needs you, which has no state of its own. Broken is the x-circle: with the left edge gone (BRD-1) the
            glyph is its non-colour cue. */}
        {deferred ? (
          <span className="bcol-ic" data-col-icon="deferred" aria-hidden="true">
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" focusable="false">
              <path d="M6 4v8M10 4v8" />
            </svg>
          </span>
        ) : bad ? (
          <Bdot s="bad" />
        ) : you || bucket === 'attention' ? (
          <Bdot s="you" />
        ) : numbered ? (
          <i className="road-num" aria-hidden="true">{roadCard.place.position}</i>
        ) : dot && (!road || dot !== 'todo') ? (
          hasGlyph(dot) && (live || dot !== 'waiting') ? <Bdot s={dot} /> : <i className="st" data-s={dot} aria-hidden />
        ) : (
          road && <ColIcon kind="todo" />
        )}
        <span className="wtt" title={title}>
          {title}
        </span>
      </span>
      {note && (
        <span className="wnote" title={note}>
          {note}
        </span>
      )}
      {fact && (
        <span className="wfact" title={fact}>
          {fact}
        </span>
      )}
      <CardProgress t={t} core={core} card={card} sessions={ctx.sessions} hidePr={!!prUrl} />
      <span className="wmeta dim">
        {named && <Logo s={named} />}
        {meta}
        {card.source === 'item' && card.ready_now && <span className="btag" data-ready>{t('board.ready.word')}</span>}
        {showMockup && imageLink(card) && <MockupMark t={t} />}
        {showProject && card.project && <span className="btag" title={card.project}> {base(card.project)}</span>}
      </span>
    </>
  );
  return (
    <div className="wcell">
      {prUrl && cardPr ? (
        <div className="wcard" tabIndex={-1} {...cardData}>
          <div
            className="wcard-main"
            role="button"
            tabIndex={0}
            aria-expanded={open}
            aria-label={cardAria}
            onClick={(e) => launch(e.currentTarget.closest<HTMLElement>('.wcard') ?? e.currentTarget)}
            onKeyDown={press}
          >
            {body}
          </div>
          <button type="button" className="wpr" data-bad={cardPr.bad || undefined} title={prUrl} onClick={() => setPrOpen(prUrl)}>
            {cardPr.look && <i style={{ background: cardPr.look.tone }} aria-hidden />}#{cardPr.number}
            {cardPr.look ? ` ${t(cardPr.look.label)}` : ''}
          </button>
        </div>
      ) : (
        <div className="wcard" role="button" tabIndex={0} aria-expanded={open} aria-label={cardAria} {...cardData} onClick={(e) => launch(e.currentTarget)} onKeyDown={press}>
          {body}
        </div>
      )}
      <Route t={t} core={core} card={card} sessions={ctx.sessions} />
      {(ref || waits.length > 0) && (
        <span className="bmt wmt">
          {ref && <RefLink t={t} card={card} fallback={ctx.coordinator} />}
          <WaitsOn t={t} ids={waits} cards={ctx.cards} />
        </span>
      )}
      {/* Ticket 991 B16: a task card with no live session says how to start one, on the card itself. */}
      {card.source === 'manual' && bucket !== 'done' && !session && !card.attachments?.some((a) => a.state) && (
        <button type="button" className="wsub" title={t('board.start.hint')} onClick={() => startCard(card)}>
          <Icon name="plus" size={10} />
          {t('board.start.button')}
        </button>
      )}
      {kids.length > 0 && (
        <button type="button" className="wsub" aria-expanded={subs} aria-label={count} title={count} onClick={() => setSubs(!subs)}>
          <Icon name="chevron-right" size={10} />
          {count}
        </button>
      )}
      {subs && kids.length > 0 && (
        <ul className="wkids" aria-label={t('board.watch.subs.list', { title })}>
          {kids.map((k) => (
            <li key={k.id} className="wkid" data-state={k.state} title={k.label}>
              {(k.state !== 'unknown' || k.started_at !== undefined) && <Bdot s={KID_MARK[k.state]} />}
              {session && <Logo s={session} />}
              <span className="wkn">{k.label}</span>
              <span className="wks dim">{wordOf(k, Date.now(), t)}</span>
            </li>
          ))}
        </ul>
      )}
      {prOpen && <PrDialog url={prOpen} from={named ? { id: named.id, shell: named.kind === 'shell' } : undefined} core={core} t={t} onClose={() => setPrOpen(null)} />}
    </div>
  );
}

const FOLD_KEY = 'nunchiro.board.watch.folded';
function loadFolded(): Set<string> {
  try {
    const raw = JSON.parse(localStorage.getItem(FOLD_KEY) ?? '[]');
    return new Set(Array.isArray(raw) ? raw.filter((k): k is string => typeof k === 'string') : []);
  } catch {
    return new Set();
  }
}

/** Ticket 1090: Done cards sit under day heads and `old` ones (outside the period) in the Archive fold, as the columns view does (1066). `period`: the button that sets the period; it stands above the cards of Done in the first open lane, else above the fold. */
export function WatchGrid({
  t,
  columns,
  buckets,
  lanes,
  counts,
  bucketOf,
  cell,
  old,
  now,
  period,
  outside,
  laneHead,
  gridRef,
  dragging,
  relDim,
  relOf,
  nextDrop,
  nextFooter,
  onPointerDown,
  onPointerOver,
  onPointerLeave,
  onFocus,
  onBlur,
}: {
  t: T;
  columns: Column[];
  buckets: Bucket[];
  lanes: Lane[];
  counts: Map<Bucket, number>;
  bucketOf: (card: Card) => Bucket;
  cell: (card: Card, bucket: Bucket) => ReactNode;
  old: Card[];
  now: number;
  period: ReactNode;
  outside: boolean;
  laneHead?: (lane: Lane, open: boolean, fold: () => void) => ReactNode;
  gridRef?: RefObject<HTMLDivElement | null>;
  dragging?: boolean;
  relDim?: boolean;
  relOf?: (key: string) => 'self' | 'peer' | 'other' | undefined;
  nextDrop?: boolean | string;
  nextFooter?: ReactNode;
  onPointerDown?: (e: PointerEvent) => void;
  onPointerOver?: (e: PointerEvent) => void;
  onPointerLeave?: () => void;
  onFocus?: (e: FocusEvent) => void;
  onBlur?: (e: FocusEvent) => void;
}) {
  const [folded, setFolded] = useState<Set<string>>(loadFolded);
  const fold = (key: string) =>
    setFolded((f) => {
      const next = f.has(key) ? new Set([...f].filter((k) => k !== key)) : new Set([...f, key]);
      try {
        localStorage.setItem(FOLD_KEY, JSON.stringify([...next]));
      } catch {
        // storage blocked: fold lasts for this window only
      }
      return next;
    });
  const rows: (Lane | null)[] = lanes.length ? lanes : [null];
  const isOpen = (lane: Lane | null) => !lane || lane.kind === 'all' || !folded.has(lane.key);
  const top = rows.find(isOpen);
  return (
    <div
      ref={gridRef}
      className="wcols"
      data-road-dragging={dragging ? 'true' : undefined}
      data-rel-dim={relDim ? 'true' : undefined}
      style={{ gridTemplateColumns: `repeat(${buckets.length}, minmax(140px, 1fr))` }}
      onPointerDown={onPointerDown}
      onPointerOver={onPointerOver}
      onPointerLeave={onPointerLeave}
      onFocus={onFocus}
      onBlur={onBlur}
    >
      {buckets.map((b) => (
        <div key={b} className="wch" data-bucket={b}>
          <ColIcon kind={BUCKET_ICON[b]} />
          <b title={bucketWord(t, b)}>{bucketWord(t, b)}</b>
          <span className="bcount dim" aria-label={cardCount(t, counts.get(b) ?? 0)}>
            {counts.get(b) ?? 0}
          </span>
        </div>
      ))}
      {rows.map((lane) => {
        const open = isOpen(lane);
        return (
          <Fragment key={lane?.key ?? ''}>
            {lane && lane.kind !== 'all' && (laneHead?.(lane, open, () => fold(lane.key)) ?? (
              <div className="wlane" data-lane={lane.key}>
                <button type="button" className="blfold" aria-expanded={open} onClick={() => fold(lane.key)}>
                  <Icon name="chevron-right" size={10} />
                  <span className="blname" title={lane.name || t('board.lane.none')}>
                    {lane.name || t('board.lane.none')}
                  </span>
                </button>
                <span className="dim">{cardCount(t, lane.cards.length)}</span>
              </div>
            ))}
            {open &&
              buckets.map((b) => {
                const cards = (lane?.cards ?? []).filter((c) => bucketOf(c) === b);
                const item = (c: Card) => (
                  <li key={keyOf(c)} data-rel={relOf?.(keyOf(c))}>
                    {cell(c, b)}
                  </li>
                );
                return (
                  <div key={b} className="wcol" data-bucket={b} data-lane={lane?.key ?? ''} data-road-drop={b === 'next' && (nextDrop === true || (typeof nextDrop === 'string' && lane?.key === nextDrop)) ? 'cell' : undefined}>
                    {b === 'done' && lane === top && period}
                    {cards.length ? (
                      <ul className="wcards">{b === 'done' ? <DoneDays t={t} cards={cards} columns={columns} now={now} item={item} /> : cards.map(item)}</ul>
                    ) : (
                      <p className="wnone dim">{t('board.watch.empty')}</p>
                    )}
                    {b === 'next' && lane === top && nextFooter}
                  </div>
                );
              })}
          </Fragment>
        );
      })}
      {old.length > 0 &&
        buckets.map((b) => (
          <div key={b} className="wcol" data-bucket={b} data-archive-cell>
            {b === 'done' && top === undefined && period}
            {b === 'done' && <Archive t={t} cards={old} outside={outside} />}
          </div>
        ))}
    </div>
  );
}
