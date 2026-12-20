// Bot profile editing (job, place, leads toggle, name for non-Chief bots) and removal with confirmation.
import { useEffect, useState, type FormEvent } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import { draftOf, saveOp, type Draft } from '../features/team';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { setTeam, useTeamNow, type Team, type Teammate } from '../lead/lead';
import { PLAIN } from '../plainText';
import type { Schedule } from '../schedule/schedules';
import { Select } from '../settings/shell/Row';
import { basename } from '../tree';
import type { Session } from '../types';
import type { Bot } from './bots';
import { Advanced } from './Advanced';
import { BotSkills } from './BotSkills';

function Info({ t, label, text }: { t: T; label: string; text: string }) {
  return (
    <button type="button" className="team-info" aria-label={t('team.about', { label })} aria-description={text} data-tip={text}>
      <Icon name="info" size={12} />
    </button>
  );
}

export function BotDetails({ core, t, bot, mate, projects, home }: { core: CoreClient; t: T; bot: Bot; mate: Teammate; projects: string[]; home?: string }) {
  const team = useTeamNow();
  const savedPrivate = team.reaches?.[mate.id]?.private === true;
  const [draft, setDraft] = useState<Draft>(() => draftOf(mate, savedPrivate));
  const [error, setError] = useState<unknown>('');
  const [busy, setBusy] = useState(false);
  const saved = JSON.stringify(draftOf(mate, savedPrivate));
  useEffect(() => {
    setDraft(draftOf(mate, savedPrivate));
    setError('');
  }, [saved]); // eslint-disable-line react-hooks/exhaustive-deps
  const dirty = JSON.stringify(draft) !== saved;
  const isChief = bot.seat.kind === 'chief';
  const places = [...new Set([...projects.filter((p) => p !== home), ...(draft.project ? [draft.project] : [])])];

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!draft.name.trim() || !draft.job.trim()) return;
    setBusy(true);
    setError('');
    try {
      const op = saveOp({ ...draft, privateReach: draft.privateReach !== savedPrivate ? draft.privateReach : undefined });
      const got = (await core.request(op)) as Team;
      setTeam(got);
      const now = got.teammates.find((m) => m.id === mate.id);
      if (now) setDraft(draftOf(now, got.reaches?.[mate.id]?.private === true));
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <section className="bot-card bot-details settings bots-levels" role="region" data-bot-details aria-label={t('team.form')}>
        <form onSubmit={(e) => void save(e)}>
          {!isChief && (
            <label className="bot-field">
              <span>
                {t('team.name')} <small className="req">{t('team.required')}</small>
              </span>
              <input {...PLAIN} className="sinp" aria-label={t('team.name')} required value={draft.name} maxLength={40} autoComplete="off" spellCheck={false} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
              {draft.name.length >= 40 && (
                <small className="req" role="status">
                  {t('team.nameMax')}
                </small>
              )}
            </label>
          )}
          <label className="bot-field">
            <span>
              {t('team.job')} <small className="req">{t('team.required')}</small>
            </span>
            <textarea {...PLAIN} className="sinp bot-job-in" aria-label={t('team.job')} required rows={3} value={draft.job} maxLength={2000} placeholder={t('team.jobHint')} onChange={(e) => setDraft({ ...draft, job: e.target.value })} />
          </label>
          {!isChief && (
            <div className="team-f">
              <span className="team-k">
                <span aria-hidden>{t('team.where')}</span>
                <Info t={t} label={t('team.where')} text={t('team.whereTip')} />
              </span>
              <Select label={t('team.where')} value={draft.project} onChange={(project) => setDraft({ ...draft, project })}>
                <option value="">{t('team.home')}</option>
                {places.map((p) => (
                  <option key={p} value={p}>
                    {basename(p)}
                  </option>
                ))}
              </Select>
            </div>
          )}
          <div className="team-leads">
            <label className="team-lead">
              <input type="checkbox" checked={draft.lead} onChange={(e) => setDraft({ ...draft, lead: e.target.checked })} />
              <span>{t('lead.leads')}</span>
            </label>
            <Info t={t} label={t('lead.leads')} text={t('lead.leadsNote')} />
          </div>
          <div className="team-leads">
            <label className="team-lead">
              <input type="checkbox" data-bot-private-reach checked={!!draft.privateReach} onChange={(e) => setDraft({ ...draft, privateReach: e.target.checked })} />
              <span>{t('lead.privateReach')}</span>
            </label>
            <Info t={t} label={t('lead.privateReach')} text={t('lead.privateReachNote')} />
          </div>
          <ErrorLine t={t} error={error ? rawError(error) : ''} />
          <div className="bot-acts">
            <button type="submit" className="btn p" disabled={busy || !dirty || !draft.name.trim() || !draft.job.trim()} aria-busy={busy || undefined}>
              {t('team.save')}
            </button>
            {dirty && (
              <button type="button" className="btn" disabled={busy} onClick={() => (setDraft(draftOf(mate, savedPrivate)), setError(''))}>
                {t('team.cancel')}
              </button>
            )}
          </div>
        </form>
      </section>
      <BotSkills core={core} t={t} bot={bot} />
      <Advanced key={mate.id} core={core} t={t} mate={mate} />
    </>
  );
}

export function BotRemove({ core, t, mate, sessions, schedules, onRemoved }: { core: CoreClient; t: T; mate: Teammate; sessions: Session[]; schedules: Schedule[]; onRemoved: () => void }) {
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>('');
  const running = sessions.some((s) => s.teammate === mate.id && s.state === 'running');
  const activeScheds = schedules.filter((x) => !x.paused).length;
  const confirm = async () => {
    setBusy(true);
    setError('');
    try {
      const got = (await core.request({ op: 'team_remove', id: mate.id })) as Team;
      setTeam(got);
      onRemoved();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="bot-card bot-remove" data-bot-remove>
      <ErrorLine t={t} error={error ? rawError(error) : ''} />
      {asking ? (
        <div className="bot-ask" role="group" aria-label={t('team.removeAsk', { name: mate.name })}>
          <span>
            {[
              t('team.removeAsk', { name: mate.name }),
              running && t('team.removeSeat'),
              activeScheds > 0 && t(activeScheds === 1 ? 'team.removeSchedules.one' : 'team.removeSchedules.other', { n: activeScheds }),
            ]
              .filter(Boolean)
              .join(' ')}
          </span>
          <div className="bot-acts">
            <button type="button" className="btn danger" disabled={busy} aria-busy={busy || undefined} onClick={() => void confirm()}>
              {t('team.remove')}
            </button>
            <button type="button" className="btn" autoFocus disabled={busy} onClick={() => (setAsking(false), setError(''))}>
              {t('team.cancel')}
            </button>
          </div>
        </div>
      ) : (
        <div className="bot-acts">
          <button type="button" className="btn danger" data-bot-remove-btn onClick={() => setAsking(true)}>
            {t('team.remove')}
          </button>
        </div>
      )}
    </section>
  );
}
