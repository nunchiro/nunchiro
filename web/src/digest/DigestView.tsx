// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3 frame 1): the Digest page. Nothing on it
// needs a press: what went wrong (after one retry) first, then each project's lines and Home's, the Home lead's brief,
// and suggestions that do nothing unless pressed. Lines come from the core (digest.rs); a press on a line with an item
// answers it as its card's yes or no did. It never uses the needs-you colour.
import { useState } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine } from '../errors';
import type { Key, T } from '../i18n';
import { Icon } from '../icons/Icon';
import { showTeamTab } from '../lead/team';
import { answerOnce } from '../queue/answer';
import { basename } from '../tree';
import { markRead, readAt, useDaily, type Line } from './digest';
import './digest.css';

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
/** The yes of a line's item, by its kind (the card's own word); a stall has none: its line only opens the task. */
const YES: Record<string, Key> = { schedule: 'digest.act.runAgain', tidy: 'digest.act.tidy', loop: 'digest.act.yes', bot: 'digest.act.create', role: 'digest.act.addRole' };

export function DigestView({ core, t, home, openDecisions }: { core: CoreClient; t: T; home?: string; openDecisions?: () => void }) {
  const [since, setSince] = useState<'left' | 'today'>('left');
  const dayStart = new Date(new Date().setHours(0, 0, 0, 0)).getTime();
  const { d, err, set } = useDaily(core, since === 'today' ? dayStart : readAt() || dayStart);
  const [busy, setBusy] = useState<string | null>(null);
  const [failed, setFailed] = useState<unknown>(null);
  if (!d) return <div className="dgv">{err ? <ErrorLine t={t} error={err} className="dc-hint err" /> : null}</div>;
  // A group the user set to Card shows in Decisions instead.
  const lines = d.lines.filter((l) => d.modes[l.group] !== 'card');
  const answer = (l: Line, yes: boolean) => {
    if (!l.item) return;
    setBusy(l.item);
    setFailed(null);
    void (answerOnce(l.item, () => core.answer(l.item!, { type: yes ? 'allow_once' : 'deny' }, true)) ?? Promise.resolve())
      .then(() => set({ ...d, lines: d.lines.filter((x) => x.item !== l.item) }), setFailed)
      .finally(() => setBusy(null));
  };
  const row = (l: Line) => (
    <div key={`${l.item ?? l.task ?? ''}${l.at}${l.text}`} className="dg-line" data-group={l.group} data-kind={l.kind} data-wrong={l.wrong || undefined}>
      <span className="dg-at">{l.group === 'suggestions' ? '' : time(l.at)}</span>
      {l.wrong && <span className="dg-bad" aria-hidden>!</span>}
      <span className="dg-t">{plain(l.text)}</span>
      <span className="dg-acts">
        {l.place && l.task && (
          <button type="button" className="dg-a" onClick={() => showTeamTab(l.place!)}>
            {t('digest.act.open')}
          </button>
        )}
        {l.item && l.kind && YES[l.kind] && (
          <button type="button" className="dg-a" data-act="yes" disabled={busy === l.item} onClick={() => answer(l, true)}>
            {t(YES[l.kind])}
          </button>
        )}
        {l.item && (
          <button type="button" className="dg-a" data-act="no" disabled={busy === l.item} onClick={() => answer(l, false)}>
            {t(l.kind === 'stall' ? 'digest.act.dismiss' : 'digest.act.notNow')}
          </button>
        )}
      </span>
    </div>
  );
  const wrong = lines.filter((l) => l.wrong);
  const suggestions = lines.filter((l) => !l.wrong && l.group === 'suggestions');
  const rest = lines.filter((l) => !l.wrong && l.group !== 'suggestions');
  const places = [...new Set(rest.map((l) => l.place ?? home ?? ''))].sort((a, b) => Number(a === home) - Number(b === home));
  const section = (head: string, note: string, list: Line[], key: string) =>
    list.length > 0 && (
      <section className="dg-sec" key={key} aria-label={head}>
        <h3>
          {head} <small>{note}</small>
        </h3>
        {list.map(row)}
      </section>
    );
  return (
    <div className="dgv" role="region" aria-label={t('digest.title')}>
      <div className="dg-h">
        <Icon name="list-unordered" size={16} />
        <h2>{t('digest.title')}</h2>
        <span className="dg-m">{t('digest.countedBy')}</span>
        <span className="dg-sp" />
        <div className="sseg" role="radiogroup" aria-label={t('digest.since')}>
          {(['left', 'today'] as const).map((v) => (
            <label key={v}>
              <input type="radio" name="dg-since" checked={since === v} onChange={() => setSince(v)} />
              <span>{t(v === 'left' ? 'digest.sinceLeft' : 'digest.today')}</span>
            </label>
          ))}
        </div>
        <button type="button" className="btn sm" data-act="mark-read" onClick={() => (markRead(), setSince('left'), set({ ...d, lines: [] }))}>
          {t('digest.markRead')}
        </button>
      </div>
      <div className="dg-figs">
        <span><b>{d.counts.merged}</b> {t('digest.fig.merged')}</span>
        <span><b>{d.counts.reviews}</b> {t('digest.fig.reviews', { n: d.counts.passed })}</span>
        <span><b>{d.counts.schedules}</b> {t('digest.fig.schedules')}</span>
        <span><b>{d.counts.wrong}</b> {t('digest.fig.wrong')}</span>
        {d.cards > 0 && (
          <button type="button" className="btn sm dg-cards" onClick={openDecisions}>
            {t('digest.cards', { n: d.cards })}
          </button>
        )}
      </div>
      <ErrorLine t={t} error={failed} className="dc-hint err" />
      {section(t('digest.wrong'), t('digest.wrongNote'), wrong, 'wrong')}
      {places.map((p) => section(p === home || !p ? t('digest.home') : basename(p), t('digest.lines', { n: rest.filter((l) => (l.place ?? home ?? '') === p).length }), rest.filter((l) => (l.place ?? home ?? '') === p), p))}
      {d.brief && (
        <section className="dg-sec" aria-label={t('digest.brief', { name: d.brief.from })}>
          <h3>{t('digest.brief', { name: d.brief.from })}</h3>
          <p className="dg-brief">{plain(d.brief.text)}</p>
        </section>
      )}
      {section(t('digest.suggestions'), t('digest.suggestionsNote'), suggestions, 'suggestions')}
      {lines.length === 0 && !d.brief && <p className="dg-empty">{t('digest.empty')}</p>}
      <p className="dg-foot">{t('digest.foot')}</p>
    </div>
  );
}

const CARDS_READ = 'nunchiro.digest.cardsRead';
const cardsRead = () => {
  try {
    return Number(localStorage.getItem(CARDS_READ)) || 0;
  } catch {
    return 0;
  }
};
/** A group the user set back to Card: its lines (a merge by the rules, a review, a schedule run) show in Decisions as
 *  cards that only say what happened, until marked read. */
export function DigestCards({ core, t }: { core: CoreClient; t: T }) {
  const [read, setRead] = useState(cardsRead);
  const dayStart = new Date(new Date().setHours(0, 0, 0, 0)).getTime();
  const { d } = useDaily(core, Math.max(read, dayStart));
  const lines = (d?.lines ?? []).filter((l) => !l.item && d?.modes[l.group] === 'card' && l.at > read);
  if (!lines.length) return null;
  const done = () => {
    const at = Math.max(...lines.map((l) => l.at));
    try {
      localStorage.setItem(CARDS_READ, String(at));
    } catch {
      /* no storage: read for this view only */
    }
    setRead(at);
  };
  return (
    <div className="deccard hosted mcard" role="group" aria-label={t('digest.cardLine')} data-digest-cards>
      <div className="mc-head">
        <Icon name="list-unordered" size={14} />
        <b>{t('digest.cardLine')}</b>
      </div>
      {lines.map((l) => (
        <p key={`${l.at}${l.text}`} className="sched-line">
          {plain(l.text)}
        </p>
      ))}
      <div className="dc-btns mc-btns">
        <button type="button" className="b" data-act="mark-read" onClick={done}>
          {t('digest.markRead')}
        </button>
      </div>
    </div>
  );
}
