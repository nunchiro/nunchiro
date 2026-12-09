// The six page templates. Every bot string is a React text node; no bot text becomes markup, a link target the core did
// not check, or a number the core did not count.
import type { ReactNode } from 'react';
import type { CoreClient } from '../api';
import { DecisionsWidget } from '../decisions/DecisionsWidget';
import { openDigest } from '../digest/digest';
import type { T } from '../i18n';
import { openExternal } from '../sandbox/link';
import { sessionName } from '../sessionNames';
import type { OnAnswer } from '../tree/DecisionLine';
import type { Decision, Session } from '../types';
import { refOf, type PageItem, type PageView } from './pages';

/** What the window lends a page: its owner cards and how they are answered, the Board, and the live sessions. */
export type PageHost = { core: CoreClient; t: T; home: string; owner: Decision[]; answer?: OnAnswer; board?: () => void; sessions: Session[] };
type Props = { page: PageView; host: PageHost };

function RefControl({ raw, host }: { raw?: string; host: PageHost }) {
  const ref = refOf(raw);
  const { t } = host;
  if (!ref) return null;
  if (ref.kind === 'card') {
    // The card itself, drawn by Decisions: its buttons are the card's, with no power of the page's own.
    const card = host.owner.find((d) => d.id === ref.id);
    if (!card || !host.answer) return <span className="dim" data-page-card-gone>{t('pages.ref.cardGone')}</span>;
    return (
      <div className="page-card" data-page-card={ref.id}>
        <DecisionsWidget t={t} core={host.core} home={host.home} sessions={[]} owner={[card]} onAnswer={host.answer} front={null} ask={null} onBack={() => {}} onFocused={() => {}} onAnswered={() => {}} />
      </div>
    );
  }
  if (ref.kind === 'link')
    return (
      <button type="button" className="btn" data-page-link onClick={() => void openExternal(ref.url).catch(() => {})}>
        {t('pages.ref.link')}
      </button>
    );
  if (ref.kind === 'item')
    return (
      <button type="button" className="btn" data-page-item={ref.id} disabled={!host.board} onClick={() => host.board?.()}>
        {t('pages.ref.item')}
      </button>
    );
  return (
    <button type="button" className="btn" data-page-loop={ref.id} onClick={() => openDigest()}>
      {t('pages.ref.loop')}
    </button>
  );
}

function Item({ item, host, amount }: { item: PageItem; host: PageHost; amount?: boolean }) {
  return (
    <li className="page-item" data-page-item-key={item.key}>
      <div className="page-item-head">
        <span className="page-item-title">{item.title}</span>
        {item.needs_you && <i className="page-needs">{host.t('pages.needsYou')}</i>}
        {amount && item.amount && <span className="page-amount">{item.amount}</span>}
      </div>
      {item.text && <p className="page-text">{item.text}</p>}
      {!amount && item.amount && <span className="dim">{item.amount}</span>}
      <RefControl raw={item.ref} host={host} />
    </li>
  );
}

const Summary = ({ page }: { page: PageView }) => (page.data.summary ? <p className="page-summary page-text">{page.data.summary}</p> : null);
const Items = ({ page, host, amount }: Props & { amount?: boolean }) => (
  <ul className="page-items">
    {page.data.items.map((item) => (
      <Item key={item.key} item={item} host={host} amount={amount} />
    ))}
  </ul>
);
const Stat = ({ name, value, note }: { name: string; value: number; note?: ReactNode }) => (
  <div className="page-stat" data-page-stat={name}>
    <b>{value}</b>
    <span>{note}</span>
  </div>
);

/** The core's counts and the Board's own door; the bot adds words, never numbers. */
export function BriefPage({ page, host }: Props) {
  const { t } = host;
  const b = page.brief;
  return (
    <>
      {b && (
        <section className="page-stats" data-page-counts aria-label={t('pages.brief.counted')}>
          <Stat name="waiting_decisions" value={b.waiting_decisions} note={t('pages.brief.waiting')} />
          <Stat name="open_loops" value={b.open_loops} note={`${t('pages.brief.loops')} · ${t('pages.brief.overdue', { n: b.overdue_loops })}`} />
          <Stat name="routines_due" value={b.routines_due} note={t('pages.brief.due')} />
          <Stat name="routines_failed" value={b.routines_failed} note={t('pages.brief.failed')} />
          <small className="dim">{t('pages.brief.counted')}</small>
        </section>
      )}
      <button type="button" className="btn" data-page-board disabled={!host.board} onClick={() => host.board?.()}>
        {t('pages.openBoard')}
      </button>
      <Summary page={page} />
      <Items page={page} host={host} />
    </>
  );
}

/** The open loops as the core keeps them (`loops.json`), with the bot's summary. */
export function LoopsPage({ page, host }: Props) {
  const { t } = host;
  const l = page.loops;
  return (
    <>
      <Summary page={page} />
      {l && !l.loops.length && <p className="dim">{t('pages.loops.none')}</p>}
      <ul className="page-items" data-page-loops>
        {l?.loops.map((row) => (
          <li key={row.id} className="page-item" data-page-loop-row={row.id}>
            <div className="page-item-head">
              <span className="page-item-title">{t(row.kind === 'promise' ? 'pages.loops.promise' : 'pages.loops.waiting', { who: row.who })}</span>
              {row.due && <span className={row.due < l.today ? 'page-needs' : 'dim'}>{t('pages.loops.due', { date: row.due })}</span>}
            </div>
            <p className="page-text">{row.what}</p>
          </li>
        ))}
      </ul>
    </>
  );
}

export const SpendPage = ({ page, host }: Props) => (
  <>
    <Summary page={page} />
    <Items page={page} host={host} amount />
  </>
);

export const ListPage = ({ page, host }: Props) => (
  <>
    <Summary page={page} />
    <Items page={page} host={host} />
  </>
);

export function ReportPage({ page, host }: Props) {
  return (
    <article className="page-report">
      <Summary page={page} />
      {page.data.items.map((item) => (
        <section key={item.key} className="page-section" data-page-item-key={item.key}>
          <h3>{item.title}</h3>
          {item.text && <p className="page-text">{item.text}</p>}
          <RefControl raw={item.ref} host={host} />
        </section>
      ))}
    </article>
  );
}

/** The live sessions the window already has, with the bot's summary. */
export function FleetPage({ page, host }: Props) {
  const live = host.sessions.filter((s) => s.state !== 'closed');
  return (
    <>
      <Summary page={page} />
      {!live.length && <p className="dim">{host.t('pages.fleet.none')}</p>}
      <ul className="page-items" data-page-fleet>
        {live.map((s) => (
          <li key={s.id} className="page-item" data-page-session={s.id}>
            <div className="page-item-head">
              <span className="page-item-title">{sessionName(s)}</span>
              <span className="dim">{s.state}</span>
            </div>
          </li>
        ))}
      </ul>
    </>
  );
}
