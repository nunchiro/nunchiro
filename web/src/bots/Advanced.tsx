import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import { library } from '../wire/library';
import type { T } from '../i18n';
import { leadOf, openSeat, useTeamNow, type Teammate } from '../lead/lead';
import { useInstalled } from './installed';
import { Icon } from '../icons/Icon';
import { Switch } from '../settings/shell/Row';

type Access = { enabled: boolean; changed: boolean; project?: string; expected: string; recommends: string[]; mcp: string[]; soul: string };

export function Advanced({ core, t, mate }: { core: CoreClient; t: T; mate: Teammate }) {
  const team = useTeamNow();
  const lead = leadOf(team, '') ?? leadOf(team, mate.project ?? '');
  const [installed, dismiss] = useInstalled(mate.id);
  const [open, setOpen] = useState(false);
  const [review, setReview] = useState(false);
  const [access, setAccess] = useState<Access>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const fold = useRef<HTMLDetailsElement>(null);
  const card = useRef<HTMLDivElement>(null);
  const acts = useRef<HTMLDivElement>(null);
  const eligible = !!mate.project && !mate.lead;
  useEffect(() => {
    if (!open) return;
    let live = true;
    setAccess(undefined);
    library<Access>(core, { do: 'bot', id: mate.id }).then(
      (a) => live && setAccess(a),
      (e) => live && setError(rawError(e)),
    );
    return () => {
      live = false;
    };
  }, [core, mate.id, mate.project, open]);

  const confirming = review && eligible && !!access && !access.enabled;
  // The confirm card opens below the switch, often past the bottom of a short window: bring it into view.
  useEffect(() => {
    if (!confirming) return;
    card.current?.scrollIntoView({ block: 'nearest' });
    acts.current?.scrollIntoView({ block: 'nearest' });
  }, [confirming]);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }
  const change = (enabled: boolean) =>
    run(async () => {
      if (!access || !eligible || !mate.project || access.project !== mate.project) return;
      setAccess(await library<Access>(core, { do: 'delegate', id: mate.id, project: mate.project, expected: access.expected, enabled }));
      setReview(false);
    });
  const ask = () =>
    run(async () => {
      if (!lead) return;
      const { session } = await openSeat(core, lead.id);
      await core.agentPrompt(session.id, t('library.question', { id: mate.id }));
    });
  return (
    <>
      {installed && (
        <div className="toast" role="status">
          {t('library.installed')}
          {eligible && (
            <button
              className="btn toast-act"
              type="button"
              onClick={() => {
                dismiss();
                setOpen(true);
                setReview(true);
                fold.current?.scrollIntoView({ block: 'center' });
              }}
            >
              {t('library.delegate')}
            </button>
          )}
          <button className="toast-x" type="button" aria-label={t('team.cancel')} onClick={dismiss}>
            <Icon name="x" size={12} />
          </button>
        </div>
      )}
      <details
        ref={fold}
        className="bot-card bot-models bot-adv"
        open={open}
        onToggle={(e) => {
          setOpen(e.currentTarget.open);
          if (!e.currentTarget.open) setReview(false);
        }}
      >
        <summary>
          <Icon name="chevron-right" size={12} />
          {t('library.advanced')}
        </summary>
        <div className="settings bots-levels bot-adv-body" role="region" aria-label={t('library.advanced')}>
          {access && (
            <>
              <div className="bot-field">
                {t('library.pinned')}
                <span className="bot-adv-val">{access.recommends.join(', ') || '—'}</span>
              </div>
              <div className="bot-field">
                {t('library.servers')}
                <span className="bot-adv-val">{access.mcp.join(', ') || '—'}</span>
              </div>
              {access.changed && <p role="status">{t('library.changed')}</p>}
              {eligible && (
                <label className="bot-adv-switch">
                  <Switch
                    checked={access.enabled}
                    label={t('library.delegate')}
                    disabled={busy || mate.project !== access.project}
                    onChange={(on) => (on ? setReview(true) : void change(false))}
                  />
                  <span>{t('library.delegate')}</span>
                </label>
              )}
              {review && eligible && !access.enabled && (
                <div className="bot-adv-review" ref={card}>
                  <p>{t('library.confirm', { project: mate.project! })}</p>
                  <pre className="sd-diff">{access.soul}</pre>
                </div>
              )}
            </>
          )}
          <div className="bot-acts" ref={acts}>
            {review && eligible && !!access && !access.enabled && (
              <>
                <button className="btn p" type="button" disabled={busy} onClick={() => void change(true)}>
                  {t('library.apply')}
                </button>
                <button className="btn" type="button" onClick={() => setReview(false)}>
                  {t('team.cancel')}
                </button>
              </>
            )}
            <button className="btn" type="button" disabled={busy || !lead} onClick={() => void ask()}>
              {t('library.ask')}
            </button>
          </div>
          <ErrorLine t={t} error={error} />
        </div>
      </details>
    </>
  );
}
