import { library, type Style } from '../wire/library';
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { useCoreFeature } from '../settings/useFeatureSetting';

type Context = { core: CoreClient; t: T; project?: string };
type Listing = { roots: string[]; skills: { name: string; full: boolean; source: string }[]; pending: string[] };
type Simulation = {
  winner?: { pool: string; model?: string; effort?: string };
  pools: { pool: string; freshness: 'fresh' | 'stale' | 'unknown' | 'exhausted'; running: number }[];
};

export function SkillLibrary({ core, t, project }: Context) {
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<Listing>();
  const [path, setPath] = useState('');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!open || busy) return;
    let live = true;
    library<Listing>(core, { do: 'list', project }).then(
      (v) => live && setData(v),
      (e) => live && setError(rawError(e)),
    );
    return () => {
      live = false;
    };
  }, [core, open, project, busy]);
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
  return (
    <details className="ssec" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{t('library.title')}</summary>
      <details>
        <summary>{t('library.roots')}</summary>
        {data?.roots.map((p) => (
          <div key={p} className="mono">
            {p}
          </div>
        ))}
      </details>
      {data?.skills.map((s) => (
        <p key={s.name} title={s.source}>
          <b>{s.name}</b> · {t(s.full ? 'library.full' : 'library.part')}
        </p>
      ))}
      <div className="acts2">
        <input
          className="sinp"
          aria-label={t('library.path')}
          placeholder={t('library.path')}
          value={path}
          onChange={(e) => setPath(e.target.value)}
        />
        <button type="button" className="btn" disabled={busy || !path.trim()} onClick={() => void stage()}>
          {t('library.stage')}
        </button>
      </div>
      {!!data?.pending.length && (
        <p role="status">
          {t('library.pending')} · {data.pending.join(', ')}
        </p>
      )}
      <ErrorLine error={error} t={t} />
    </details>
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

export function StylePresets({ core, t, project }: Context) {
  const [style, set, error, , ready] = useCoreFeature<Style>('team.style', 'balanced', core);
  const [revision, refresh] = useState(0);
  const winner = useSimulation(core, project || '', String(revision))?.winner;
  return (
    <section className="ssec" aria-label={t('library.style')}>
      <h3>{t('library.style')}</h3>
      <div className="acts2">
        {(['balanced', 'one-plan', 'all-plans'] as const).map((value) => (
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
      <p role="status">
        {winner
          ? t('library.preview', { pick: [winner.pool, winner.model, winner.effort].filter(Boolean).join(' · ') })
          : t('library.unavailable')}
      </p>
      <ErrorLine t={t} error={error} />
    </section>
  );
}

export function PoolStatus({ core, t }: Context) {
  const data = useSimulation(core, '', '');
  return (
    <div className="acts2">
      {data?.pools.map((p) => (
        <span className="tpl-chip" key={p.pool}>
          {p.pool} · {t(`library.${p.freshness}`)} · {t('library.running', { count: p.running })}
        </span>
      ))}
    </div>
  );
}
