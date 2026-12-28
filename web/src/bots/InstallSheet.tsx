// Declarative template review sheet: shows origin, seat, reach ceiling, target place, per-part
// checkboxes (with verbatim precheck), and expandable details before installing a built-in template.
import { useMemo, useState, type FormEvent } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { refreshTeam } from '../lead/lead';
import { installedBot } from './installed';
import { openBots } from './bots';
import { Select } from '../settings/shell/Row';
import { basename } from '../tree';
import { InstallDetailsView } from './InstallDetailsView';
import './templates.css';
import { SUBJECTS, type InstallPart, type ReachSpec, type TemplateInfo } from './templateTypes';

function reachWords(t: T, reach: ReachSpec): string[] {
  const webKey =
    reach.web === 'sealed'
      ? 'templates.reach.webSealed'
      : reach.web === 'named'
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

type Props = {
  core: CoreClient;
  t: T;
  template: TemplateInfo;
  projects: string[];
  front: string | null;
  onBack: () => void;
  onClose: () => void;
};

export function InstallSheet({ core, t, template, projects, front, onBack, onClose }: Props) {
  const initialPlace = template.starts_in_project && front && projects.includes(front) ? front : '';
  const [place, setPlace] = useState(initialPlace);
  const [checked, setChecked] = useState<Record<string, boolean>>(() =>
    Object.fromEntries(template.parts.map((p) => [p.id, p.default_on])),
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>('');

  const actionableParts = useMemo(
    () => template.parts.filter((p) => p.kind !== 'need'),
    [template.parts],
  );
  const needParts = useMemo(
    () => template.parts.filter((p) => p.kind === 'need'),
    [template.parts],
  );
  const selectedIds = useMemo(
    () => actionableParts.filter((p) => checked[p.id]).map((p) => p.id),
    [actionableParts, checked],
  );
  const ready = selectedIds.length > 0 && !busy;

  const toggle = (id: string) => {
    setChecked((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!ready) return;
    setBusy(true);
    setError('');
    try {
      const reply = (await core.request({
        op: 'bot_template_install',
        target: template.key,
        ...(place ? { place } : {}),
        parts: selectedIds,
        confirmed: true,
      })) as { installed: boolean; bot_id?: string };
      if (reply.installed) await refreshTeam(core);
      onClose();
      if (reply.installed && reply.bot_id) {
        installedBot(reply.bot_id);
        openBots(reply.bot_id);
      }
    } catch (err) {
      setError(err);
      setBusy(false);
    }
  };

  return (
    <form className="tpl-sheet" data-template-sheet={template.key} onSubmit={(e) => void submit(e)}>
      <div className="tpl-head">
        <button type="button" className="bot-back" data-template-back disabled={busy} onClick={onBack}>
          ← {t('templates.back')}
        </button>
        <button type="button" className="nb-btn quiet" disabled={busy} onClick={onClose}>
          {t('templates.close')}
        </button>
      </div>
      <div className="tpl-sheet-title">
        <h2>{template.name}</h2>
        {SUBJECTS.includes(template.group) && <span className="tpl-badge">{t(`templates.group.${template.group}`)}</span>}
        <span className="tpl-badge" data-install-origin="builtin">
          {t('templates.origin.builtin')}
        </span>
        <span className="tpl-hash">{t('templates.hash', { hash: template.hash.slice(0, 12) })}</span>
      </div>
      <p className="tpl-desc">{template.description}</p>
      <p className="tpl-job">{template.job}</p>

      <div className="tpl-meta">
        <div className="tpl-meta-row">
          <span className="tpl-label">{t('templates.reach')}</span>
          <div className="tpl-chips">
            {template.seat === 'chief' && (
              <span className="tpl-chip" data-install-seat="chief">
                {t('templates.seat.chief')}
              </span>
            )}
            {template.seat === 'lead' && (
              <span className="tpl-chip" data-install-seat="lead">
                {t('templates.seat.lead')}
              </span>
            )}
            {reachWords(t, template.reach).map((word) => (
              <span key={word} className="tpl-chip">
                {word}
              </span>
            ))}
          </div>
        </div>
        <label className="tpl-meta-row">
          <span className="tpl-label">{t('templates.place')}</span>
          <Select label={t('templates.place')} value={place} onChange={setPlace}>
            <option value="">{t('templates.placeHome')}</option>
            {projects.map((p) => (
              <option key={p} value={p}>
                {basename(p)}
              </option>
            ))}
          </Select>
        </label>
      </div>

      <div className="tpl-parts" role="group" aria-label={t('templates.parts')}>
        <div className="tpl-label">{t('templates.parts')}</div>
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
                <b>{part.label}</b>
                <span className="tpl-badge">{partKindLabel(t, part.kind)}</span>
                {!part.default_on && (
                  <span className="tpl-off-badge">{t('templates.part.offByDefault')}</span>
                )}
              </span>
              <span className="tpl-part-detail">{part.detail}</span>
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
                <b>{part.label}</b>
                <span className="tpl-badge">{t('templates.part.need')}</span>
              </span>
              <span className="tpl-part-detail">{part.detail}</span>
            </span>
          </div>
        ))}
      </div>

      <InstallDetailsView details={template.details} t={t} />

      <ErrorLine t={t} error={error ? rawError(error) : ''} />
      {selectedIds.length === 0 && <p className="tpl-hint">{t('templates.card.pickOne')}</p>}
      <div className="nb-foot">
        <span className="tpl-hint">{t('templates.stageHint')}</span>
        <button type="submit" className="nb-btn primary" data-template-stage disabled={!ready}>
          {busy ? t('templates.staging') : t('templates.stage')}
        </button>
      </div>
    </form>
  );
}
