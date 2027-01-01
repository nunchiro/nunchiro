// V2.5-38 (ticket 186, draft B second band): the one-line list density, as the right-bar board shows it. One row per
// card: dot, #id, title, its column; orange your turn and red broken as on the cards (word in the label, not colour alone).
import { Fragment, useMemo, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { Session } from '../types';
import { sessionName } from '../Sidebar';
import { agentSession, Bdot, Logo } from './CardView';
import { columnTitle, isTaskLike, keyOf, type Card, type Column } from './model';
import type { T } from './Board';
import { broken, isDone, shortId, taskDot, yourTurn, type Lane } from './tasks';
import { Archive, DoneDays } from './Archive';

/** Dot tokens (data, not words): your turn, and the To do column that claims no state. */
const DOT = { you: 'you', todo: 'todo' } as const;

/**
 * `onKey`: the grid's card keys (Alt+arrows move, as `Board` does for a card); lanes fold as the grid's do (Columns.tsx).
 * Ticket 1090: a lane's done cards come last under their day heads, and `old` ones (outside the period) in the Archive
 * fold at the foot, as in the columns view (1066). `period`, the button that sets the period, stands above the first of them.
 */
export function ListView({ t, columns, lanes, old, now, sessions, onOpen, onKey, period, outside }: { t: T; columns: Column[]; lanes: Lane[]; old: Card[]; now: number; sessions: Session[]; onOpen: (card: Card) => void; onKey: (e: KeyboardEvent, card: Card, column: Column) => void; period: ReactNode; outside: boolean }) {
  const order = new Map(columns.map((c, i) => [c.id, i]));
  // First match wins, as `find` did; one pass instead of a scan per card.
  const bySession = useMemo(() => sessions.reduce((m, s) => (m.has(s.id) ? m : m.set(s.id, s)), new Map<string, Session>()), [sessions]);
  const byColumn = useMemo(() => columns.reduce((m, c) => (m.has(c.id) ? m : m.set(c.id, c)), new Map<string, Column>()), [columns]);
  const [folded, setFolded] = useState<Set<string>>(new Set());
  const fold = (key: string) => setFolded((f) => (f.has(key) ? new Set([...f].filter((k) => k !== key)) : new Set([...f, key])));
  const done = (c: Card) => !!byColumn.get(c.column) && isDone(byColumn.get(c.column)!);
  const firstDone = lanes.find((l) => !folded.has(l.key) && l.cards.some(done))?.key;
  const head = (
    <li className="blper">
      <span>{t('board.watch.col.done')}</span>
      {period}
    </li>
  );
  return (
    <ul className="blist" aria-label={t('board.list.label')}>
      {lanes.map((lane) => (
        <Fragment key={lane.key}>
          {lane.kind !== 'all' && (
            <li className="blsh">
              <button type="button" className="blfold" aria-expanded={!folded.has(lane.key)} onClick={() => fold(lane.key)}>
                <svg viewBox="0 0 10 10" aria-hidden><path d="M3.5 2l3 3-3 3" fill="none" stroke="currentColor" strokeWidth="1.5" /></svg>
                <span className="blname">{lane.name || t('board.lane.none')}</span>
              </button>
            </li>
          )}
          {!folded.has(lane.key) &&
            (() => {
              const sorted = [...lane.cards].sort((a, b) => (order.get(a.column) ?? 0) - (order.get(b.column) ?? 0));
              return (
                <>
                  {sorted.filter((c) => !done(c)).map(row)}
                  {lane.key === firstDone && head}
                  <DoneDays t={t} cards={sorted.filter(done)} columns={columns} now={now} item={row} />
                </>
              );
            })()}
        </Fragment>
      ))}
      {old.length > 0 && firstDone === undefined && head}
      {old.length > 0 && (
        <li>
          <Archive t={t} cards={old} outside={outside} />
        </li>
      )}
    </ul>
  );
  function row(card: Card) {
    const session = card.session_id == null ? undefined : bySession.get(card.session_id);
    const column = byColumn.get(card.column);
    const named = agentSession(card, bySession);
    const title = card.source === 'session' && session ? sessionName(session) : card.title;
    const you = yourTurn(card, session);
    const bad = broken(card, session);
    const word = bad ? t('board.list.broken') : you ? t('board.task.yourTurn') : '';
    // Ticket 1090: a session card's dot is its own state (working only in a turn), not the column it was dragged to.
    const dot = isTaskLike(card) ? taskDot(card, session, column) : you ? DOT.you : (card.state ?? DOT.todo);
    return (
      <li key={keyOf(card)}>
        <button type="button" className="bli" data-card={keyOf(card)} data-menu="board" data-menu-arg={keyOf(card)} data-you={you || undefined} data-bad={bad || undefined} aria-label={t('board.card.aria', { title, word: [column && columnTitle(t, column), word].filter(Boolean).join(', ') })} onClick={() => onOpen(card)} onKeyDown={(e) => onKey(e, card, column ?? columns[0])}>
          <Bdot s={dot} />
          {isTaskLike(card) && <span className="bid">#{shortId(card.id)}</span>}
          {named && <Logo s={named} />}
          <span className="bltt">{title}</span>
          {card.source === 'item' && card.ready_now && <span className="btag" data-ready>{t('board.ready.word')}</span>}
          <span className="blcol">{column && columnTitle(t, column)}</span>
        </button>
      </li>
    );
  }
}
