import { library, type Style } from '../wire/library';
import { ModelIntelBanner } from './ModelIntelBanner';
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import { PLAIN } from '../plainText';
import type { T } from '../i18n';
import { useCoreFeature } from '../settings/useFeatureSetting';

const harnesses: Record<string, string> = { claude: 'Claude', codex: 'Codex', openrouter: 'OpenRouter', gemini: 'Gemini' };

function poolLabel(t: T, pool: string) {
  const split = pool.indexOf(':');
  if (split < 0) return pool;
  const agent = pool.slice(0, split);
  const account = pool.slice(split + 1);
  return `${harnesses[agent] ?? agent} · ${account === 'own' ? t('usage.own') : account}`;
}

const SHOWN = 8;
type Context = { core: CoreClient; t: T; project?: string };
type Listing = { roots: string[]; skills: { name: string; full: boolean; source: string }[]; pending: string[] };
type PaceStatus = {
  enabled: boolean;
  weeks: number;
  reserved_pct: number;
  fallback: boolean;
  line: string;
};
type Simulation = {
  winner?: { pool: string; model?: string; effort?: string };
  pools: { pool: string; freshness: 'fresh' | 'stale' | 'unknown' | 'exhausted'; running: number }[];
  pace?: PaceStatus;
  boost?: string;
};

export function SkillLibrary({ core, t, project }: Context) {
  const [all, setAll] = useState(false);
  const [data, setData] = useState<Listing>();
  const [path, setPath] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (busy) return;
    let live = true;
    library<Listing>(core, { do: 'list', project }).then(
      (v) => live && setData(v),
      (e) => live && setError(rawError(e)),
    );
    return () => {
      live = false;
    };
  }, [core, project, busy]);
  async function stage() {
    setBusy(true);
    setError('');
    try {
      await library(core, { do: 'stage', path });
      setPath('');
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  }
  const skills = data?.skills ?? [];
  const shown = all ? skills : skills.slice(0, SHOWN);
  return (
    <section className="ssec skill-lib" aria-label={t('library.title')}>
      <h2>
        {t('library.title')}
        {data && <span className="lib-count">{t('library.count', { count: skills.length })}</span>}
      </h2>
      {!!data?.roots.length && (
        <div className="lib-roots" aria-label={t('library.roots')}>
          {data.roots.map((p) => (
            <div key={p} className="mono" title={p} data-menu="path" data-menu-arg={p}>
              {p.split('/').filter(Boolean).slice(-2).join('/')}
            </div>
          ))}
        </div>
      )}
      {!!shown.length && (
        <ul className="lib-list">
          {shown.map((s) => (
            <li key={s.name} title={s.source}>
              <b>{s.name}</b> · {t(s.full ? 'library.full' : 'library.part')}
            </li>
          ))}
        </ul>
      )}
      {skills.length > SHOWN && (
        <button type="button" className="btn lib-more" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? t('library.showFewer') : t('library.showAll', { count: skills.length })}
        </button>
      )}
      <div className="lib-add">
        <input
          {...PLAIN}
          className="sinp"
          aria-label={t('library.path')}
          placeholder={t('library.path')}
          value={path}
          onChange={(e) => setPath(e.target.value)}
        />
        <button type="button" className="btn" disabled={busy || !path.trim()} aria-busy={busy || undefined} data-idle={(!busy && !path.trim()) || undefined} onClick={() => void stage()}>
          {t('library.stage')}
        </button>
      </div>
      {!!data?.pending.length && (
        <p role="status" className="lib-note">
          {t('library.pending')} · {data.pending.join(', ')}
        </p>
      )}
      <ErrorLine error={error} t={t} />
    </section>
  );
}

function useSimulation(core: CoreClient, project: string, revision: string) {
  const [data, setData] = useState<Simulation>();
  useEffect(() => {
    let live = true;
    const update = () =>
      library<Simulation>(core, { do: 'simulate', project }).then(
        (v) => live && setData(v),
        () => live && setData(undefined),
      );
    void update();
    const timer = window.setInterval(update, 30000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [core, project, revision]);
  return data;
}

function paceNote(t: T, paceLearn: boolean, pace?: PaceStatus): string {
  const pct = pace?.reserved_pct ?? 10;
  if (!paceLearn || (pace && !pace.enabled)) return t('library.paceOff', { pct });
  if (pace?.fallback) return t('library.paceFallback', { pct });
  if (pace && pace.weeks >= 3) return t('library.paceLearned', { weeks: pace.weeks, pct });
  return t('library.paceBaseline', { weeks: pace?.weeks ?? 0, pct });
}

export function StylePresets({ core, t, project }: Context) {
  const [style, set, error, styleRetry, ready] = useCoreFeature<Style>('team.style', 'balanced', core);
  const [paceLearn, setPaceLearn, paceError, paceRetry, paceReady] = useCoreFeature<boolean>('team.pace_learn', true, core);
  const [revision, refresh] = useState(0);
  const [forgetting, setForgetting] = useState(false);
  const [forgetError, setForgetError] = useState('');
  const sim = useSimulation(core, project || '', String(revision));
  const winner = sim?.winner;
  async function forgetPattern() {
    setForgetting(true);
    setForgetError('');
    try {
      await library(core, { do: 'forget_pace' });
      refresh((n) => n + 1);
    } catch (e) {
      setForgetError(rawError(e));
    } finally {
      setForgetting(false);
    }
  }
  return (
    <section className="ssec" aria-label={t('library.style')}>
      <h3>{t('library.style')}</h3>
      <div className="acts2 lib-presets">
        {(['balanced', 'save', 'one-plan', 'all-plans', 'quality-boost'] as const).map((value) => (
          <button
            key={value}
            type="button"
            className="btn"
            disabled={!ready}
            aria-pressed={style === value}
            onClick={async () => {
              if (await set(value)) refresh((n) => n + 1);
            }}
          >
            {t(`library.${value}`)}
          </button>
        ))}
      </div>
      <p role="status" className="lib-note">
        {winner
          ? t('library.preview', { pick: [poolLabel(t, winner.pool), winner.model, winner.effort].filter(Boolean).join(' · ') })
          : t('library.unavailable')}
      </p>
      <p role="status" className="lib-note">
        {paceNote(t, paceLearn, sim?.pace)}
      </p>
      {style === 'quality-boost' && sim?.boost && (
        <p role="status" className="lib-note">{sim.boost}</p>
      )}
      <div className="acts2 lib-presets">
        <button
          type="button"
          className="btn"
          disabled={!paceReady}
          aria-pressed={paceLearn}
          onClick={async () => {
            if (await setPaceLearn(!paceLearn)) refresh((n) => n + 1);
          }}
        >
          {t('library.paceUse')}
        </button>
        <button
          type="button"
          className="btn"
          disabled={forgetting}
          aria-busy={forgetting || undefined}
          onClick={() => void forgetPattern()}
        >
          {t('library.paceForget')}
        </button>
      </div>
      <ErrorLine t={t} error={error || paceError || forgetError} retry={error ? styleRetry : paceError ? paceRetry : undefined} />
      <ModelIntelBanner core={core} t={t} />
    </section>
  );
}

export function PoolStatus({ core, t }: Context) {
  const data = useSimulation(core, '', '');
  return (
    <div className="acts2">
      {data?.pools.map((p) => (
        <span className="tpl-chip" key={p.pool}>
          {poolLabel(t, p.pool)} · {t(`library.${p.freshness}`)} · {t('library.running', { count: p.running })}
        </span>
      ))}
    </div>
  );
}
