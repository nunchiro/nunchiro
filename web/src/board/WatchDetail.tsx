// V2.5-69 (ticket 289, needs 208) + M2 BRD-3: unified right-docked 2-tab panel (Details / History) beside the Board grid
// in both Columns and Watch views. Details shows status, what was done, outcome (receipt + PR), duration, agent, worktree
// and project; History shows chronological from -> to entries with timestamps and Undo without expanding card heights.
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { openFileAt } from '../files/open';
import { Icon } from '../icons/Icon';
import { composing } from '../keys';
import { openExternal, webUrl } from '../sandbox/link';
import { sessionName } from '../Sidebar';
import { status, type Session } from '../types';
import { resizing } from '../layout/resizing';
import type { T } from './Board';
import { startCard } from './CardEditor';
import { History, prLinkUrl } from './CardParts';
import { DoneFacts } from './DoneFacts';
import { InlineTitle } from './InlineTitle';
import { columnTitle, keyOf, type Card, type Column, type ItemLink } from './model';
import { isTypingTarget } from './shortcuts';
import { base, unmark } from './tasks';
import { DETAIL_MIN, DETAIL_W, GRID_MIN, loadDetailWidth, morph, saveDetailWidth, type Bucket } from './watch';
import { agentOf, ago, bucketWord, usePrChip, useSummary } from './WatchGrid';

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

const detailRow = (name: string, body: ReactNode) => (
  <div className="wdr">
    <span className="wdk">{name}</span>
    <span className="wdv">{body}</span>
  </div>
);

const ACTOR_KEY = {
  owner: 'board.item.actor.owner',
  external: 'board.item.actor.external',
  writer: 'board.item.actor.writer',
  coordinator: 'board.item.actor.coordinator',
  none: 'board.item.actor.none',
} as const;

const ITEM_STATUS_KEY = {
  needs_you: 'board.item.status.needs_you',
  waiting: 'board.item.status.waiting',
  working: 'board.item.status.working',
  review: 'board.item.status.review',
  planned: 'board.item.status.planned',
  done: 'board.item.status.done',
  dropped: 'board.item.status.dropped',
} as const;

function renderItemLink(t: T, link: ItemLink, sid: string | null, i: number) {
  if (link.kind === 'pr') {
    const href = prLinkUrl(link.repo, link.number);
    const label = `${t('board.item.prChip', { n: link.number })} · ${link.repo} (${link.seen})`;
    return href ? (
      <a
        key={`pr-${link.repo}-${link.number}-${i}`}
        className="wd-link"
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          void openExternal(href);
        }}
      >
        {label}
      </a>
    ) : (
      <span key={`pr-${i}`} className="wd-link mono">{label}</span>
    );
  }
  if (link.kind === 'url') {
    const href = webUrl(link.url);
    return href ? (
      <a
        key={`url-${i}`}
        className="wd-link"
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          void openExternal(href);
        }}
      >
        {href}
      </a>
    ) : (
      <span key={`url-${i}`} className="wd-link mono">{link.url}</span>
    );
  }
  const usable = !!sid && !/^[a-z]+:/i.test(link.path);
  return usable ? (
    <a
      key={`file-${i}`}
      className="wd-link mono"
      href="#"
      title={link.path}
      onClick={(e) => {
        e.preventDefault();
        openFileAt(sid!, link.path.replace(/^\.?\//, ''));
      }}
    >
      {link.path}
    </a>
  ) : (
    <span key={`file-${i}`} className="wd-link mono" title={link.path}>{link.path}</span>
  );
}

function DetailBody({
  t,
  core,
  card,
  agent,
  role,
  column,
  columns,
  sid,
  place,
  done,
  since,
  created,
  now,
  pr,
}: {
  t: T;
  core: CoreClient;
  card: Card;
  agent?: Session;
  role?: string;
  column?: Column;
  columns: Column[];
  sid: string | null;
  place: string;
  done: string;
  since: number;
  created?: number;
  now: number;
  pr: ReturnType<typeof usePrChip>;
}) {
  const receipt = card.receipt;
  const cwd = agent?.cwd;
  const isItem = card.source === 'item';
  const custodyText = card.custody
    ? `${t(card.custody.holder === 'owner' ? 'board.item.custody.owner' : 'board.item.custody.agent')}${card.custody.by ? ` · ${card.custody.by}` : ''}`
    : null;
  const actorKey = card.next_actor && card.next_actor in ACTOR_KEY ? ACTOR_KEY[card.next_actor as keyof typeof ACTOR_KEY] : null;
  const pinCol = card.pin ? columns.find((c) => c.id === card.pin!.column) : undefined;
  const pinOverLabel = card.pin
    ? card.pin.over in ITEM_STATUS_KEY
      ? t(ITEM_STATUS_KEY[card.pin.over as keyof typeof ITEM_STATUS_KEY])
      : card.pin.over
    : '';
  const shortcutHint = column
    ? card.source === 'manual'
      ? t('board.shortcuts.hint')
      : card.source === 'session' || card.source === 'item'
        ? t('board.shortcuts.hintMove')
        : null
    : null;
  return (
    <>
      {detailRow(t('board.watch.row.status'), <>{place}{card.why ? ` · ${card.why}` : ''}{agent && ` · ${t(`mw.status.${status(agent)}`)}`}</>)}
      {isItem && card.pin && detailRow(t('board.item.row.pinned'), t('board.item.pinnedOver', { column: pinCol ? columnTitle(t, pinCol) : card.pin.column, status: pinOverLabel }))}
      {isItem && custodyText && detailRow(t('board.item.row.custody'), <span data-custody={card.custody!.holder}>{custodyText}</span>)}
      {isItem && actorKey && detailRow(t('board.item.row.nextActor'), <span data-next-actor={card.next_actor!}>{t(actorKey)}</span>)}
      {isItem &&
        detailRow(
          t('board.item.row.links'),
          card.links && card.links.length > 0 ? (
            <span className="wd-links">{card.links.map((l, i) => renderItemLink(t, l, sid, i))}</span>
          ) : (
            <span className="dim">{t('board.item.noLinks')}</span>
          ),
        )}
      {isItem && card.open_work && card.open_work.length > 0 &&
        detailRow(
          t('board.item.row.openWork'),
          <ul className="wd-open-work">
            {card.open_work.map((line, i) => (
              <li key={i}>{line}</li>
            ))}
          </ul>,
        )}
      {detailRow(t('board.watch.row.done'), done || <span className="dim">{t('board.watch.noSummary')}</span>)}
      {detailRow(
        t('board.watch.row.outcome'),
        receipt || pr ? (
          <>
            {receipt && (
              <span className="wor" title={receipt.sha}>
                {receipt.sha !== '-' && <><span className="mono">{receipt.sha.slice(0, 7)}</span> · </>}
                {receipt.command} · {receipt.result}
              </span>
            )}
            {pr && <DoneFacts t={t} core={core} chip={pr.chip} number={pr.number} updatedAt={card.updated_at} />}
          </>
        ) : (
          <span className="dim">{t('board.watch.noOutcome')}</span>
        ),
      )}
      {detailRow(t('board.watch.row.duration'), <>{t('board.watch.inBucket', { time: ago(t, since), bucket: place })}{created ? ` · ${ago(t, now - created) === t('board.watch.ago.now') ? t('board.watch.createdNow') : t('board.watch.created', { time: ago(t, now - created) })}` : ''}</>)}
      {detailRow(
        t('board.watch.row.agent'),
        agent ? (
          <>
            {sessionName(agent)} · {agent.kind}
            {role ? ` · ${role}` : ''}
          </>
        ) : (
          <span className="dim">{t('board.watch.noAgent')}</span>
        ),
      )}
      {detailRow(
        t('board.watch.row.worktree'),
        cwd ? (
          <span title={cwd}>
            <span className="mono">{base(cwd)}</span>
            {agent && cwd !== agent.project ? ` · ${t('board.watch.isWorktree')}` : ''}
          </span>
        ) : (
          <span className="dim">{t('board.watch.noWorktree')}</span>
        ),
      )}
      {card.project && detailRow(t('board.watch.row.project'), <span title={card.project}>{base(card.project)}</span>)}
      {shortcutHint && <p className="wd-hints">{shortcutHint}</p>}
    </>
  );
}

export function WatchDetail({
  t,
  core,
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
  onOpenSession,
  onEdit,
}: {
  t: T;
  core: CoreClient;
  card: Card;
  session?: Session;
  sessions: Session[];
  bucket: Bucket;
  column?: Column;
  columns: Column[];
  now: number;
  undoOff: boolean;
  onUndo: (card: Card) => Promise<void>;
  onRename?: (card: Card, title: string) => Promise<void>;
  onClose: () => void;
  onOpenSession: (id: string) => void;
  onEdit?: () => void;
}) {
  const panel = useRef<HTMLElement>(null);
  // Ticket 297 item 3: the width is dragged (or keyed) from the edge and kept in this window; maximise is for this open only.
  const [width, setWidth] = useState<number | null>(loadDetailWidth);
  const [max, setMax] = useState(false);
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
  // The agent is the card's own session, else the first attached one that still exists.
  // Look 1117 v5 (B-S2-1): a task card's own session_id is the session that made it, not its agent (agentOf).
  const own = card.source === 'manual' ? null : card.session_id;
  const agent = (card.source === 'manual' ? undefined : session) ?? sessions.find((s) => card.attachments?.some((a) => a.session_id === s.id) || s.id === own);
  const role = card.attachments?.find((a) => a.session_id === agent?.id)?.role;
  const sid = agent?.id ?? agentOf(card);
  const title = card.source === 'session' && session ? sessionName(session) : card.title;
  // Ticket 289 item 3: what was done is the coordinator's note (the REPORT task line) when there is one, else the agent's last
  // message; a receipt's result follows either.
  const summary = useSummary(core, sid, `${card.updated_at}:${agent ? status(agent) : ''}`);
  const done = [unmark(card.note ?? '') || unmark(summary ?? ''), card.receipt && `${card.receipt.result}`].filter(Boolean).join(' · ');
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
      e.preventDefault();
      close();
    };
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [close]);
  const fit = t(max ? 'board.watch.restore' : 'board.watch.maximise');
  const detailsTabId = `${uid}-dt`;
  const historyTabId = `${uid}-ht`;
  const detailsPanelId = `${uid}-dp`;
  const historyPanelId = `${uid}-hp`;
  const showHistory = card.source === 'manual' || card.source === 'item' || (card.history?.length ?? 0) > 0 || (card.item_events?.length ?? 0) > 0;
  return (
    <>
      {!max && <div className="wdiv" role="separator" aria-orientation="vertical" aria-label={t('board.watch.resize')} aria-valuenow={width ?? DETAIL_W} aria-valuemin={DETAIL_MIN} tabIndex={0} title={t('board.watch.resizeTip')} onPointerDown={drag} onKeyDown={nudge} onDoubleClick={reset} />}
      <aside ref={panel} className="wdetail" role="complementary" aria-label={t('board.watch.detail')} data-detail={key} data-max={max ? '' : undefined} data-sized={width ? '' : undefined} style={width && !max ? { width } : undefined}>
        <header className="wdh">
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
          <button type="button" className="wdx" aria-label={fit} title={fit} onClick={() => setMax(!max)}>
            <Corners out={!max} />
          </button>
          <button type="button" className="wdx" aria-label={t('board.watch.close')} title={t('board.watch.close')} onClick={close}>
            <Icon name="x" />
          </button>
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
          <DetailBody t={t} core={core} card={card} agent={agent} role={role} column={column} columns={columns} sid={sid} place={place} done={done} since={since} created={created} now={now} pr={pr} />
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
