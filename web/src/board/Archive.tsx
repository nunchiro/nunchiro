// Ticket 1066: the done cards outside the period. A fold at the foot of the Done column, closed by default; open, it lists the cards
// (title, done date, receipt line) with a search box over title and receipt text. Nothing here deletes a card.
import { Fragment, useState, type ReactNode } from 'react';
import { PLAIN } from '../plainText';
import type { T } from './Board';
import type { Card, Column } from './model';
import { doneAt, doneGroups } from './tasks';

/** Done cards under their day heads, newest first (1066), as list items: one implementation for every board view (ticket 1090). */
export function DoneDays({ t, cards, columns, now, item }: { t: T; cards: Card[]; columns: Column[]; now: number; item: (card: Card) => ReactNode }) {
  return doneGroups(cards, now, columns).map((g) => (
    <Fragment key={g.head}>
      <li className="bdh" data-day={g.head}>
        {g.head === 'review' ? t('board.item.status.review') : t(`board.done.${g.head}`)}
      </li>
      {g.cards.map(item)}
    </Fragment>
  ));
}

const line = (c: Card) => (c.receipt ? `${c.receipt.sha !== '-' ? `${c.receipt.sha.slice(0, 7)} · ` : ''}${c.receipt.command} · ${c.receipt.result}` : '');

/** `outside`: the period has a last day, so newer cards may be in here too and "Archive" would be the wrong word. */
export function Archive({ t, cards, outside }: { t: T; cards: Card[]; outside: boolean }) {
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const shown = [...cards]
    .sort((a, b) => (doneAt(b) ?? 0) - (doneAt(a) ?? 0))
    .filter((c) => !q || [c.title, c.receipt?.sha, line(c)].some((s) => s?.toLowerCase().includes(q)));
  return (
    <details className="barch" data-archive>
      <summary>{t(outside ? 'board.archive.outside' : 'board.archive', { n: cards.length })}</summary>
      <input {...PLAIN} type="search" className="barchq" value={query} aria-label={t('board.archive.search')} placeholder={t('board.archive.search')} onChange={(e) => setQuery(e.target.value)} />
      <ul className="barchl">
        {shown.map((c) => {
          const at = new Date(doneAt(c) ?? 0); // a card without a date is never outside the period
          return (
          <li key={c.id}>
            <span className="barcht" title={c.title}>{c.title}</span>
            <time className="dim" dateTime={at.toISOString()}>{at.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}</time>
            {c.receipt && <span className="brc">{line(c)}</span>}
          </li>
          );
        })}
        {!shown.length && <li className="dim">{t('board.archive.none')}</li>}
      </ul>
    </details>
  );
}
