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
  tie_break_weight?: number;
  demotion?: { summary: string } | null;
};

type ObservedModel = {
  model: string;
  harness: string;
};

type ModelAlert = {
  model: string;
  kind: string;
  detail: string;
};

type IntelSnapshot = {
  discovery: {
    unseen_models: string[];
    unseen_entries?: ObservedModel[];
    banner?: string;
    alerts: ModelAlert[];
  };
  default_role: string;
  default_harness: string;
  current_model?: string | null;
  stats: StatRow[];
};

type ScoutReport = {
  candidate: string;
  lines: string[];
  unverified_signal: string[];
  proposal: ConfigProposal;
  local_stats_summary?: string | null;
  tie_break_weight?: number | null;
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

  const entries: ObservedModel[] =
    intel?.discovery.unseen_entries?.length
      ? intel.discovery.unseen_entries
      : (intel?.discovery.unseen_models ?? []).map((model) => ({
          model,
          harness: intel?.default_harness || 'claude',
        }));
  const unseen = entries.map((e) => e.model);
  const primary = entries[0];
  const alerts = intel?.discovery.alerts ?? [];
  const stats = intel?.stats ?? [];
  const activeModel = report?.candidate || intel?.current_model || '';
  if (!entries.length && !alerts.length && !stats.length && !report) return null;

  async function refreshIntel() {
    try {
      const v = await library<IntelSnapshot>(core, { do: 'model_intel' });
      setIntel(v);
    } catch {
      setIntel(undefined);
    }
  }

  async function scout(model: string, refresh: boolean) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const res = await library<ScoutReply>(core, { do: 'model_scout', model, refresh });
      setReport(res.report);
      if (refresh) await refreshIntel();
      if (res.refresh_error) setError(rawError(res.refresh_error));
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }

  async function adopt(entry: ObservedModel) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const role = intel?.default_role || 'Builder';
      const fallbackHarness = entry.harness || intel?.default_harness || 'claude';
      const baseProposal = report?.candidate === entry.model ? report.proposal : undefined;
      const proposal: ConfigProposal =
        baseProposal && baseProposal.key === 'roles.model'
          ? {
              ...baseProposal,
              harness: entry.harness || baseProposal.harness || fallbackHarness,
            }
          : {
              key: 'roles.model',
              role,
              harness: fallbackHarness,
              model: entry.model,
              why: `Adopt ${entry.model} for ${role}`,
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

  async function ignore(models: string[]) {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      for (const model of models) {
        await library(core, { do: 'model_ignore', model });
        if (report?.candidate === model) setReport(undefined);
      }
      setRev((n) => n + 1);
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }

  async function recordOutcome(model: string, outcome: 'kept' | 'redone') {
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const cohort = (intel?.default_role || 'code').trim().toLowerCase().replace(/[^a-z0-9_-]/g, '_') || 'code';
      await library(core, { do: 'model_outcome', model, cohort, level: 'standard', outcome });
      setNotice(t('library.modelOutcomeSaved'));
      setRev((n) => n + 1);
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="lib-model-intel" role="region" aria-label={t('library.modelIntel')}>
      {!!entries.length && primary && (
        <>
          <p role="status" className="lib-note">
            {t('library.modelNewBanner', { models: unseen.join(', ') })}
          </p>
          <div className="acts2 lib-presets">
            <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void scout(primary.model, false)}>
              {t('library.modelResearch')}
            </button>
            <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void scout(primary.model, true)}>
              {t('library.modelCheckOnline')}
            </button>
            <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void adopt(primary)}>
              {t('library.modelAdoptNow')}
            </button>
            <button type="button" className="btn" disabled={busy} onClick={() => void ignore([primary.model])}>
              {t('library.modelIgnore')}
            </button>
            {entries.length > 1 && (
              <button type="button" className="btn" disabled={busy} onClick={() => void ignore(unseen)}>
                {t('library.modelIgnoreAll')}
              </button>
            )}
          </div>
        </>
      )}
      {!!alerts.length && (
        <ul className="lib-list" aria-label={t('library.modelAlerts')}>
          {alerts.map((alert) => (
            <li key={`${alert.model}|${alert.kind}`} className="lib-note">
              {alert.detail}
            </li>
          ))}
        </ul>
      )}
      {report && (
        <div className="lib-scout-report">
          <ul className="lib-list">
            {report.lines.slice(0, 3).map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
          <div className="acts2 lib-presets">
            <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void scout(report.candidate, true)}>
              {t('library.modelCheckOnline')}
            </button>
          </div>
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
              {row.demotion ? ` · ${row.demotion.summary}` : ''}
            </li>
          ))}
        </ul>
      )}
      {activeModel && (!!stats.length || !!report) && (
        <div className="acts2 lib-presets">
          <button type="button" className="btn" disabled={busy} onClick={() => void recordOutcome(activeModel, 'kept')}>
            {t('library.modelMarkKept')}
          </button>
          <button type="button" className="btn" disabled={busy} onClick={() => void recordOutcome(activeModel, 'redone')}>
            {t('library.modelMarkRedone')}
          </button>
        </div>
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
