// V2.5-69 (ticket 289, needs 208) + M2 BRD-3: unified right-docked 2-tab panel (Details / History) beside the Board grid
// in both Columns and Watch views. Details shows status, what was done, outcome (receipt + PR), duration, agent, worktree
// and project; History shows chronological from -> to entries with timestamps and Undo without expanding card heights.
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from 'react';
import type { CoreClient } from '../api';
import { Icon } from '../icons/Icon';
import { composing } from '../keys';
import { sessionName } from '../Sidebar';
import { status, type Session } from '../types';
import { resizing } from '../layout/resizing';
import type { T } from './Board';
import { CoreBrief } from './Route';
import { Briefing } from './Briefing';
import { startCard } from './CardEditor';
import { agentSession } from './CardView';
import { History } from './CardParts';
import { InlineTitle } from './InlineTitle';
import { columnTitle, keyOf, type Card, type Column } from './model';
import { isTypingTarget } from './shortcuts';
import { unmark } from './tasks';
import { DETAIL_MIN, DETAIL_W, GRID_MIN, loadDetailWidth, morph, saveDetailWidth, type Bucket } from './watch';
import { agentOf, BUCKET_ICON, bucketWord, usePrChip, useSummary } from './WatchGrid';
import { columnIconKind } from './Columns';

/** Two corner brackets pointing out (maximise) or in (restore): drawn here as strokes, there is no Octicon for them in the set. */
const Corners = ({ out }: { out: boolean }) => (
  <svg className="oi" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden focusable="false">
    <path d={out ? 'M2 6V2h4M10 2h4v4M14 10v4h-4M6 14H2v-4' : 'M6 2v4H2M14 6h-4V2M10 14v-4h4M2 10h4v4'} />
  </svg>
);

/** One step of the edge's arrow keys. */
const STEP = 24;
type DetailTab = 'details' | 'history';

function DetailTabs({
  t,
  tab,
  onTab,
  detailsTabId,
  historyTabId,
  detailsPanelId,
  historyPanelId,
}: {
  t: T;
  tab: DetailTab;
  onTab: (next: DetailTab) => void;
  detailsTabId: string;
  historyTabId: string;
  detailsPanelId: string;
  historyPanelId: string;
}) {
  const detailsRef = useRef<HTMLButtonElement>(null);
  const historyRef = useRef<HTMLButtonElement>(null);
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'Home' && e.key !== 'End') return;
    e.preventDefault();
    const next: DetailTab = e.key === 'Home' ? 'details' : e.key === 'End' ? 'history' : tab === 'details' ? 'history' : 'details';
    onTab(next);
    (next === 'details' ? detailsRef : historyRef).current?.focus();
  };
  return (
    <div className="wdtabs" role="tablist" aria-label={t('board.detail.tabs')} onKeyDown={onKeyDown}>
      <button
        ref={detailsRef}
        type="button"
        role="tab"
        id={detailsTabId}
        className="wdtab"
        aria-selected={tab === 'details'}
        aria-controls={detailsPanelId}
        tabIndex={tab === 'details' ? 0 : -1}
        onClick={() => onTab('details')}
      >
        {t('board.detail.tab.details')}
      </button>
      <button
        ref={historyRef}
        type="button"
        role="tab"
        id={historyTabId}
        className="wdtab"
        aria-selected={tab === 'history'}
        aria-controls={historyPanelId}
        tabIndex={tab === 'history' ? 0 : -1}
        onClick={() => onTab('history')}
      >
        {t('board.detail.tab.history')}
      </button>
    </div>
  );
}

export function WatchDetail({
  t,
  core,
  narrow = false,
  card,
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
}: {
  t: T;
  core: CoreClient;
  /** In the place of the cards, not beside them: a way back instead of close, maximise and the edge. */
  narrow?: boolean;
  card: Card;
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
  const pr = usePrChip(core, card);
  // The same agent as the card's logo, whatever order the sessions come in.
  const agent = agentSession(card, sessions);
  const role = card.attachments?.find((a) => a.session_id === agent?.id)?.role;
  const sid = agent?.id ?? agentOf(card);
  const title = card.source === 'session' && session ? sessionName(session) : card.title;
  // Ticket 289 item 3: what was done is the coordinator's note (the REPORT task line) when there is one, else the agent's last
  // message; with neither, a receipt's result says it (the Outcome above shows it in any case).
  const summary = useSummary(core, sid, `${card.updated_at}:${agent ? status(agent) : ''}`);
  const done = (unmark(card.note ?? '') && card.note) || summary || card.receipt?.result || '';
  const since = now - (card.last_moved_at ?? card.updated_at);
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
      if (document.querySelector('[role="menu"]') || isTypingTarget(e.target) || isTypingTarget(document.activeElement)) return;
      const at = document.activeElement;
      const dialog = at?.closest('[role="dialog"], [role="alertdialog"]');
      if (dialog && !dialog.contains(panel.current)) return; // Settings over a Board: its Esc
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
  const detailsTabId = `${uid}-dt`;
  const historyTabId = `${uid}-ht`;
  const detailsPanelId = `${uid}-dp`;
  const historyPanelId = `${uid}-hp`;
  const showHistory = card.source === 'manual' || card.source === 'item' || (card.history?.length ?? 0) > 0 || (card.item_events?.length ?? 0) > 0;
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
        <DetailTabs
          t={t}
          tab={tab}
          onTab={setTab}
          detailsTabId={detailsTabId}
          historyTabId={historyTabId}
          detailsPanelId={detailsPanelId}
          historyPanelId={historyPanelId}
        />
        <div role="tabpanel" id={detailsPanelId} aria-labelledby={detailsTabId} className="wdb" hidden={tab !== 'details'}>
          {card.source === 'item' && <CoreBrief t={t} core={core} card={card} sessions={sessions} open={onOpenSession} jump={onItem} />}
          <Briefing t={t} core={core} card={card} session={session} agent={agent} role={role} column={column} columns={columns} sid={sid} place={place} kind={column ? columnIconKind(column) : BUCKET_ICON[bucket]} done={done} since={since} created={created} now={now} pr={pr} />
        </div>
        <div role="tabpanel" id={historyPanelId} aria-labelledby={historyTabId} className="wdb wdb-hist" hidden={tab !== 'history'}>
          {showHistory ? (
            <History t={t} card={card} columns={columns} off={undoOff} onUndo={() => onUndo(card)} />
          ) : (
            <p className="dim wd-empty">{t('board.hist.empty')}</p>
          )}
        </div>
        <footer className="wdf">
          {sid && (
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
