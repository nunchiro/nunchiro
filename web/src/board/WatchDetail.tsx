// V2.5-69 (ticket 289, needs 208) + M2 BRD-3: unified right-docked panel (Details / History / Terminal) beside the Board grid
// in both Columns and Watch views. The title and the status line stand on every tab. Details is Briefing.tsx;
// Terminal shows the session's screen to read, as the Team board's drawer does; History shows chronological from -> to entries with timestamps and Undo without expanding card heights.
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from 'react';
import type { WindowCtx } from '../layout/windows';
import { hasRefusalCode, type CoreClient, type PrView } from '../api';
import { Icon } from '../icons/Icon';
import { lineError, rawError } from '../errors';
import { composing } from '../keys';
import { tasksChanged, useTasks, withMerges } from '../lead/tasks';
import { sayOfAsk, SeatTerm, setAfter, WaitForButton, waitsTask } from './taskHelpers';
import { machineCall } from '../machines/wire';
import { openExternal } from '../sandbox/link';
import { sessionName } from '../Sidebar';
import { status, type Decision, type Session } from '../types';
import { resizing } from '../layout/resizing';
import type { T } from './Board';
import { Briefing, Ribbon, Runtime } from './Briefing';
import { CardConversation, CardDecided, CardParts, CardPicture, type DecisionDraft } from './CardDetailExtras';
import { startCard } from './CardEditor';
import { agentSession } from './CardView';
import { History, prLinkUrl } from './CardParts';
import { FailedRun } from './FailedRun';
import { InlineTitle } from './InlineTitle';
import { columnTitle, keyOf, type Card, type Column } from './model';
import type { Placement } from './road';
import { isTypingTarget } from './shortcuts';
import { loadPrView, peekPrView } from './prFacts';
import { stepsOf } from './steps';
import { askOf, doneAt, finished, inReview, isDone, unmark, yourTurn } from './tasks';
import { DETAIL_MIN, DETAIL_W, GRID_MIN, loadDetailWidth, morph, saveDetailWidth, type Bucket } from './watch';
import { agentOf, BUCKET_ICON, bucketWord, usePrChip, useTranscriptBrief } from './WatchGrid';
import { columnIconKind } from './Columns';

const NO_OWNER: Decision[] = [];

/** Two corner brackets pointing out (maximise) or in (restore): drawn here as strokes, there is no Octicon for them in the set. */
const Corners = ({ out }: { out: boolean }) => (
  <svg className="oi" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden focusable="false">
    <path d={out ? 'M2 6V2h4M10 2h4v4M14 10v4h-4M6 14H2v-4' : 'M6 2v4H2M14 6h-4V2M10 14v-4h4M2 10h4v4'} />
  </svg>
);

/** One step of the edge's arrow keys. */
const STEP = 24;
export const ALL_TABS = ['details', 'history', 'terminal', 'conversation'] as const;
export type DetailTab = (typeof ALL_TABS)[number];

export function DetailTabs({ t, tab, onTab, uid, tabs = ALL_TABS }: { t: T; tab: DetailTab; onTab: (next: DetailTab) => void; uid: string; tabs?: readonly DetailTab[] }) {
  const list = useRef<HTMLDivElement>(null);
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = { ArrowLeft: tabs.length - 1, ArrowRight: 1 }[e.key];
    if (!step && e.key !== 'Home' && e.key !== 'End') return;
    e.preventDefault();
    const i = step ? (tabs.indexOf(tab) + step) % tabs.length : e.key === 'Home' ? 0 : tabs.length - 1;
    onTab(tabs[i]);
    (list.current?.children[i] as HTMLElement | undefined)?.focus();
  };
  return (
    <div ref={list} className="wdtabs" role="tablist" aria-label={t('board.detail.tabs')} onKeyDown={onKeyDown}>
      {tabs.map((x) => (
        <button key={x} type="button" role="tab" id={`${uid}-${x}-tab`} className="wdtab" aria-selected={tab === x} aria-controls={`${uid}-${x}`} tabIndex={tab === x ? 0 : -1} onClick={() => onTab(x)}>
          {t(`board.detail.tab.${x}`)}
        </button>
      ))}
    </div>
  );
}

/** The task's own pull request, from its link: a session may work for more than one task, so its chip is not asked. A link
 *  whose state the core has not seen stays a plain link. */
function itemPr(card: Card): ReturnType<typeof usePrChip> {
  const link = card.source === 'item' ? card.links?.find((l) => l.kind === 'pr') : undefined;
  const url = link && prLinkUrl(link.repo, link.number);
  return url && link.seen !== 'unknown' ? { chip: { state: link.seen, url, at: null }, url, number: String(link.number) } : null;
}

/** The pull request as it is now (prFacts.ts keeps the answer, so DoneFacts and this ask once). */
function usePrView(core: CoreClient, url: string | undefined, updatedAt: number): PrView | null {
  const [got, setGot] = useState<{ url: string; view: PrView | null }>();
  useEffect(() => {
    if (!url) return;
    let active = true;
    void loadPrView(core, url).then((view) => active && setGot({ url, view }));
    return () => void (active = false);
  }, [core, url, updatedAt]);
  // The answer for another pull request says nothing about this one.
  return !url ? null : got?.url === url ? got.view : peekPrView(core, url);
}

/** One footer control to release an open task for a free local builder or hold it back; hidden on older cores. */
function ReadyButton({
  t,
  core,
  card,
  onRefresh,
  onError,
}: {
  t: T;
  core: CoreClient;
  card: Card;
  onRefresh?: () => Promise<void>;
  onError: (msg: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [unsupported, setUnsupported] = useState(false);
  if (unsupported || card.source !== 'item' || card.ready === undefined || finished(card) || !card.project) return null;
  const isReady = !!card.ready;
  if (!isReady && !card.can_ready) return null;
  const toggle = () => {
    if (busy) return;
    setBusy(true);
    onError('');
    void machineCall(core, 'task', {
      operation: isReady ? 'unrelease' : 'release',
      id: card.id,
      project: card.project,
      text: '',
    })
      .then(
        () => {
          tasksChanged();
          return onRefresh?.();
        },
        (e: unknown) => {
          if (hasRefusalCode(e, 'unsupported_operation')) setUnsupported(true);
          else onError(lineError(t, e));
        },
      )
      .finally(() => setBusy(false));
  };
  return (
    <button
      type="button"
      className="bdbtn"
      aria-pressed={isReady}
      aria-disabled={busy || undefined}
      onClick={toggle}
    >
      {t(isReady ? 'board.ready.hold' : 'board.ready.make')}
    </button>
  );
}

export function WatchDetail({
  t,
  core,
  leadSession,
  narrow = false,
  card,
  cards,
  owner = NO_OWNER,
  session,
  sessions,
  bucket,
  column,
  columns,
  now,
  undoOff,
  onUndo,
  onRename,
  onClose,
  onItem,
  onOpenSession,
  onEdit,
  term,
  decide,
  wt,
  placing,
  order,
  roadmap = false,
  remote = false,
  place: placement,
  bucketOf,
  onJump,
  onRefresh,
  initialDecision,
  decisionRev,
  onDecisionChange,
  onDecisionClear,
}: {
  t: T;
  core: CoreClient;
  /** In the place of the cards, not beside them: a way back instead of close, maximise and the edge. */
  narrow?: boolean;
  leadSession?: string;
  /** Remote Mac card: never read this Mac's local room or ledger for its project path. */
  remote?: boolean;
  card: Card;
  /** The whole board: whether a session sits on another open task too. */
  cards: Card[];
  owner?: Decision[];
  session?: Session;
  sessions: ReadonlyMap<string, Session>;
  bucket: Bucket;
  column?: Column;
  columns: Column[];
  now: number;
  undoOff: boolean;
  onUndo: (card: Card) => Promise<void>;
  onRename?: (card: Card, title: string) => Promise<void>;
  onClose: () => void;
  onItem: (id: string) => void;
  onOpenSession: (id: string) => void;
  onEdit?: () => void;
  /** A session's terminal to read only (Terminal.tsx `peek`). */
  term?: (id: string) => ReactNode;
  /** Shows the question with this id in Decisions. */
  decide?: (id: string) => void;
  /** Managed worktrees for custody actions (Take back). */
  wt?: WindowCtx['wt'];
  /** The buttons that place the card on the plan of its project. */
  placing?: ReactNode;
  /** What the card needs first on that plan, and what waits for it. */
  order?: ReactNode;
  /** Active project roadmap: enables Parts under Goal, Decided, picture preview, and Conversation tab. */
  roadmap?: boolean;
  place?: Placement;
  bucketOf?: (c: Card) => Bucket;
  onJump?: (cardKey: string) => void;
  onRefresh?: () => Promise<void>;
  initialDecision?: DecisionDraft;
  decisionRev?: number;
  onDecisionChange?: (next: DecisionDraft, sentRev?: number) => void;
  onDecisionClear?: (sentRev?: number) => void;
}) {
  const panel = useRef<HTMLElement>(null);
  useLayoutEffect(() => { panel.current?.focus({ preventScroll: true }); }, []);
  // Ticket 297 item 3: the width is dragged (or keyed) from the edge and kept in this window; maximise is for this open only.
  const [width, setWidth] = useState<number | null>(loadDetailWidth);
  const [wide, setMax] = useState(false);
  const max = wide || narrow;
  const [tab, setTab] = useState<DetailTab>('details');
  const [renaming, setRenaming] = useState(false);
  const titleBtnRef = useRef<HTMLButtonElement>(null);
  const restoreTitleFocus = useRef(false);
  useLayoutEffect(() => {
    if (!renaming && restoreTitleFocus.current) {
      restoreTitleFocus.current = false;
      titleBtnRef.current?.focus();
    }
  }, [renaming]);
  const uid = useId();
  const chip = usePrChip(core, card);
  const pr = itemPr(card) ?? chip;
  const view = usePrView(core, card.source === 'item' ? pr?.url : undefined, card.updated_at);
  const all = useMemo(() => [...sessions.values()], [sessions]);
  const ledger = withMerges(useTasks(core, !remote && card.source === 'item' ? card.project : null, !remote, all).tasks, owner);
  const listed = card.source === 'item' ? ledger.find((x) => x.id === card.id && x.place === card.project) : undefined;
  // The list is read less often than the board: its close is an earlier one when the card is not finished.
  const task = listed?.closed && !finished(card) ? { ...listed, closed: undefined } : listed;
  // The same agent as the card's logo, whatever order the sessions come in.
  const agent = agentSession(card, sessions);
  const role = card.attachments?.find((a) => a.session_id === agent?.id)?.role;
  const sid = agent?.id ?? agentOf(card);
  const title = card.source === 'session' && session ? sessionName(session) : card.title;
  // Ticket 289 item 3: what was done is the coordinator's note (the REPORT task line) when there is one, else the agent's last
  // message; with neither, a receipt's result says it (the result below shows it in any case). A Work Item's note has its
  // own row, and its receipt is no news of what goes on now.
  const { summary, goal: firstRequest } = useTranscriptBrief(core, sid, `${card.updated_at}:${agent ? status(agent) : ''}`);
  const note = card.source !== 'item' && unmark(card.note ?? '') ? card.note : '';
  const said = note || summary || (card.source !== 'item' && card.receipt?.result) || '';
  const saidBy = !note && summary && agent ? t('board.story.last', { who: sessionName(agent) }) : '';
  const asked = askOf(card, cards, sessions, ledger, task);
  const ask = asked && { id: asked.item.id, text: sayOfAsk(asked.item, t), who: sessionName(asked.session), outside: asked.item.after_reading };
  // A task that needs the user without a question that is surely its own opens Decisions, and shows no question.
  const answerable = !finished(card) && (!!task?.merge || (yourTurn(card, session) && (!!ask || card.source === 'item')));
  const blocker = task?.blockers?.find((b) => !b.dropped);
  const [startError, setStartError] = useState('');
  const start = (column ? isDone(column) : bucket === 'done') && !inReview(card, columns) ? doneAt(card) : (card.last_moved_at ?? card.updated_at);
  const since = start === null ? null : now - start;
  const created = card.history?.find((h) => h.kind === 'create')?.at;
  const place = column ? columnTitle(t, column) : bucketWord(t, bucket);
  const key = keyOf(card);
  // Closing is the opening played back: the panel is the old state, the card the new one.
  const close = useCallback(
    () => morph(panel.current, onClose, () => document.querySelector<HTMLElement>(`.wcard[data-card="${CSS.escape(key)}"], .bcard[data-card="${CSS.escape(key)}"]`)),
    [onClose, key],
  );
  /** The widest the panel may be: the grid beside it keeps its room. */
  const room = () => panel.current!.parentElement!.getBoundingClientRect().width - GRID_MIN - 1;
  const size = (w: number) => {
    const next = Math.round(Math.min(room(), Math.max(DETAIL_MIN, w)));
    setWidth(next);
    saveDetailWidth(next);
  };
  const reset = () => (setWidth(null), saveDetailWidth(null));
  const drag = (e: PointerEvent<HTMLDivElement>) => {
    // From the press, not from the pointer's distance to the edge: a press a pixel off the middle does not make the panel jump.
    const w0 = panel.current!.getBoundingClientRect().width;
    const x0 = e.clientX;
    resizing(e.currentTarget, e.pointerId, (ev) => size(w0 + x0 - ev.clientX));
  };
  const nudge = (e: KeyboardEvent<HTMLDivElement>) => {
    const dx = e.key === 'ArrowLeft' ? STEP : e.key === 'ArrowRight' ? -STEP : 0;
    if (dx) (e.preventDefault(), size(panel.current!.getBoundingClientRect().width + dx));
  };
  // The panel takes the first Esc in it, whatever inside has focus (a click leaves focus on the page in WebKit),
  // unless an open menu or inline rename input takes its own Esc.
  useEffect(() => {
    const esc = (e: globalThis.KeyboardEvent) => {
      if (e.key !== 'Escape' || composing(e) || e.defaultPrevented) return;
      if (document.querySelector('[role="menu"], dialog[open]') || isTypingTarget(e.target) || isTypingTarget(document.activeElement)) return;
      if ([...document.querySelectorAll('[role="dialog"], [role="alertdialog"]')].some((d) => !d.contains(panel.current))) return;
      const at = document.activeElement;
      // In a bar the rest of the window is live beside the panel: Esc there is not the panel's.
      if (narrow && at && at !== document.body && !panel.current?.closest('.board')?.contains(at)) return;
      e.preventDefault();
      close();
    };
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [close, narrow]);
  // The panel can appear under the pointer between the two clicks of a double click on the card: the second is not for it.
  const fresh = useRef(true);
  const settle = (e: MouseEvent) => {
    if (fresh.current && e.detail > 1) return (e.preventDefault(), e.stopPropagation());
    fresh.current = false;
  };
  const fit = t(max ? 'board.watch.restore' : 'board.watch.maximise');
  const panelOf = (x: DetailTab) => ({ role: 'tabpanel', id: `${uid}-${x}`, 'aria-labelledby': `${uid}-${x}-tab`, hidden: tab !== x });
  const hint = column && (card.source === 'manual' ? t('board.shortcuts.hint') : card.source === 'integration' ? null : t('board.shortcuts.hintMove'));
  const showHistory = (card.history?.length ?? 0) > 0 || (card.item_events?.length ?? 0) > 0;
  const jumpCard = onJump ?? ((k: string) => onItem(k.replace(/^item::/, '')));
  const writeDecision = roadmap && card.source === 'item' && !finished(card)
    ? async (text: string) => {
        await machineCall(core, 'task', { operation: 'note', id: card.id, project: card.project, text });
        onDecisionClear?.(decisionRev);
        await onRefresh?.().catch(() => {});
      }
    : undefined;
  return (
    <>
      {!max && <div className="wdiv" role="separator" aria-orientation="vertical" aria-label={t('board.watch.resize')} aria-valuenow={width ?? DETAIL_W} aria-valuemin={DETAIL_MIN} tabIndex={0} title={t('board.watch.resizeTip')} onPointerDown={drag} onKeyDown={nudge} onDoubleClick={reset} />}
      <aside ref={panel} tabIndex={-1} className="wdetail" role="complementary" aria-label={t('board.watch.detail')} data-detail={key} data-max={max ? '' : undefined} data-narrow={narrow ? '' : undefined} onClickCapture={settle} data-sized={width ? '' : undefined} style={width && !max ? { width } : undefined}>
        <header className="wdh">
          {narrow && (
            <button type="button" className="wdx wdback" onClick={close}>
              <Icon name="chevron-right" size={12} />
              {t('board.list.label')}
            </button>
          )}
          {renaming && card.source === 'manual' && onRename ? (
            <InlineTitle
              t={t}
              title={title}
              className="btt-edit wd-title-edit"
              onSave={(next, restoreFocus) => {
                restoreTitleFocus.current = restoreFocus;
                setRenaming(false);
                void onRename(card, next);
              }}
              onCancel={(restoreFocus) => {
                restoreTitleFocus.current = restoreFocus;
                setRenaming(false);
              }}
            />
          ) : (
            <h2 title={title}>
              {card.source === 'manual' && onRename ? (
                <button ref={titleBtnRef} type="button" className="wd-title-btn" title={t('board.rename.hint')} onClick={() => setRenaming(true)}>
                  {title}
                </button>
              ) : (
                title
              )}
            </h2>
          )}
          {!narrow && (
            <>
              <button type="button" className="wdx" aria-label={fit} title={fit} onClick={() => setMax(!max)}>
                <Corners out={!max} />
              </button>
              <button type="button" className="wdx" aria-label={t('board.watch.close')} title={t('board.watch.close')} onClick={close}>
                <Icon name="x" />
              </button>
            </>
          )}
        </header>
        <DetailTabs t={t} tab={tab} onTab={setTab} uid={uid} />
        <div className="wdhead">
          <Ribbon t={t} card={card} session={session} agent={agent} place={place} kind={column ? columnIconKind(column) : BUCKET_ICON[bucket]} since={since} />
        </div>
        <div {...panelOf('details')} className="wdb">
          {(!roadmap || card.source === 'run') && order}
          {card.source === 'run' ? (
            <FailedRun t={t} core={core} card={card} session={session} open={onOpenSession}>
              <Runtime t={t} card={card} agent={agent} now={now} />
            </FailedRun>
          ) : (
            <Briefing
              t={t}
              core={core}
              card={card}
              agent={agent}
              role={role}
              columns={columns}
              sessions={sessions}
              sid={sid}
              said={said}
              saidBy={saidBy}
              goal={firstRequest}
              created={created}
              now={now}
              pr={pr}
              task={task}
              ledger={ledger}
              steps={task ? stepsOf(card, task, view) : []}
              ask={ask}
              answer={decide && answerable ? () => decide(ask?.id ?? task?.merge ?? '') : undefined}
              open={onOpenSession}
              jump={onItem}
              wt={wt}
              onRefresh={onRefresh}
              picture={roadmap ? <CardPicture t={t} core={core} card={card} /> : undefined}
              order={roadmap ? order : undefined}
              parts={roadmap ? <CardParts t={t} card={card} cards={cards} place={placement} bucketOf={bucketOf ?? (() => 'next')} onJump={jumpCard} /> : undefined}
              decided={roadmap ? <CardDecided t={t} now={now} notes={card.notes ?? []} onWrite={writeDecision} initial={initialDecision} decisionRev={decisionRev} onDraftChange={onDecisionChange} onClearInitial={onDecisionClear} /> : undefined}
            />
          )}
        </div>
        {/* Esc is taken before the terminal, which would keep it. */}
        <div {...panelOf('terminal')} className="wdb wdb-term" onKeyDownCapture={(e) => e.key === 'Escape' && (e.preventDefault(), e.stopPropagation(), close())}>
          {tab === 'terminal' && (sid && term ? <SeatTerm t={t} s={agent} name={title} term={term} /> : <p className="dim wd-empty">{t('board.watch.noAgent')}</p>)}
        </div>
        <div {...panelOf('history')} className="wdb wdb-hist">
          {showHistory ? (
            <History t={t} card={card} columns={columns} off={undoOff} onUndo={() => onUndo(card)} />
          ) : (
            <p className="dim wd-empty">{t('board.hist.empty')}</p>
          )}
        </div>
        <div {...panelOf('conversation')} className="wdb wdb-conv">
          <CardConversation leadSession={leadSession} t={t} core={core} active={tab === 'conversation'} remote={remote} card={card} cards={cards} sessions={sessions} ledger={ledger} task={task} now={now} />
        </div>
        {/* On every tab: the move keys work on each of them. */}
        {hint && <p className="wd-hints">{hint}</p>}
        <footer className="wdf">
          {placing}
          <ReadyButton t={t} core={core} card={card} onRefresh={onRefresh} onError={setStartError} />
          {pr && (
            <button type="button" className="bdbtn" onClick={() => void openExternal(pr.url)}>
              {t('board.detail.openPr')}
            </button>
          )}
          {blocker && (
            <button type="button" className="bdbtn" onClick={() => onItem(blocker.id)}>
              {t('board.story.viewTask')}
            </button>
          )}
          {task && !task.closed && <WaitForButton t={t} core={core} task={task} tasks={ledger} onRefresh={onRefresh} />}
          {/* The Team board's own "Start anyway": the task waits for nothing any more. */}
          {task && waitsTask(task) && !task.seats?.length && (
            <button type="button" className="bdbtn" onClick={() => void setAfter(core, task, []).then(() => (setStartError(''), void onRefresh?.()), (e: unknown) => setStartError(rawError(e)))}>
              {t('tboard.startAnyway')}
            </button>
          )}
          {startError && <p className="wd-start-err" role="alert">{startError}</p>}
          {sid && card.source !== 'run' && (
            <button type="button" className="bdbtn" onClick={() => onOpenSession(sid)}>
              {t('board.watch.openSession')}
            </button>
          )}
          {/* Ticket 991 B16: a task card not done starts its session from here too, not only from inside Edit card. */}
          {(card.source === 'manual' || (card.source === 'item' && card.is_code_item === false)) && bucket !== 'done' && (
            <button type="button" className="bdbtn" title={t('board.start.hint')} onClick={() => startCard(card)}>
              {agent ? t('board.start.another') : t('board.start.button')}
            </button>
          )}
          {onEdit && (
            <button type="button" className="bdbtn" onClick={onEdit}>
              {t('board.watch.edit')}
            </button>
          )}
        </footer>
      </aside>
    </>
  );
}
