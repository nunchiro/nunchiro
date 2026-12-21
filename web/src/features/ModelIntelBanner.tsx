import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { library, proposeConfig, type ConfigProposal } from '../wire/library';

type StatRow = {
  model: string;
  cohort: string;
  level: string;
  kept: number;
  total: number;
  raw_counts: string;
  demotion?: { summary: string } | null;
};

type IntelSnapshot = {
  discovery: {
    unseen_models: string[];
    banner?: string;
    alerts: { model: string; kind: string; detail: string }[];
  };
  default_role: string;
  default_harness: string;
  stats: StatRow[];
};

type ScoutReport = {
  candidate: string;
  lines: string[];
  unverified_signal: string[];
  proposal: ConfigProposal;
};

type ScoutReply = {
  report: ScoutReport;
  refresh_error?: string | null;
};

export function ModelIntelBanner({ core, t }: { core: CoreClient; t: T }) {
  const [intel, setIntel] = useState<IntelSnapshot>();
  const [report, setReport] = useState<ScoutReport>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [notice, setNotice] = useState('');
  const [rev, setRev] = useState(0);

  useEffect(() => {
    let live = true;
    library<IntelSnapshot>(core, { do: 'model_intel' }).then(
      (v) => live && setIntel(v),
      () => live && setIntel(undefined),
    );
    return () => {
      live = false;
    };
  }, [core, rev]);

  const unseen = intel?.discovery.unseen_models ?? [];
  const primary = unseen[0];
  const stats = intel?.stats ?? [];
  if (!unseen.length && !stats.length && !report) return null;

  async function scout(model: string) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const res = await library<ScoutReply>(core, { do: 'model_scout', model, refresh: true });
      setReport(res.report);
      if (res.refresh_error) setError(rawError(res.refresh_error));
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }

  async function adopt(model: string) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const proposal: ConfigProposal =
        report?.candidate === model
          ? report.proposal
          : {
              key: 'roles.model',
              role: intel?.default_role || 'Builder',
              harness: model.includes('/') ? 'openrouter' : intel?.default_harness || 'openrouter',
              model,
              why: `Adopt ${model} for ${intel?.default_role || 'Builder'}`,
            };
      await proposeConfig(core, proposal);
      setNotice(t('library.modelAdoptQueued'));
      setRev((n) => n + 1);
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }

  async function ignore(model: string) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      await library(core, { do: 'model_ignore', model });
      if (report?.candidate === model) setReport(undefined);
      setRev((n) => n + 1);
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="lib-model-intel" role="region" aria-label={t('library.modelIntel')}>
      {!!unseen.length && primary && (
        <>
          <p role="status" className="lib-note">
            {t('library.modelNewBanner', { models: unseen.join(', ') })}
          </p>
          <div className="acts2 lib-presets">
            <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void scout(primary)}>
              {t('library.modelResearch')}
            </button>
            <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void adopt(primary)}>
              {t('library.modelAdoptNow')}
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => void ignore(primary)}>
              {t('library.modelIgnore')}
            </button>
          </div>
        </>
      )}
      {report && (
        <div className="lib-scout-report">
          <ul className="lib-list">
            {report.lines.slice(0, 3).map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
          {!!report.unverified_signal.length && (
            <details className="lib-note">
              <summary>{t('library.modelUnverified')}</summary>
              <ul className="lib-list">
                {report.unverified_signal.map((note) => (
                  <li key={note}>{note}</li>
                ))}
              </ul>
            </details>
          )}
        </div>
      )}
      {!!stats.length && (
        <ul className="lib-list" aria-label={t('library.modelStats')}>
          {stats.slice(0, 6).map((row) => (
            <li key={`${row.model}|${row.cohort}|${row.level}`}>
              <b>{row.model}</b> · {row.cohort}/{row.level} · {row.raw_counts}
            </li>
          ))}
        </ul>
      )}
      {notice && (
        <p role="status" className="lib-note">
          {notice}
        </p>
      )}
      <ErrorLine t={t} error={error} />
    </div>
  );
}
