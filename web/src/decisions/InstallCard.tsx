// Owner approval card for `OwnerAsk::Install`: shows origin, reach, seat, every part (with
// verbatim precheck), and expandable consent details before writing anything on this Mac.
import { useMemo, useState } from 'react';
import type { CoreClient } from '../api';
import { InstallDetailsView } from '../bots/InstallDetailsView';
import { SUBJECTS } from '../bots/templateTypes';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import { refreshTeam } from '../lead/lead';
import { age, basename } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision, InstallPart, ReachState } from '../types';
import '../notes/notes.css';
import '../lead/lead.css';
import '../bots/bots.css';
import '../bots/templates.css';

function reachWords(t: T, reach: ReachState): string[] {
  const webKey =
    reach.web === 'Sealed'
      ? 'templates.reach.webSealed'
      : typeof reach.web === 'object' && 'Named' in reach.web
        ? 'templates.reach.webNamed'
        : 'templates.reach.webNone';
  return [
    t(reach.private ? 'templates.reach.privateOn' : 'templates.reach.privateOff'),
    t(webKey),
    t(reach.hands ? 'templates.reach.handsOn' : 'templates.reach.handsOff'),
  ];
}

function partKindLabel(t: T, kind: InstallPart['kind']): string {
  switch (kind) {
    case 'bot':
      return t('templates.part.bot');
    case 'routine':
      return t('templates.part.routine');
    case 'trigger':
      return t('templates.part.trigger');
    case 'skill':
      return t('templates.part.skill');
    case 'need':
      return t('templates.part.need');
  }
}

function droppedCountLabel(dropped: string[]): string {
  const last = dropped[dropped.length - 1] ?? '';
  const more = /^and (\d+)(\+)? more$/.exec(last);
  if (more) return `${dropped.length - 1 + Number(more[1])}${more[2] ?? ''}`;
  if (last === 'and more') return `${dropped.length - 1}+`;
  return String(dropped.length);
}

export function InstallCard({
  d,
  core,
  home,
  onAnswer,
  onAnswered,
  t,
}: {
  d: Decision;
  core: CoreClient;
  home?: string;
  onAnswer: OnAnswer;
  onAnswered: () => void;
  t: T;
}) {
  const ask = d.owner?.type === 'install' ? d.owner : null;
  // After outside content every part starts unchecked: the owner ticks each one (the core sends them unchecked too).
  const [checked, setChecked] = useState<Record<string, boolean>>(() =>
    Object.fromEntries((ask?.parts ?? []).map((p) => [p.id, !d.after_reading && p.checked])),
  );
  const [reviewedAll, setReviewedAll] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');

  const actionableParts = useMemo(
    () => (ask?.parts ?? []).filter((p) => p.kind !== 'need'),
    [ask?.parts],
  );
  const needParts = useMemo(
    () => (ask?.parts ?? []).filter((p) => p.kind === 'need'),
    [ask?.parts],
  );
  const selectedIds = useMemo(
    () => actionableParts.filter((p) => checked[p.id]).map((p) => p.id),
    [actionableParts, checked],
  );

  if (!ask) return null;

  const isImport = Boolean(ask.imported);
  const dropped = ask.dropped ?? [];
  const title = t(isImport ? 'templates.card.importTitle' : 'templates.card.title', {
    name: plain(ask.name),
  });
  const placeName = home && ask.place === home ? t('templates.placeHome') : basename(ask.place);
  const seat = ask.details?.seat ?? 'none';
  const toggle = (id: string) => setChecked((prev) => ({ ...prev, [id]: !prev[id] }));
  const canApprove = !busy && selectedIds.length > 0 && (!isImport || reviewedAll);

  const approve = async () => {
    if (!canApprove) return;
    setErr('');
    setBusy(true);
    try {
      await core.request({
        op: 'bot_template_install',
        item: d.id,
        parts: selectedIds,
        confirmed: true,
        ...(isImport ? { review_all: true } : {}),
      });
      void refreshTeam();
      onAnswered();
    } catch (e) {
      setErr(rawError(e));
      setBusy(false);
    }
  };

  const refuse = async () => {
    if (busy) return;
    setErr('');
    setBusy(true);
    try {
      await onAnswer(d, { type: 'deny' });
    } catch (e) {
      setErr(rawError(e));
      setBusy(false);
    }
  };

  const quietHint =
    selectedIds.length === 0
      ? t('templates.card.pickOne')
      : isImport && !reviewedAll
        ? t('templates.import.needReview')
        : t('templates.card.quiet');

  return (
    <div
      className="deccard hosted mcard rcard tpl-install-card"
      role="group"
      aria-label={title}
      data-item={d.id}
      data-install-card={ask.key}
    >
      <div className="mc-head">
        <b>{title}</b>
        {ask.subject && SUBJECTS.includes(ask.subject) && <span className="tpl-badge">{t(`templates.group.${ask.subject}`)}</span>}
        {isImport ? (
          <span className="tpl-badge tpl-origin-warn" data-install-origin="import">
            {t('templates.origin.import', { dir: plain(ask.source_dir ?? '') })}
          </span>
        ) : ask.source_dir ? (
          <span className="tpl-badge tpl-origin-warn" data-install-origin="folder">
            {t('templates.origin.folder', { dir: plain(ask.source_dir) })}
          </span>
        ) : (
          <span className="tpl-badge" data-install-origin="builtin">
            {t('templates.origin.builtin')}
          </span>
        )}
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <div className="rc-words">
        <p>{plain(ask.job)}</p>
        <p className="mc-quiet">
          {[
            !ask.staged_by_owner
              ? t('templates.card.from', { from: plain(ask.staged_by_label ?? 'session') })
              : '',
            t('templates.card.place', { place: plain(placeName) }),
            t('templates.hash', { hash: ask.hash.slice(0, 12) }),
          ]
            .filter(Boolean)
            .join(' \u00b7 ')}
        </p>
        <div className="tpl-chips">
          {seat === 'chief' && (
            <span className="tpl-chip" data-install-seat="chief">
              {t('templates.seat.chief')}
            </span>
          )}
          {seat === 'lead' && (
            <span className="tpl-chip" data-install-seat="lead">
              {t('templates.seat.lead')}
            </span>
          )}
          {reachWords(t, ask.reach).map((word) => (
            <span key={word} className="tpl-chip">
              {word}
            </span>
          ))}
        </div>
      </div>

      {isImport && dropped.length > 0 && (
        <div className="tpl-dropped" data-install-dropped>
          <span className="tpl-label">
            {t('templates.import.dropped', { count: droppedCountLabel(dropped) })}
          </span>
          <ul className="tpl-dropped-list">
            {dropped.map((entry) => (
              <li key={entry}>
                <code>{plain(entry)}</code>
              </li>
            ))}
          </ul>
        </div>
      )}

      <div className="tpl-parts" role="group" aria-label={t('templates.parts')}>
        {actionableParts.map((part) => (
          <label key={part.id} className="tpl-part" data-part={part.id} data-part-kind={part.kind}>
            <input
              type="checkbox"
              checked={!!checked[part.id]}
              disabled={busy}
              onChange={() => toggle(part.id)}
            />
            <span className="tpl-part-body">
              <span className="tpl-part-top">
                <b>{plain(part.label)}</b>
                <span className="tpl-badge">{partKindLabel(t, part.kind)}</span>
                {!part.default_on && (
                  <span className="tpl-off-badge">{t('templates.part.offByDefault')}</span>
                )}
              </span>
              <span className="tpl-part-detail">{plain(part.detail)}</span>
              {part.precheck && (
                <code className="tpl-precheck" data-part-precheck={part.id}>
                  {t('templates.precheck')} {plain(part.precheck)}
                </code>
              )}
            </span>
          </label>
        ))}
        {needParts.map((part) => (
          <div key={part.id} className="tpl-part tpl-need" data-part={part.id} data-part-kind="need">
            <span className="tpl-part-body">
              <span className="tpl-part-top">
                <b>{plain(part.label)}</b>
                <span className="tpl-badge">{t('templates.part.need')}</span>
              </span>
              <span className="tpl-part-detail">{plain(part.detail)}</span>
            </span>
          </div>
        ))}
      </div>

      <InstallDetailsView details={ask.details} t={t} defaultOpen={isImport} />

      {isImport && (
        <label className="tpl-part tpl-review-all" data-install-review-all>
          <input
            type="checkbox"
            checked={reviewedAll}
            disabled={busy}
            onChange={() => setReviewedAll((v) => !v)}
          />
          <span className="tpl-part-body">
            <span className="tpl-part-top">
              <b>{t('templates.import.reviewAll')}</b>
            </span>
            <span className="tpl-part-detail">{t('templates.import.reviewAllHint')}</span>
          </span>
        </label>
      )}

      <ErrorLine t={t} error={err} className="dc-hint err" />
      <div className="dc-btns mc-btns">
        <button
          type="button"
          className="b y"
          data-act="install"
          disabled={!canApprove}
          onClick={() => void approve()}
        >
          {t('templates.card.install')}
        </button>
        <button type="button" className="b" data-act="not-now" disabled={busy} onClick={() => void refuse()}>
          {t('templates.card.notNow')}
        </button>
        <span className="mc-quiet">{quietHint}</span>
      </div>
    </div>
  );
}
