// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3 frame 1): the Digest page. Nothing on it
// needs a press: what went wrong (after one retry) first, then each project's lines and Home's, the Home lead's brief,
// and suggestions that do nothing unless pressed. Lines come from the core (digest.rs); a press on a line with an item
// answers it as its card's yes or no did. It never uses the needs-you colour.
import { useState } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import type { Key, T } from '../i18n';
import { Icon, type IconName } from '../icons/Icon';
import { Seg } from '../settings/shell/Row';
import { showTeamTab } from '../lead/team';
import { answerOnce } from '../queue/answer';
import { pauseSchedule, runScheduleNow } from '../schedule/schedules';
import { age, basename } from '../tree';
import { CONFIGURABLE_GROUPS, fetchDaily, markRead, readAt, readFaults, tidyReceipt, undoReceipt, useDaily, type Group, type Line, type Receipt } from './digest';
import './digest.css';

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
const day = (at: number) => new Date(at).toLocaleDateString([], { weekday: 'short', day: 'numeric', month: 'short' });
/** The yes of an item line, by its kind (suggestions always stay as cards in Decisions). */
const YES: Record<string, Key> = { schedule: 'digest.act.runAgain', tidy: 'digest.act.tidy', loop: 'digest.act.yes', roadmap: 'digest.act.yes', loop_overdue: 'digest.act.closeIt' };
const CARD_GROUPS = new Set<Group>(CONFIGURABLE_GROUPS);
/** The no, where the card said more than Not now. */
const NO: Record<string, Key> = { loop_overdue: 'digest.act.stillOpen', schedule: 'digest.act.keepOn' };
/** Each group's small icon after the time. */
const ICON: Record<string, IconName> = { merged: 'git-branch', reviews: 'check', schedules: 'clock', notes: 'pencil', stalls: 'info', suggestions: 'person', hands: 'apps' };

export function DigestView({ core, t, home, project, embedded, openDecisions, onOpenProject }: { core: CoreClient; t: T; home?: string; project?: string | null; embedded?: boolean; openDecisions?: (id?: string) => void; onOpenProject?: (project: string, task?: string) => void }) {
  const [since, setSince] = useState<'left' | 'today'>('left');
  const dayStart = new Date(new Date().setHours(0, 0, 0, 0)).getTime();
  const left = readAt(project, home);
  const { d, err, set, retry } = useDaily(core, since === 'today' ? dayStart : left || dayStart);
  const [busy, setBusy] = useState<string | null>(null);
  const [failed, setFailed] = useState<unknown>(null);
  const [movedIds, setMovedIds] = useState<Record<string, boolean>>({});
  const openPlace = onOpenProject ?? ((p: string) => showTeamTab(p));
  if (!d)
    return (
      <div className="dgv">
        {err ? (
          <ErrorLine t={t} error={err} retry={retry} className="dc-hint err" />
        ) : (
          <p className="dg-empty" role="status">
            {t('mw.diff.loading')}
          </p>
        )}
      </div>
    );
  // Only configurable groups can move to Decisions; receipt-kind groups stay visible in Digest even under legacy card mode.
  const matchesProject = (place?: string) => !project || place === project || (project === home && !place);
  const seen = readFaults();
  const lines = d.lines.filter((l) => {
    if (!matchesProject(l.place) || l.group === 'suggestions' || (CARD_GROUPS.has(l.group) && d.modes[l.group] === 'card')) return false;
    if (l.fault) return l.at > (seen[l.fault.place] || 0) || (since === 'today' && l.at >= dayStart);
    return since === 'today' || l.at > readAt(l.place ?? '', home);
  });
  const receipts = (d.receipts ?? []).filter((r) => matchesProject(r.place));
  const brief = !project || project === home ? d.brief : undefined;
  const answer = (l: Line, yes: boolean) => {
    if (!l.item) return;
    setBusy(l.item);
    setFailed(null);
    void (answerOnce(l.item, () => core.answer(l.item!, { type: yes ? 'allow_once' : 'deny' }, true)) ?? Promise.resolve())
      .then(() => set({ ...d, lines: d.lines.filter((x) => x.item !== l.item) }), setFailed)
      .finally(() => setBusy(null));
  };
  // A failed run's Pause, as its card's: the core switches the schedule off and drops the item.
  const pause = (l: Line) => {
    setBusy(l.item ?? null);
    setFailed(null);
    void pauseSchedule(core, l.entry!, true)
      .then(() => set({ ...d, lines: d.lines.filter((x) => x.item !== l.item) }), setFailed)
      .finally(() => setBusy(null));
  };
  const pauseReceipt = (r: Receipt) => {
    if (!r.entry) return;
    setBusy(r.id);
    setFailed(null);
    void pauseSchedule(core, r.entry, true)
      .then(() => set({ ...d, receipts: (d.receipts ?? []).filter((x) => x.id !== r.id) }), setFailed)
      .finally(() => setBusy(null));
  };
  const rerunReceipt = (r: Receipt) => {
    if (!r.entry) return;
    setBusy(r.id);
    setFailed(null);
    void runScheduleNow(core, r.entry)
      .then(() => fetchDaily(core, since === 'today' ? dayStart : left || dayStart).then(set, () => {}), setFailed)
      .finally(() => setBusy(null));
  };
  const tidyNow = (r: Receipt) => {
    setBusy(r.id);
    setFailed(null);
    void tidyReceipt(core, r.id)
      .then(set, setFailed)
      .finally(() => setBusy(null));
  };
  const undo = (r: Receipt) => {
    setBusy(r.id);
    setFailed(null);
    void undoReceipt(core, r.id)
      .then(
        () => {
          const at = Date.now();
          set({
            ...d,
            receipts: (d.receipts ?? []).map((x) => (x.id === r.id ? { ...x, undoable: false, undone_at: at } : x)),
          });
          void fetchDaily(core, since === 'today' ? dayStart : left || dayStart).then(set, () => {});
        },
        (e: unknown) => {
          if (rawError(e).includes('Changed after this. Not undone.')) {
            setMovedIds((m) => ({ ...m, [r.id]: true }));
          } else {
            setFailed(e);
          }
        },
      )
      .finally(() => setBusy(null));
  };
  const row = (l: Line) => (
    <div key={`${l.item ?? l.task ?? ''}${l.at}${l.text}`} className="dg-line" data-group={l.group} data-kind={l.kind} data-wrong={l.wrong || undefined}>
      <span className="dg-at" title={l.fault ? new Date(l.at).toLocaleString() : undefined}>{time(l.at)}</span>
      <span className="dg-ic" aria-hidden data-bad={l.wrong || undefined}>
        <Icon name={l.wrong ? 'info' : ICON[l.group]} size={13} />
      </span>
      <span className="dg-t">
        {l.fault && l.at < dayStart && <small>{day(l.at)} · </small>}
        {l.fault ? t(`digest.fault.${l.fault.place}`, { n: l.fault.count }) : plain(l.text)}
        {l.detail && <small> · {plain(l.detail)}</small>}
      </span>
      <span className="dg-acts">
        {l.place && l.task && (
          <button type="button" className="dg-a" onClick={() => openPlace(l.place!, l.task)}>
            {t('digest.act.open')}
          </button>
        )}
        {l.item && l.kind && YES[l.kind] && (
          <button type="button" className="dg-a" data-act="yes" disabled={busy === l.item} onClick={() => answer(l, true)}>
            {t(YES[l.kind])}
          </button>
        )}
        {l.kind === 'schedule' && l.entry && (
          <button type="button" className="dg-a" data-act="pause" disabled={busy === l.item} onClick={() => pause(l)}>
            {t('digest.act.pause')}
          </button>
        )}
        {l.item && l.kind !== 'stall' && (
          <button type="button" className="dg-a" data-act="no" disabled={busy === l.item} onClick={() => answer(l, false)}>
            {t(NO[l.kind ?? ''] ?? 'digest.act.notNow')}
          </button>
        )}
      </span>
    </div>
  );
  const canUndo = (r: Receipt) => !!r.undoable && !r.undone_at && !movedIds[r.id] && r.kind !== 'unknown';
  const receiptRow = (r: Receipt) => {
    const moved = !!movedIds[r.id];
    return (
      <div
        key={r.id}
        className="dg-line dg-receipt"
        data-receipt={r.id}
        data-group={r.group}
        data-kind={r.kind}
        data-undoable={canUndo(r) ? 'true' : undefined}
        data-undone={r.undone_at ? 'true' : undefined}
        data-wrong={r.wrong || undefined}
      >
        <span className="dg-at" title={age(t, Math.max(0, Date.now() - r.at))}>
          {time(r.at)}
        </span>
        <span className="dg-ic" aria-hidden data-bad={r.wrong || undefined}>
          <Icon name={r.wrong ? 'info' : ICON[r.group] ?? 'pencil'} size={13} />
        </span>
        <span className="dg-t">
          {plain(r.text)}
          {r.detail && <small> · {plain(r.detail)}</small>}
          {r.taint && <small className="dg-taint"> · {t('card.afterReading', { source: t(`card.source.${r.taint}`) })}</small>}
          <small className="dg-age"> · {age(t, Math.max(0, Date.now() - r.at))}</small>
          {r.undone_at && <small className="dg-undone"> · {t('digest.receipt.undone')}</small>}
          {moved && (
            <small className="dg-undo-refused" role="status" data-undo-refused="moved">
              {' · '}
              {t('digest.receipt.changedAfter')}
            </small>
          )}
        </span>
        <span className="dg-acts">
          {r.place && r.task && (
            <button type="button" className="dg-a" onClick={() => openPlace(r.place!, r.task)}>
              {t('digest.act.open')}
            </button>
          )}
          {r.kind === 'schedule_failed' && r.entry && (
            <>
              <button type="button" className="dg-a" data-act="run-again" disabled={busy === r.id} onClick={() => rerunReceipt(r)}>
                {t('digest.act.runAgain')}
              </button>
              <button type="button" className="dg-a" data-act="pause" disabled={busy === r.id} onClick={() => pauseReceipt(r)}>
                {t('digest.act.pause')}
              </button>
            </>
          )}
          {r.kind === 'tidy' && r.can_tidy && (
            <button type="button" className="dg-a" data-act="tidy-now" disabled={busy === r.id} onClick={() => tidyNow(r)}>
              {t('digest.act.tidyNow')}
            </button>
          )}
          {canUndo(r) && (
            <button type="button" className="dg-a" data-act="undo" disabled={busy === r.id} onClick={() => undo(r)}>
              {t('digest.act.undo')}
            </button>
          )}
        </span>
      </div>
    );
  };
  const wrong = lines.filter((l) => l.wrong);
  const rest = lines.filter((l) => !l.wrong);
  const places = [...new Set(rest.map((l) => l.place ?? home ?? ''))].sort((a, b) => Number(a === home) - Number(b === home));
  const section = (head: string, note: string, list: Line[], key: string) =>
    list.length > 0 && (
      <section className="dg-sec" key={key} aria-label={head}>
        <h3>
          <span className="dg-cap">{head}</span> <small>{note}</small>
        </h3>
        {list.map(row)}
      </section>
    );
  const counts = project
    ? {
        merged: lines.filter((l) => l.group === 'merged').length,
        reviews: lines.filter((l) => l.group === 'reviews').length,
        passed: lines.filter((l) => l.group === 'reviews' && !l.wrong).length,
        schedules: lines.filter((l) => l.group === 'schedules').length + receipts.filter((r) => r.group === 'schedules').length,
        wrong: lines.filter((l) => l.wrong).length + receipts.filter((r) => r.wrong).length,
      }
    : { ...d.counts, wrong: d.counts.wrong - d.lines.filter((l) => l.fault && !lines.includes(l)).length };
  const figs: [number, string][] = [
    [counts.merged, t('digest.fig.merged')],
    [counts.reviews, t('digest.fig.reviews', { n: counts.passed })],
    [counts.schedules, t('digest.fig.schedules')],
    [counts.wrong, t('digest.fig.wrong')],
  ];
  const sinceText = since === 'left' && left ? t('digest.sinceAt', { at: time(left) }) : t('digest.sinceDay');
  return (
    <div className="dgv" role={embedded ? undefined : 'region'} aria-label={embedded ? undefined : t('digest.title')}>
      <div className="dg-h">
        {!embedded && (
          <>
            <Icon name="list-unordered" size={16} />
            <h2>{t('digest.title')}</h2>
          </>
        )}
        <span className="dg-m">
          {day(Date.now())} · {sinceText} · {t('digest.countedBy')}
        </span>
        <span className="dg-sp" />
        <Seg name="dg-since" value={since} label={t('digest.since')} onChange={setSince} options={[['left', t('digest.sinceLeft')], ['today', t('digest.today')]]} />
        <button
          type="button"
          className="btn sm"
          data-act="mark-read"
          onClick={() => (
            markRead(Date.now(), project, home, lines),
            setSince('left'),
            set({ ...d, lines: project ? d.lines.filter((l) => !matchesProject(l.place)) : [] })
          )}
        >
          {t('digest.markRead')}
        </button>
      </div>
      <div className="dg-figs">
        {figs.map(([n, label]) => (
          <span key={label} className="dg-fig">
            <b>{n}</b>
            <span>{label}</span>
          </span>
        ))}
        {!project && d.cards > 0 && (
          <button type="button" className="dg-cards" onClick={() => openDecisions?.()}>
            <i aria-hidden />
            {t('digest.cards', { n: d.cards })}
          </button>
        )}
      </div>
      <ErrorLine t={t} error={failed} className="dc-hint err" />
      {section(t('digest.wrong'), wrong.some((l) => l.fault) ? '' : t('digest.wrongNote'), wrong, 'wrong')}
      {receipts.length > 0 && (
        <section className="dg-sec" key="receipts" aria-label={t('digest.receipts')} data-receipts-section>
          <h3>
            <span className="dg-cap">{t('digest.receipts')}</span> <small>{t('digest.receiptsNote')}</small>
          </h3>
          {receipts.map(receiptRow)}
        </section>
      )}
      {places.map((p) => {
        const mine = rest.filter((l) => (l.place ?? home ?? '') === p);
        return section(p === home || !p ? t('digest.home') : basename(p), t(mine.length === 1 ? 'digest.lines.one' : 'digest.lines', { n: mine.length }), mine, p);
      })}
      {brief && (
        <section className="dg-sec" aria-label={t('digest.brief', { name: brief.from })}>
          <h3>
            <span className="dg-cap">{t('digest.brief', { name: brief.from })}</span>
          </h3>
          <p className="dg-brief">{plain(brief.text)}</p>
        </section>
      )}
      {lines.length === 0 && receipts.length === 0 && !brief && <p className="dg-empty">{t('digest.empty')}</p>}
      {/* "Nothing here needs a press" was untrue right under a receipt with an Undo button: then the line says Undo stays. */}
      <p className="dg-foot">{t(receipts.some(canUndo) ? 'digest.footUndo' : 'digest.foot')}</p>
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
  const lines = (d?.lines ?? []).filter((l) => !l.item && CARD_GROUPS.has(l.group) && d?.modes[l.group] === 'card' && l.at > read);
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
