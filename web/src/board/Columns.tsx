// The board grid (V2.5-37, draft B): one header row of columns (title, needs-decision mark, count, proof badge), then a
// swimlane per lane key with its progress bar and "n/m done", each lane a row of cells under the columns.
import { Fragment, useState, type ReactNode } from 'react';
import { columnTitle, keyOf, type Card, type Column } from './model';
import type { T } from './Board';
import { Archive, DoneDays } from './Archive';
import { isDone, type Lane } from './tasks';
import { cardCount } from './WatchGrid';
import './columns.css';

/** Geometric 14px status icons for column headers (WCAG 1.4.1 non-color distinction across all 5 states + idle). */
export type ColIconKind = 'todo' | 'working' | 'needs_decision' | 'review' | 'done' | 'idle';

export function columnIconKind(col: Pick<Column, 'id' | 'states' | 'needs_decision' | 'proof'>): ColIconKind {
  if (col.needs_decision || col.states.includes('needs_decision')) return 'needs_decision';
  if (col.states.includes('working')) return 'working';
  if (col.states.includes('review')) return 'review';
  if (col.states.includes('done') || col.proof) return 'done';
  return 'todo';
}

export function ColIcon({ kind }: { kind: ColIconKind }) {
  return (
    <svg className="bcol-ic" data-col-icon={kind} width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true" focusable="false">
      {kind === 'todo' && <circle cx="7" cy="7" r="4.75" />}
      {kind === 'working' && (
        <>
          <circle cx="7" cy="7" r="4.75" opacity="0.28" />
          <path d="M7 2.25A4.75 4.75 0 0 1 11.75 7" strokeLinecap="round" />
          <circle cx="7" cy="7" r="1.75" fill="currentColor" stroke="none" />
        </>
      )}
      {kind === 'needs_decision' && (
        <>
          <path d="M7 1.75L12.25 7L7 12.25L1.75 7Z" strokeLinejoin="round" />
          <circle cx="7" cy="7" r="1.35" fill="currentColor" stroke="none" />
        </>
      )}
      {kind === 'review' && (
        <>
          <circle cx="7" cy="7" r="4.75" />
          <circle cx="7" cy="7" r="2" fill="currentColor" stroke="none" />
        </>
      )}
      {kind === 'done' && (
        <>
          <circle cx="7" cy="7" r="4.75" />
          <path d="M4.75 7.25L6.3 8.8L9.5 5.4" strokeLinecap="round" strokeLinejoin="round" />
        </>
      )}
      {kind === 'idle' && <circle cx="7" cy="7" r="4.75" strokeDasharray="2.2 2.2" />}
    </svg>
  );
}

/** `archived`: the Archive's test (ticket 1066); those cards leave the Done cells but still count in a lane's "n/m done". */
export function LaneGrid({ t, columns, lanes, counts, cell, onAdd, archived, now }: { t: T; columns: Column[]; lanes: Lane[]; counts: Map<string, number>; cell: (card: Card, column: Column, lane: Lane | null) => ReactNode; onAdd: (column: string) => void; archived: (card: Card) => boolean; now: number }) {
  const [folded, setFolded] = useState<Set<string>>(new Set());
  const fold = (key: string) => setFolded((f) => (f.has(key) ? new Set([...f].filter((k) => k !== key)) : new Set([...f, key])));
  const done = new Set(columns.filter(isDone).map((c) => c.id));
  const old = lanes.flatMap((l) => l.cards).filter(archived);
  // An empty board still shows one row of cells: the "+ Add" buttons and the drop targets live there.
  const rows: (Lane | null)[] = lanes.length ? lanes : [null];
  // 140 px: the five default columns fit the 812 px centre zone beside the Tree at 1440x900 (5 x 140 + 4 x 8 gap + 24
  // padding = 756); a narrower zone scrolls sideways.
  return (
    <div className="bcols" style={{ gridTemplateColumns: `repeat(${columns.length}, minmax(140px, 1fr))` }}>
      {columns.map((col) => (
        <section key={col.id} className="bcol" data-head={col.id} data-column={col.id} data-state={col.states[0]} aria-label={columnTitle(t, col)}>
          <header className="bch">
            <ColIcon kind={columnIconKind(col)} />
            <b title={columnTitle(t, col)}>{columnTitle(t, col)}</b>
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
          </header>
        </section>
      ))}
      {rows.map((lane, li) => {
        const total = lane?.cards.length ?? 0;
        const n = lane?.cards.filter((c) => done.has(c.column)).length ?? 0;
        const open = !lane || !folded.has(lane.key);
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
              columns.map((col) => (
                <div key={col.id} className="bcell" data-column={col.id} data-lane={lane?.key ?? ''}>
                  <ul className="bcards">
                    {(() => {
                      const cards = lane?.cards.filter((c) => c.column === col.id && !archived(c)) ?? [];
                      const item = (card: Card) => <li key={keyOf(card)}>{cell(card, col, lane)}</li>;
                      return done.has(col.id) ? <DoneDays t={t} cards={cards} now={now} item={item} /> : cards.map(item);
                    })()}
                  </ul>
                  {li === 0 && <button className="badd" onClick={() => onAdd(col.id)}>{t('board.col.add')}</button>}
                </div>
              ))}
          </Fragment>
        );
      })}
      {old.length > 0 &&
        columns.map((col) => (
          <div key={col.id} className="bcell" data-column={col.id} data-archive-cell>
            {done.has(col.id) && old.some((c) => c.column === col.id) && <Archive t={t} cards={old.filter((c) => c.column === col.id)} />}
          </div>
        ))}
    </div>
  );
}
