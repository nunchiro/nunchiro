import { library, type Style } from '../wire/library';
import { ModelIntelBanner } from './ModelIntelBanner';
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, ErrorLines, rawError } from '../errors';
import { PLAIN } from '../plainText';
import type { T } from '../i18n';
import { Reset, Row, Seg, Switch } from '../settings/shell/Row';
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

/** What Auto would do now, read once for the style and for the weekly use; `again` reads it after a change. */
export function useAutoPreview(core: CoreClient, project?: string) {
  const [revision, refresh] = useState(0);
  return { sim: useSimulation(core, project || '', String(revision)), again: () => refresh((n) => n + 1) };
}
type Preview = ReturnType<typeof useAutoPreview>;

const STYLES = ['balanced', 'save', 'one-plan', 'all-plans', 'quality-boost'] as const;
/** The style that Auto follows (`team.style`), one control under the accounts that Auto may use. */
export function StylePresets({ core, t, preview: { sim, again } }: Context & { preview: Preview }) {
  const [style, set, error, retry, ready] = useCoreFeature<Style>('team.style', 'balanced', core);
  const winner = sim?.winner;
  const pick = async (value: Style) => {
    if (await set(value)) again();
  };
  return (
    <section className="ssec auto-style" aria-label={t('library.style')}>
      <div className="srow auto-pick">
        <div className="sctl">
          <Seg
            name="auto-style"
            label={t('library.style')}
            value={ready ? style : null}
            disabled={!ready}
            options={STYLES.map((value) => [value, t(`library.${value}`)])}
            onChange={pick}
          />
          <Reset t={t} label={t('library.style')} show={ready && style !== 'balanced'} run={() => void pick('balanced')} />
        </div>
      </div>
      <p role="status" className="lib-note">
        {winner
          ? t('library.preview', { pick: [poolLabel(t, winner.pool), winner.model, winner.effort].filter(Boolean).join(' · ') })
          : t('library.unavailable')}
      </p>
      {style === 'quality-boost' && sim?.boost && (
        <p role="status" className="lib-note">{sim.boost}</p>
      )}
      <ErrorLine t={t} error={error} retry={retry} />
      <ModelIntelBanner core={core} t={t} />
    </section>
  );
}

/** Whether Auto learns the weekly use of each plan (`team.pace_learn`): a row of the page's Advanced fold. */
export function WeeklyUse({ core, t, preview: { sim, again } }: Context & { preview: Preview }) {
  const [learn, setLearn, error, retry, ready] = useCoreFeature<boolean>('team.pace_learn', true, core);
  const [forgetting, setForgetting] = useState(false);
  const [forgetError, setForgetError] = useState('');
  const pick = async (on: boolean) => {
    if (await setLearn(on)) again();
  };
  async function forget() {
    setForgetting(true);
    setForgetError('');
    try {
      await library(core, { do: 'forget_pace' });
      again();
    } catch (e) {
      setForgetError(rawError(e));
    } finally {
      setForgetting(false);
    }
  }
  return (
    <Row
      setting="weekly-use"
      label={t('library.paceUse')}
      desc={<span role="status">{paceNote(t, learn, sim?.pace)}</span>}
      reset={<Reset t={t} label={t('library.paceUse')} show={ready && !learn} run={() => void pick(true)} />}
      extra={<ErrorLines t={t} all={[[error, retry], [forgetError]]} />}
      control={
        <>
          <button type="button" className="btn" disabled={forgetting} aria-busy={forgetting || undefined} onClick={() => void forget()}>
            {t('library.paceForget')}
          </button>
          <Switch
            label={t('library.paceUse')}
            checked={learn}
            disabled={!ready}
            onChange={pick}
          />
        </>
      }
    />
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
