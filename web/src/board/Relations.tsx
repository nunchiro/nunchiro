import type { ReactNode } from 'react';
import type { T } from './Board';
import { ColIcon } from './Columns';
import { counts, type Placement, type Relation } from './road';
import { BUCKET_ICON, bucketWord } from './WatchGrid';

const SHOWN = 3;

const says = (t: T, side: 'first' | 'then', r: Relation) => t(side === 'then' ? 'board.road.rel.then' : r.wait ? 'board.road.rel.first' : 'board.road.rel.advice', { title: r.title, state: bucketWord(t, r.bucket) });

/** The names above a card (what it needs first) or below it (what waits for it). The line has the colour of the card that comes first. */
export function Relations({ t, place, side, onJump }: { t: T; place: Placement; side: 'first' | 'then'; onJump: (card: string) => void }) {
  const all = place[side].filter(counts(place));
  // What must come first is never cut: each of them holds the card back.
  const rows = side === 'first' ? all : all.slice(0, SHOWN);
  return (
    <>
      {rows.map((r) => {
        const line = { 'data-side': side, 'data-from': side === 'first' ? r.bucket : place.bucket };
        return r.card ? (
          <button type="button" key={r.id} className="road-rel" {...line} aria-label={says(t, side, r)} title={says(t, side, r)} onClick={() => onJump(r.card!)}>
            <ColIcon kind={BUCKET_ICON[r.bucket]} />
            <span>{r.title}</span>
          </button>
        ) : (
          <span key={r.id} className="road-rel" {...line}>
            {t('board.road.rel.gone', { id: r.id })}
          </span>
        );
      })}
      {all.length > rows.length && <span className="road-rel">{t('board.road.rel.more', { n: all.length - rows.length })}</span>}
    </>
  );
}

/** The section of the detail: every card that comes first, this one, and every card that waits for it. */
export function Order({ t, place, title, onJump, withParts = true }: { t: T; place: Placement; title: string; onJump: (card: string) => void; withParts?: boolean }) {
  const ordered = place.first.length + place.then.length > 0;
  const parts = withParts ? place.parts : [];
  if (!ordered && !place.parent && !parts.length) return null;
  // Two cards that wait for each other stand on both sides: the side is a part of the key.
  const line = (r: Relation, side?: 'first' | 'then') => (
    <li key={`${side} ${r.id}`}>
      {r.card ? (
        <button type="button" aria-label={side && says(t, side, r)} title={side && says(t, side, r)} onClick={() => onJump(r.card!)}>
          <ColIcon kind={BUCKET_ICON[r.bucket]} />
          <span>{r.title}</span>
          <small>{bucketWord(t, r.bucket)}</small>
        </button>
      ) : (
        t('board.road.rel.gone', { id: r.id })
      )}
    </li>
  );
  const section = (name: string, rows: ReactNode) => (
    <section className="wd-part road-order" aria-label={name}>
      <h3>{name}</h3>
      <ul>{rows}</ul>
    </section>
  );
  return (
    <>
      {place.parent && section(t('inspector.parent'), line(place.parent))}
      {parts.length > 0 && section(t('board.road.parts'), parts.map((r) => line(r)))}
      {ordered && section(t('board.road.order'), (
        <>
          {place.first.map((r) => line(r, 'first'))}
          <li aria-current="true">{title}</li>
          {place.then.map((r) => line(r, 'then'))}
        </>
      ))}
    </>
  );
}
