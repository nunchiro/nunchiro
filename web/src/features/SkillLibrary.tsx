import { library, type Style } from '../wire/library';
import { ModelIntelBanner } from './ModelIntelBanner';
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, ErrorLines, rawError } from '../errors';
import { PLAIN } from '../plainText';
import type { T } from '../i18n';
import { leaveTypedField } from '../keepTyped';
import { Icon } from '../icons/Icon';
import { Info } from '../settings/shell/Info';
import { Reset, Row, Seg, Switch, tilde } from '../settings/shell/Row';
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
/** `full`: the folder is no link. A core older than this window sends no `description`. */
type Place = { full: boolean; source: string; description?: string };
/** `folders`: every listed folder with a skill of this name, and what lies there. An older core does not send it. */
type Listing = { roots: string[]; skills: (Place & { name: string; folders?: (Place & { folder: string })[] })[]; pending: string[] };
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

/** One read of the library for both of its places on the Skills tab: the added skills and the found ones. */
export function useLibrary(core: CoreClient, project?: string) {
  const [data, setData] = useState<Listing>();
  const [path, setPath] = useState('');
  const [unread, setUnread] = useState('');
  const [refused, setRefused] = useState('');
  const [busy, setBusy] = useState(false);
  const [asked, setAsked] = useState(0); // inspections that ended: each can change the list
  const form = useRef(0); // the form that is typed in now: Cancel ends it, and a late answer to it changes no newer one
  useEffect(() => {
    let live = true;
    library<Listing>(core, { do: 'list', project }).then(
      (v) => live && (setData({ ...v, roots: [...new Set(v.roots)] }), setUnread('')), // a project that is the home folder has its folders twice
      (e) => live && setUnread(rawError(e)),
    );
    return () => {
      live = false;
    };
  }, [core, project, asked]);
  async function stage() {
    const mine = form.current;
    setBusy(true);
    setRefused('');
    try {
      await library(core, { do: 'stage', path });
      if (form.current !== mine) return false;
      drop();
      return true;
    } catch (e) {
      if (form.current === mine) (setRefused(rawError(e)), setBusy(false));
      return false;
    } finally {
      setAsked((n) => n + 1);
    }
  }
  const drop = () => (form.current++, setPath(''), setRefused(''), setBusy(false));
  // The core lists a skill of this folder only when it is an approved copy (library/scan.rs).
  const added = (s: Listing['skills'][number]) => isVault(folderOf(s.source));
  const skills = data?.skills ?? [];
  return { data, added: skills.filter(added), found: skills.filter((s) => !added(s)), path, setPath, unread, refused, busy, stage, drop };
}
type Library = ReturnType<typeof useLibrary>;
const isVault = (folder: string) => folder.endsWith('/library/vault');
const folderOf = (source: string) => source.slice(0, source.lastIndexOf('/'));
/** A folder in few words, with no absolute path: from `~`, or its last three parts. The full path is its tooltip. */
const shortFolder = (p: string) => (tilde(p).startsWith('~') ? tilde(p) : p.split('/').slice(-3).join('/'));

/** Whether one of the texts, taken together, has every word of `query`; with no words everything matches. */
export function finder(query: string) {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return (...texts: (string | false | undefined)[]) => {
    const text = texts.filter(Boolean).join(' ').toLowerCase();
    return words.every((w) => text.includes(w));
  };
}
type Find = ReturnType<typeof finder>;

/** The approved copies and the ones that wait for the owner's answer, as rows of the card with the user's own skills. */
export function AddedSkills({ t, lib, find }: { t: T; lib: Library; find: Find }) {
  const { data, added } = lib;
  return (
    <>
      {added.map((s) => (
        <Row
          key={s.name}
          className={find(s.name) ? undefined : 'ext-off'}
          label={<span className="mono">{s.name}</span>}
          desc={<span title={s.source}>{t('library.added')}</span>}
        />
      ))}
      {!!data?.pending.length && (
        <p role="status" className="empty">
          {t('library.pending')} · {data.pending.join(', ')}
        </p>
      )}
    </>
  );
}

/** The way to add an approved copy: the core inspects the folder, and the owner answers in the decisions. */
export function AddFolder({ t, lib: { path, setPath, busy, stage, refused, drop }, onDone }: { t: T; lib: Library; onDone: () => void }) {
  const cancel = () => (drop(), onDone());
  return (
    <form
      aria-label={t('library.addFolder')}
      onSubmit={(e) => {
        e.preventDefault();
        if (!busy && path.trim()) void stage().then((ok) => ok && onDone());
      }}
      onKeyDown={(e) => e.key === 'Escape' && !e.nativeEvent.isComposing && (e.preventDefault(), e.stopPropagation(), leaveTypedField() || cancel())}
    >
      <Row
        className="lib-add"
        label={t('library.addFolder')}
        control={
          <>
            <input {...PLAIN} className="sinp" autoFocus aria-label={t('library.path')} placeholder={t('library.path')} value={path} onChange={(e) => setPath(e.target.value)} />
            <button type="submit" className="btn p" disabled={busy || !path.trim()} aria-busy={busy || undefined} data-idle={(!busy && !path.trim()) || undefined}>
              {t('library.stage')}
            </button>
            <button type="button" className="btn" onClick={cancel}>
              {t('extView.cancel')}
            </button>
          </>
        }
      />
      <ErrorLine error={refused} t={t} />
    </form>
  );
}

/** The skills in the folders of the agents, read only. A row names the real folder: a linked skill lies elsewhere, so the
 *  name of an agent would be a guess. `find`: the search of the tab, over all of them. `off`: another tab is shown. */
export function SkillLibrary({ t, lib: { data, found, unread }, find, searching, off }: { t: T; lib: Library; find: Find; searching: boolean; off: boolean }) {
  const [all, setAll] = useState(false);
  const [picked, setPicked] = useState('');
  const folders = (data?.roots ?? []).filter((p) => !isVault(p) && found.some((s) => s.folders?.some((f) => f.folder === p)));
  const folder = folders.includes(picked) ? picked : ''; // another project has other folders
  // With one folder chosen, a row is the skill that lies there: its text, its place, and whether it is a link.
  const here = folder
    ? found.flatMap((s) => {
        const at = s.folders?.find((f) => f.folder === folder);
        return at ? [{ ...s, ...at }] : [];
      })
    : found;
  const place = (s: Place) => shortFolder(folder || folderOf(s.source));
  const hits = here.filter((s) => find(s.name, s.description, place(s)));
  const shown = all || searching ? hits : hits.slice(0, SHOWN);
  return (
    <section className={`ssec skill-lib${off ? ' ext-off' : ''}`} aria-labelledby="h-lib-found">
      <h2 id="h-lib-found">{t('library.found')}</h2>
      {data && (
        <div className="lib-head">
          <p className="lede">
            {t('library.foundNote', { count: found.length })}
            {here.some((s) => !s.full) && (
              <>
                {' '}
                <Info t={t} label={t('library.linked')} text={t('library.linkedNote')} />
              </>
            )}
          </p>
          {folders.length > 1 && (
            <select className="sinp" aria-label={t('library.folder')} value={folder} onChange={(e) => setPicked(e.target.value)}>
              <option value="">{t('library.allFolders')}</option>
              {folders.map((p) => (
                <option key={p} value={p}>
                  {shortFolder(p)}
                </option>
              ))}
            </select>
          )}
        </div>
      )}
      <ErrorLine error={unread} t={t} />
      {data && (
        <div className="scard">
          {shown.map((s) => {
            const from = (
              <span className="mono lib-from" title={s.source}>
                {place(s)}
              </span>
            );
            const told = s.description !== undefined;
            return (
              <Row
                key={s.name}
                label={s.name}
                desc={told ? <span title={s.description}>{s.description || t('library.noDescription')}</span> : from}
                control={
                  <>
                    {told && from}
                    {!s.full && <span className="lib-linked">{t('library.linked')}</span>}
                  </>
                }
              />
            );
          })}
          {!shown.length && (
            <p className="empty" role={searching ? 'status' : undefined}>
              {t(searching ? 'extTabs.noMatch' : 'library.none')}
            </p>
          )}
          {hits.length > SHOWN && !searching && (
            <div className="srow">
              <button type="button" className="btn" aria-expanded={all} onClick={() => setAll(!all)}>
                {all ? t('library.showFewer') : t('library.showAll', { count: hits.length })}
              </button>
            </div>
          )}
        </div>
      )}
      {!!data?.roots.length && (
        <details className="hk-adv lib-roots">
          <summary>
            <Icon name="chevron-right" size={12} />
            {t('library.roots')} ({data.roots.length})
          </summary>
          {data.roots.map((p) => (
            <div key={p} className="mono" title={p} data-menu="path" data-menu-arg={p}>
              {shortFolder(p)}
            </div>
          ))}
        </details>
      )}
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
