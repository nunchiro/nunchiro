// The board grid (V2.5-37, draft B): one header row of columns (title, needs-decision mark, count, proof badge), then a
// swimlane per lane key with its progress bar and "n/m done", each lane a row of cells under the columns.
import { Fragment, useRef, useState, type ReactNode } from 'react';
import { columnTitle, keyOf, type Card, type Column } from './model';
import type { T } from './Board';
import { Archive, DoneDays } from './Archive';
import { useActiveDrag, type ActiveDrag } from './drag';
import { isDone, type Lane } from './tasks';
import { RowIcon, StatusMark, type MarkState } from '../tree/RowIcon';
import { cardCount } from './WatchGrid';
import './columns.css';

/** 14px status icons for column headers (WCAG 1.4.1 non-color distinction across all states + idle). */
export type ColIconKind = 'todo' | 'working' | 'needs_decision' | 'waiting' | 'review' | 'done' | 'idle';

export function columnIconKind(col: Pick<Column, 'id' | 'states' | 'needs_decision' | 'proof'>): ColIconKind {
  if (col.needs_decision || col.states.includes('needs_decision')) return 'needs_decision';
  if (col.states.includes('waiting')) return 'waiting';
  if (col.states.includes('working')) return 'working';
  if (col.states.includes('review')) return 'review';
  if (col.states.includes('done') || col.proof) return 'done';
  return 'todo';
}

/** The live states are the tree row's StatusMark. It has none for an outside wait (a clock), To do or Review (the Board's own). */
const COL_GLYPH: Partial<Record<ColIconKind, MarkState>> = { working: 'work', needs_decision: 'need', done: 'done', idle: 'idle' };

export function ColIcon({ kind }: { kind: ColIconKind }) {
  const glyph = COL_GLYPH[kind];
  return (
    <span className="bcol-ic" data-col-icon={kind} aria-hidden="true">
      {glyph ? (
        <StatusMark state={glyph} />
      ) : kind === 'waiting' ? (
        <RowIcon kind="limit" />
      ) : (
        <svg viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.5" focusable="false">
          <circle cx="7" cy="7" r="4.75" />
          {kind === 'review' && <circle cx="7" cy="7" r="2" fill="currentColor" stroke="none" />}
        </svg>
      )}
    </span>
  );
}

/** BRD-1: the To do column folds to a narrow rail (icon, count). Window storage, as views.ts keeps a zone's view. */
const TODO_FOLD = 'nunchiro.board.todo-folded';
function loadTodoFold() {
  try {
    return localStorage.getItem(TODO_FOLD) === '1';
  } catch {
    return false;
  }
}
/** columns.css `.bcols` column-gap, and the width of a folded To do column. */
const COL_GAP = 10;
const RAIL_PX = 40;
const RAIL = `${RAIL_PX}px`;
const FOLD_PATH = { open: 'M6.5 2l-3 3 3 3', shut: 'M3.5 2l3 3-3 3' };

/** Renders a cell's card list with an open card-height drop-slot placeholder when targeted by an active drag. */
function renderCellCards({
  t,
  cards,
  col,
  lane,
  isDoneCol,
  now,
  drag,
  cell,
}: {
  t: T;
  cards: Card[];
  col: Column;
  lane: Lane | null;
  isDoneCol: boolean;
  now: number;
  drag: ActiveDrag | null;
  cell: (card: Card, column: Column, lane: Lane | null) => ReactNode;
}) {
  const laneKey = lane?.key ?? '';
  const targetIndex = drag?.target && drag.target.column === col.id && drag.target.lane === laneKey ? drag.target.index : -1;
  const isTarget = targetIndex >= 0;
  // While a drop slot is open, the card is lifted off its origin cell (represented by `.bghost` + `.bdropslot`),
  // avoiding dimmed low-contrast text and preventing layout jump in both source and target columns on drop.
  const hideOrigin = !!drag?.target && drag.origin.column === col.id && drag.origin.lane === laneKey;
  const slot = isTarget && drag ? <li key="__drop_slot__" className="bdropslot" data-drop-slot="true" aria-hidden="true" style={{ height: drag.height }} /> : null;
  let visibleIndex = 0;
  let slotPlaced = false;
  const item = (card: Card) => {
    const k = keyOf(card);
    const hidden = hideOrigin && !!drag && k === drag.key;
    const before = !!slot && !hidden && !slotPlaced && visibleIndex === targetIndex;
    if (before) slotPlaced = true;
    if (!hidden) visibleIndex += 1;
    return (
      <Fragment key={k}>
        {before ? slot : null}
        <li data-drag-hidden={hidden ? 'true' : undefined}>{cell(card, col, lane)}</li>
      </Fragment>
    );
  };
  return (
    <>
      {isDoneCol ? <DoneDays t={t} cards={cards} columns={[col]} now={now} item={item} /> : cards.map(item)}
      {slot && !slotPlaced ? slot : null}
    </>
  );
}

/** `archived`: the Archive's test (ticket 1066); those cards leave the Done cells but still count in a lane's "n/m done". `period`: the button that sets the period of Done. */
export function LaneGrid({ t, columns, lanes, counts, cell, onAdd, archived, now, period, outside }: { t: T; columns: Column[]; lanes: Lane[]; counts: Map<string, number>; cell: (card: Card, column: Column, lane: Lane | null) => ReactNode; onAdd: (column: string) => void; archived: (card: Card) => boolean; now: number; period: ReactNode; outside: boolean }) {
  const colsRef = useRef<HTMLDivElement>(null);
  const drag = useActiveDrag(colsRef);
  const [folded, setFolded] = useState<Set<string>>(new Set());
  const [todoShut, setTodoShut] = useState(loadTodoFold);
  const foldTodo = () => {
    const next = !todoShut;
    setTodoShut(next);
    try {
      localStorage.setItem(TODO_FOLD, next ? '1' : '0');
    } catch {
      // storage refused (private window): the fold still works for this page
    }
  };
  // The first column that claims no state is the To do column; only it folds.
  const todo = columns.find((c) => columnIconKind(c) === 'todo')?.id;
  const shut = (col: Column) => todoShut && col.id === todo;
  const fold = (key: string) => setFolded((f) => (f.has(key) ? new Set([...f].filter((k) => k !== key)) : new Set([...f, key])));
  const done = new Set(columns.filter(isDone).map((c) => c.id));
  const old = lanes.flatMap((l) => l.cards).filter(archived);
  // An empty board still shows one row of cells: the "+ Add" buttons and the drop targets live there.
  const rows: (Lane | null)[] = lanes.length ? lanes : [null];
  const isOpen = (lane: Lane | null) => !lane || !folded.has(lane.key);
  const top = rows.find(isOpen);
  // BRD-1: a column is 240 to 280 px wide where the zone has room. In a narrower zone the columns share it evenly down
  // to 140 px, so the five default columns still fit the 812 px centre zone beside the Tree at 1440x900 (drag and the
  // prefix hints reach every column); below 140 px the grid scrolls sideways. A folded To do column is a 40 px rail.
  const rails = columns.filter(shut).length;
  const share = `calc((100% - ${rails * RAIL_PX + (columns.length - 1) * COL_GAP}px) / ${Math.max(1, columns.length - rails)})`;
  const track = `minmax(clamp(140px, ${share}, 240px), 280px)`;
  const widths = columns.map((c) => (shut(c) ? RAIL : track)).join(' ');
  return (
    <div ref={colsRef} className="bcols" style={{ gridTemplateColumns: widths }}>
      {columns.map((col) => {
        const name = columnTitle(t, col);
        const icon = <ColIcon kind={columnIconKind(col)} />;
        const foldButton = (shown: boolean, children: ReactNode) => {
          const label = shown ? t('board.col.fold', { column: name }) : t('board.col.unfold', { column: name });
          return (
            <button type="button" className="bcol-fold" aria-expanded={shown} aria-label={label} title={label} onClick={foldTodo}>
              {children}
              <svg viewBox="0 0 10 10" aria-hidden><path d={shown ? FOLD_PATH.open : FOLD_PATH.shut} fill="none" stroke="currentColor" strokeWidth="1.5" /></svg>
            </button>
          );
        };
        return (
          <section key={col.id} className="bcol" data-head={col.id} data-column={col.id} data-state={col.states[0]} data-folded={shut(col) || undefined} aria-label={name}>
            <header className="bch">
              {shut(col) ? (
                foldButton(false, <>{icon}<span className="bcount dim">{counts.get(col.id) ?? 0}</span></>)
              ) : (
                <>
                  {icon}
                  <b title={name}>{name}</b>
                  {col.needs_decision && (
                    <span className="bnd" data-zero={!counts.get(col.id)} title={t('board.col.needsYouHint')}>
                      {t('board.col.needsYou')}
                    </span>
                  )}
                  <span className="bcount dim" aria-label={cardCount(t, counts.get(col.id) ?? 0)}>
                    {counts.get(col.id) ?? 0}
                  </span>
                  {col.proof && (
                    <span className="bproof" title={t('board.col.proofHint')}>
                      {t('board.col.proof')}
                    </span>
                  )}
                  {col.id === todo && foldButton(true, null)}
                </>
              )}
            </header>
          </section>
        );
      })}
      {rows.map((lane, li) => {
        const total = lane?.cards.length ?? 0;
        const n = lane?.cards.filter((c) => done.has(c.column)).length ?? 0;
        const open = isOpen(lane);
        return (
          <Fragment key={lane?.key ?? ''}>
            {lane && lane.kind !== 'all' && (
              <div className="blh" data-lane={lane.key} data-kind={lane.kind}>
                {/* Draft B: name and key in a fixed first column, so the bars of all lanes line up. */}
                <span className="blt">
                  <button type="button" className="blfold" aria-expanded={open} onClick={() => fold(lane.key)}>
                    <svg viewBox="0 0 10 10" aria-hidden><path d="M3.5 2l3 3-3 3" fill="none" stroke="currentColor" strokeWidth="1.5" /></svg>
                    <span className="blname" title={lane.name || t('board.lane.none')}>{lane.name || t('board.lane.none')}</span>
                  </button>
                  {lane.kind !== 'none' && <span className="blk">{t(`board.lane.kind.${lane.kind}`)}</span>}
                </span>
                <span className="bpbar" role="progressbar" aria-label={t('board.lane.progress', { lane: lane.name || t('board.lane.none') })} aria-valuemin={0} aria-valuemax={total} aria-valuenow={n}>
                  <i style={{ width: `${total ? Math.round((n / total) * 100) : 0}%` }} />
                </span>
                <span className="bpt">{t('board.lane.done', { n, m: total })}</span>
              </div>
            )}
            {open &&
              columns.map((col) => {
                const laneKey = lane?.key ?? '';
                const isTarget = !!drag?.target && drag.target.column === col.id && drag.target.lane === laneKey;
                const cards = lane?.cards.filter((c) => c.column === col.id && !archived(c)) ?? [];
                return shut(col) ? (
                  <div key={col.id} className="bcell" data-column={col.id} data-lane={laneKey} data-folded />
                ) : (
                  <div key={col.id} className="bcell" data-column={col.id} data-lane={laneKey} data-drop-target={isTarget ? 'true' : undefined}>
                    {done.has(col.id) && lane === top && period}
                    <ul className="bcards">
                      {renderCellCards({ t, cards, col, lane, isDoneCol: done.has(col.id), now, drag, cell })}
                    </ul>
                    {li === 0 && <button className="badd" onClick={() => onAdd(col.id)}>{t('board.col.add')}</button>}
                  </div>
                );
              })}
          </Fragment>
        );
      })}
      {old.length > 0 &&
        columns.map((col) => (
          <div key={col.id} className="bcell" data-column={col.id} data-archive-cell>
            {done.has(col.id) && top === undefined && period}
            {done.has(col.id) && old.some((c) => c.column === col.id) && <Archive t={t} cards={old.filter((c) => c.column === col.id)} outside={outside} />}
          </div>
        ))}
    </div>
  );
}
