// Settings > Extensions, in the agents group. Four tabs:
// (1) Skills, (3) Hooks and (4) Agent plugins: the custom folders under $NUNCHIRO_HOME/extensions/ by what they hold, each
//     a switch stored in the core `features` key `extensions.enabled`; the core turns the list into the next launch's flags.
// (2) MCP servers: the agents' own servers, read-only (the core sends env names, never values), plus Nunchiro's own servers
//     (extensions/mcp.json, sealed on add; only sealed ones reach a session). All three ops are owner-only in the core.
// docs/design/providers-391/final.html scene b: "Nunchiro 기본" gathers what Nunchiro puts into new
// sessions: the hook switch (was Advanced, on the Hooks tab), and the shipped and orchestration skills (Skills tab).
// The user widgets are on Settings > Layout (LayoutPage.tsx).
// Lift: Orca McpConfigSection.tsx (read-only list shape, its write path dropped) and PluginDevelopmentSection.tsx (a
// custom folder row), MIT License, Copyright (c) 2026 Lovecast Inc. Only the row shapes were taken; no code fit as-is.
import { AddedSkills, AddFolder, finder, SkillLibrary, useLibrary } from '../features/SkillLibrary';
import { PLAIN } from '../plainText';
import { Fragment, useEffect, useRef, useState, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { baseName, reveal } from '../files/open';
import type { Key, T } from '../i18n';
import { registerSettingsPage, type PageContext } from './registry';
import { Reset, Row, Sec, SecReset, Switch, tilde, Why, WhyFix } from '../settings/shell/Row';
import { useScope } from '../settings/shell/scope';
import { Info } from '../settings/shell/Info';
import { PageSummary } from '../settings/shell/PageActions';
import { Icon } from '../icons/Icon';
import { ErrorLines, rawError, tipError } from '../errors';
import { escaped, hasControl, joinWords, splitWords } from '../settings/agents/words';
import { useCoreFeature, type Undo } from '../settings/useFeatureSetting';
import { HookLines, ItemFiles, NewSkill, useDraft, type HookLine } from './extension-files';
import { flushSync } from 'react-dom';
import { askNew } from '../NewSession';
import { restartStart } from '../PermissionNeeded';
import { restartKeeping } from './restart-keeping';
import { sessionName } from '../sessionNames';
import { pastedServer } from './pasted-server';
import { status, type Session } from '../types';
import { TurnOnSheet } from './TurnOnSheet';
import { RolesView } from './RoleSkills';
import { ExtTabs, PANEL, ReachDots, type ExtTab, type Reach } from './extension-tabs';
import { once } from '../once';
import { Item, Pop } from '../hands/macapps/parts';
import './extensions.css';

/** Mirrors core `extensions::Item`. */
export interface ExtItem {
  id: string;
  name: string;
  kind: 'skill' | 'hook' | 'plugin';
  source: 'default' | 'custom';
  /** Ticket 452: what the item holds; the core leaves out what is empty. */
  description?: string;
  skills?: string[];
  hooks?: string[];
  files?: number;
  /** Ticket 455: each command a hook item runs, and on which event. */
  hook_lines?: HookLine[];
  /** What `hook_lines` leaves out: the full number of commands (absent: not read, or an older core), how many are cut, how
   *  many hooks are of another kind, and whether other parts of the item can run commands. */
  hook_total?: number;
  hook_cut?: number;
  hook_other?: number;
  hook_more?: boolean;
}
/** What the question before "on" shows of an item. */
const inQuestion = ({ description, skills, hooks, files, ...item }: ExtItem) => JSON.stringify(item);
/** Mirrors core `extensions::McpServer`: `env` holds names only. */
export interface McpServer {
  agent: 'claude' | 'codex' | 'nunchiro';
  name: string;
  command: string[];
  env: string[];
  /** An own server written or edited outside Nunchiro: no session gets it until removed or added again. */
  changed?: boolean;
  /** An own server for one project folder: only that project's sessions get it. Absent: every project. */
  project?: string;
  /** An own server restricted to Home seats: project seats never mount it. Absent: false. */
  home_only?: boolean;
}
const HOME_ONLY_SCOPE = '__home_only__';
export interface ExtList {
  dir: string;
  items: ExtItem[];
  mcp: McpServer[];
  /** Agent configs past the core's read cap: named with their size instead of reading as "no servers". */
  mcp_too_large?: { file: string; bytes: number }[];
  own: McpServer[];
  /** Ticket 455: Nunchiro's own hooks, exactly as a launch passes them. */
  hooks?: HookLine[];
}
/** The read of this Mac's extensions (Settings and the Inspector's Skills, Plugins and MCP). */
export const EXTENSIONS_LIST = { op: 'extensions_list' } as const;

const ENABLED = 'extensions.enabled';
/** The shipped skill is on until switched off; a custom folder is off until switched on (threat: same-user drop). */
const DEFAULT_ON = ['nunchiro'];

/** What the two core-stored switches read and write (`quit_settings`); the hook one is stored inverted. */
type Base = { disable_hook_injection: boolean; orchestration: { enabled: boolean }; orchestration_override: string };
type BasePatch = { disable_hook_injection?: boolean; orchestration?: { enabled?: boolean; create_override?: boolean } };
const message = (e: unknown) => rawError(e);


/** The `open` value while Nunchiro's own hooks are shown (no item has this id: a custom id starts with `custom:`). */
const HOOKS = 'nunchiro-hooks';
/** The search under the tabs; a tab without one has few rows. */
const SEARCH: Partial<Record<ExtTab, Key>> = { skills: 'extTabs.searchSkills', mcp: 'extTabs.searchServers', hooks: 'extTabs.searchHooks' };
type Find = ReturnType<typeof finder>;
/** The tab each kind of custom folder is listed on, and the lines that tab shows around them. */
const MINE: Record<ExtItem['kind'], { tab: ExtTab; lede: Key; empty: Key }> = {
  skill: { tab: 'skills', lede: 'extTabs.skillsLede', empty: 'extTabs.skillsEmpty' },
  hook: { tab: 'hooks', lede: 'extTabs.hooksLede', empty: 'extTabs.hooksEmpty' },
  plugin: { tab: 'plugins', lede: 'extTabs.pluginsLede', empty: 'extTabs.pluginsEmpty' },
};
/** A Settings search hit or deep link names a field; the page opens on the tab that holds it. */
const TAB_OF: Record<string, ExtTab> = { hooks: 'hooks', orchEnabled: 'skills', extSkills: 'skills', extMcp: 'mcp' };
/** Custom folders are `--plugin-dir` flags, which only Claude takes. */
const CLAUDE_ONLY: Reach = { claude: 'yes' };
/** Nunchiro's own MCP servers go to Claude as `--mcp-config` and to Codex as `-c mcp_servers.*`. */
const OWN_MCP: Reach = { claude: 'yes', codex: 'yes' };
/** Codex gets Nunchiro's hooks only when its folders hold none of their own, and a short instruction for orchestration. */
const CODEX_PART: Reach = { claude: 'yes', codex: 'part' };
/** Beside the name of a row that comes with Nunchiro. */
const builtIn = (t: T) => <span className="ext-built">· {t('extView.shipped')}</span>;
/** Ticket 452: what an item holds, in one line: its skills, the events its hooks run on, how many files. */
const holds = (t: T, i: ExtItem) =>
  [i.skills?.length && t('extView.skills', { names: i.skills.join(', ') }), i.hooks?.length && t('extView.hooks', { names: i.hooks.join(', ') }), i.files !== undefined && t('extView.fileCount', { n: i.files })].filter(Boolean).join(' · ');

/** The rows whose switch waits for the core: the search does not hide them. */
function usePressed() {
  const [pressed, setPressed] = useState<string[]>([]);
  const during = async <R,>(id: string, work: Promise<R>) => {
    setPressed((p) => [...p, id]);
    try {
      return await work;
    } finally {
      setPressed((p) => p.filter((_, i) => i !== p.indexOf(id))); // one entry: the same switch can be pressed again
    }
  };
  return [pressed, during] as const;
}

/** Nunchiro 기본: Settings > 스킬·훅 draws it `full`, as the section "In Nunchiro" (with the examples fold, 내 재정의 사본 and the
 *  user's own rows, `mine`); onboarding step 6 draws the three switches only (NunchiroSwitches). `skills` is the caller's `extensions.enabled` pair, so the page's custom rows
 *  never write back a stale copy of it. Each switch shows at once and rolls back with the error line when the core refuses. */
function NunchiroBase({ core, t, full, tab, skills, shipped, view, panel, hookView, hookPanel, more, onKnown, lede, mine, find = finder(''), found, clearSearch }: { core: CoreClient; t: T; full?: boolean; tab?: ExtTab; skills: ReturnType<typeof useCoreFeature<string[]>>; shipped?: ExtItem; view?: ReactNode; panel?: ReactNode; hookView?: ReactNode; hookPanel?: ReactNode; more?: { on: number; all: number; mcp: number }; onKnown?: (known: boolean) => void; lede?: ReactNode; mine?: ReactNode; find?: Find; found?: boolean; clearSearch?: () => void }) {
  const { isRemote, machineReadOnly } = useScope();
  const [values, setValues] = useState<Base | null>(null);
  const [error, setError] = useState('');
  const [orchOpen, setOrchOpen] = useState(false);
  const [pressed, during] = usePressed();
  const [enabled, setEnabled, skillsError, skillsRetry, skillsRead, changeEnabled] = skills;
  const settings = async (patch?: BasePatch) => ((await core.request({ op: 'quit_settings', ...(patch && { patch }) })) as { settings: Base }).settings;
  // A save whose answer never came may be stored or not. When the read after it fails as well, nobody knows: then no
  // switch is shown, only the error with Try again. `why`: the refusal that this read follows; it stays on the page.
  // `saved`: it follows a save that worked, so when it fails the page stays as it is.
  const load = (why = '', saved = false) => {
    settings().then((r) => (setValues(r), setError(why)), (e) => void (saved || (setValues(null), setError(why || message(e)))));
  };
  const known = values !== null && skillsRead;
  useEffect(() => onKnown?.(known), [known]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => load(), [core]); // eslint-disable-line react-hooks/exhaustive-deps
  const show = (p: BasePatch) => setValues((v) => v && ({ ...v, ...p } as Base));
  const apply = async (p: BasePatch) => {
    setError('');
    const stored = values;
    show(p);
    try {
      setValues(await settings(p));
      return true;
    } catch (e) {
      setValues(stored);
      load(message(e));
      return false;
    }
  };
  const openOverride = async () => {
    setError('');
    try {
      const dir = (await settings({ orchestration: { create_override: true } })).orchestration_override;
      await reveal(dir.slice(0, dir.lastIndexOf('/')), baseName(dir));
    } catch (e) {
      setError(message(e));
    }
  };
  // Walk 9: the shipped item's name and description (extensions.rs DEFAULT_ID, plugin.json) are English data; the row
  // shows them in the window's language.
  const skill = t('settings.extensions.skillName');
  // Ticket 455: all three on is the recommended setting. A row that is off says so and has the kit's reset; the card
  // puts all three back at once.
  const skillOn = enabled.includes('nunchiro');
  const setSkill = (on: boolean) => void during('skill', setEnabled(on ? [...new Set([...enabled, 'nunchiro'])] : enabled.filter((x) => x !== 'nunchiro')));
  const setHooks = (on: boolean) => void during('hooks', apply({ disable_hook_injection: !on }));
  const setOrch = (on: boolean) => void during('orch', apply({ orchestration: { enabled: on } }));
  const off = (isOff: boolean) => (full && isOff ? <span className="chip warn tag">{t('extView.recommendedOn')}</span> : undefined);
  const back = (label: string, isOff: boolean, run: () => void) => (full ? <Reset t={t} label={label} show={isOff} run={run} /> : undefined);
  // The page shows one tab's rows (onboarding, with no `tab`, all three); reset acts on the shown ones only, so it never
  // changes a switch the user does not see.
  const hooksHere = !tab || tab === 'hooks';
  const skillsHere = !tab || tab === 'skills';
  // The search hides a row that has none of its words, but never an open one or one whose switch waits for the core.
  const hooksHit = !!hookPanel || pressed.includes('hooks') || find(t('settings.row.hooks'), t('settings.row.hooksDesc'), t('extView.shipped'));
  const skillHit = !!panel || pressed.includes('skill') || find(skill, t('settings.extensions.skillAbout'), t('extView.shipped'), shipped && holds(t, shipped));
  const orchHit = orchOpen || pressed.includes('orch') || find(t('field.orchEnabled'), t('orch.enabledHint'), t('extView.shipped'));
  const nothing = (hooksHere || skillsHere) && !found && !(hooksHere && hooksHit) && !(skillsHere && (skillHit || orchHit));
  const away = (here: boolean) => (here ? '' : 'ext-off');
  const anyOff = !!values && ((hooksHere && values.disable_hook_injection) || (skillsHere && (!skillOn || !values.orchestration.enabled)));
  const allOn = async (): Promise<Undo | null> => {
    // Only what is off, so that the Undo changes nothing else.
    const hooks = hooksHere && !!values?.disable_hook_injection;
    const orch = skillsHere && !values?.orchestration.enabled;
    const to = (on: boolean): BasePatch => ({ ...(hooks ? { disable_hook_injection: !on } : {}), ...(orch ? { orchestration: { enabled: on } } : {}) });
    if (!skillsHere || skillOn) return (await apply(to(true))) ? () => settings(to(false)).then(setValues, (e) => (load(), Promise.reject(e))) : null;
    // The skill is part of a list that another window may have changed. The switches go in the same save: refused, nothing
    // is reset.
    const back = await changeEnabled([...new Set([...enabled, 'nunchiro'])], to(true), to(false));
    if (!back) return (load(), null);
    show(to(true)); // one save: what holds for the list holds for the switches
    load('', true); // another window may have changed a switch that this save left out
    return () => back().then(() => (show(to(false)), load('', true)), (e) => (load(), Promise.reject(e)));
  };
  return (
    <Sec
      id={full ? (tab === 'hooks' ? 'h-ext-hooks' : 'h-ext-skills') : undefined}
      title={full ? t('extTabs.inNunchiro') : undefined}
      lede={lede}
      label={full ? undefined : t('settings.extensions.base')}
      className={`ext-base${hooksHere || skillsHere ? '' : ' ext-off'}`}
      action={
        full && (
          <>
            {known && !isRemote && !machineReadOnly && !clearSearch && <SecReset t={t} section={t('settings.extensions.base')} show={anyOff} run={allOn} />}
            {/* It would also change switches that the search hides. */}
            {known && !isRemote && !machineReadOnly && clearSearch && anyOff && (
              <>
                <Why id="why-ext-reset" reason={<WhyFix label={t('settingsA.clear')} run={clearSearch} />} />
                <button type="button" className="btn" disabled aria-label={t('settings.kit.resetSec', { section: t('settings.extensions.base') })} aria-describedby="why-ext-reset">
                  {t('settings.kit.toDefaults')}
                </button>
              </>
            )}
          </>
        )
      }
    >
      {/* Ticket 1043: the page's summary counts every switch it shows: these three and the custom rows (`more`). */}
      {full && <PageSummary parts={values && more ? [[t('summary.itemsOn'), t('summary.of', { n: Number(!values.disable_hook_injection) + Number(skillOn) + Number(values.orchestration.enabled) + more.on, all: 3 + more.all })], [t('summary.mcp'), more.mcp]] : []} />}
      <ErrorLines t={t} all={[[error, values === null ? () => (load(), skillsRetry?.()) : undefined], [full ? '' : skillsError, skillsRetry]]} />
      {values === null ? (
        !error && (
          <p className="lede srow" role="status">
            {t('orch.reading')}
          </p>
        )
      ) : (
        <Row
          className={away(hooksHere && hooksHit)}
          label={t('settings.row.hooks')}
          setting="ext:nunchiro-hooks"
          chip={
            full && (
              <>
                {builtIn(t)}
                {off(values.disable_hook_injection)}
              </>
            )
          }
          reset={!machineReadOnly && back(t('settings.row.hooks'), values.disable_hook_injection, () => setHooks(true))}
          desc={full ? `${t('settings.row.hooksDesc')} ${t('extView.hooksCodex')}` : t('settings.row.hooksDesc')}
          control={
            <>
              {full && <ReachDots t={t} reach={CODEX_PART} />}
              {hookView}
              <Switch setting="hooks" label={t('settings.row.hooks')} checked={!values.disable_hook_injection} disabled={machineReadOnly} onChange={setHooks} />
            </>
          }
        />
      )}
      {hooksHere && hookPanel}
      {known && (
        <Row
          className={away(skillsHere && skillHit)}
          label={skill}
          setting="ext:nunchiro"
          chip={
            full && (
              <>
                {builtIn(t)}
                {off(!skillOn)}
              </>
            )
          }
          desc={full && shipped ? `${t('settings.extensions.skillAbout')} ${t('settings.extensions.skillDesc')}` : t('settings.extensions.skillDesc')}
          extra={full && shipped && <div className="sds ext-meta">{holds(t, shipped)}</div>}
          control={
            <>
              {full && <ReachDots t={t} reach={CLAUDE_ONLY} />}
              {view}
              <Switch label={skill} checked={skillOn} disabled={isRemote || machineReadOnly} onChange={setSkill} />
            </>
          }
          reset={!isRemote && !machineReadOnly && back(skill, !skillOn, () => setSkill(true))}
        />
      )}
      {skillsHere && panel}
      {values && (
        <Row
          top={!full}
          className={away(skillsHere && orchHit)}
          label={t('field.orchEnabled')}
          chip={
            full && (
              <>
                {builtIn(t)}
                {off(!values.orchestration.enabled)}
              </>
            )
          }
          reset={!machineReadOnly && back(t('field.orchEnabled'), !values.orchestration.enabled, () => setOrch(true))}
          desc={t('orch.enabledHint')}
          control={
            <>
              {full && <ReachDots t={t} reach={CODEX_PART} />}
              {full && (
                <button type="button" className="btn" aria-expanded={orchOpen} aria-label={`${t('extView.view')}: ${t('field.orchEnabled')}`} onClick={() => setOrchOpen(!orchOpen)}>
                  {t(orchOpen ? 'extView.close' : 'extView.view')}
                </button>
              )}
              <Switch setting="orchEnabled" label={t('field.orchEnabled')} checked={values.orchestration.enabled} disabled={machineReadOnly} onChange={setOrch} />
            </>
          }
        />
      )}
      {known && !full && (
        // Onboarding: the step is done once shown, so it names what is on (ticket 582 follow-up, F1).
        <p className="ob-why" role="status">
          {t('onboarding.skills.done', {
            hooks: t(values.disable_hook_injection ? 'onboarding.state.off' : 'onboarding.state.on'),
            n: enabled.filter((id) => id !== 'nunchiro').length + (skillOn ? 1 : 0) + (values.orchestration.enabled ? 1 : 0),
          })}
        </p>
      )}
      {/* Owner 2026-11-16: the same shape as the two rows above (View beside the switch); the examples and the override copy open under it. */}
      {values && full && skillsHere && orchOpen && (
        <div className="exth" role="group" aria-label={`${t('extView.view')}: ${t('field.orchEnabled')}`}>
          <div className="sds">
            <b>{t('orch.howTo')}</b>
          </div>
          <div className="sds">{t('orch.example1')}</div>
          <div className="sds">{t('orch.example2')}</div>
          <div className="sds">{t('orch.example3')}</div>
          <Row
            sub
            label={t('orch.override')}
            desc={t('orch.overrideHint')}
            control={
              <button type="button" className="btn" aria-label={t('orch.overrideOpen')} onClick={() => void openOverride()}>
                {t('settings.row.open')}
              </button>
            }
          />
        </div>
      )}
      {full && nothing && <NoMatch t={t} />}
      {mine}
    </Sec>
  );
}

const NoMatch = ({ t }: { t: T }) => (
  <p className="empty" role="status">
    {t('extTabs.noMatch')}
  </p>
);

/** Onboarding step 6: the card's three switches, on the same stored values as the page. */
export function NunchiroSwitches({ core, t }: { core: CoreClient; t: T }) {
  return <NunchiroBase core={core} t={t} skills={useCoreFeature<string[]>(ENABLED, DEFAULT_ON)} />;
}

function ExtensionsPage({ core, t, closeSettings, current, focus, projects, reveal: openPage }: PageContext) {
  const { isRemote, machine, machineReadOnly } = useScope();
  const [list, setList] = useState<ExtList | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const skills = useCoreFeature<string[]>(ENABLED, DEFAULT_ON);
  const [enabled, setEnabled, featureError, featureRetry, enabledRead] = skills;
  const [name, setName] = useState('');
  const [named, setNamed] = useState(false); // a name typed by hand is kept when the command changes
  const commandField = useRef<HTMLInputElement>(null); // ticket 550: "Add a server" beside the search puts the cursor here
  const [command, setCommand] = useState('');
  // The server just added or removed, for the restart line; `removed` keeps what it was scoped to.
  const [change, setChange] = useState<{ name: string; removed?: McpServer } | null>(null);
  const [only, setOnly] = useState(''); // the project folder a new server is for; '' is every project
  // A project by its folder name; by its path when two projects share that name.
  const projectName = (p: string) => (projects.filter((q) => baseName(q) === baseName(p)).length === 1 ? baseName(p) : tilde(p));
  const asked = focus ? TAB_OF[focus.key] : undefined;
  const [tab, setTab] = useState<ExtTab>(asked ?? 'skills');
  const [byRole, setByRole] = useState(false); // the Skills tab shows the roles instead of all skills
  const roles = byRole && tab === 'skills';
  const [queries, setQueries] = useState<Partial<Record<ExtTab, string>>>({}); // each tab keeps its own words
  const searchField = useRef<HTMLInputElement>(null);
  const query = queries[tab] ?? '';
  const find = finder(query);
  const searchLabel = roles ? undefined : SEARCH[tab];
  const lib = useLibrary(core, current?.project || projects[0]);
  const [baseShown, setBaseShown] = useState(false); // Nunchiro's own three rows are drawn
  // Set while rendering, not in an effect: Settings focuses the field right after this render, and a hidden one cannot
  // take the focus.
  const [seenFocus, setSeenFocus] = useState(focus?.n);
  if (focus && focus.n !== seenFocus) {
    setSeenFocus(focus.n);
    setQueries({}); // the words may hide the field
    if (asked) (setTab(asked), setByRole(false));
  }
  // Ticket 452: the item whose files are shown (one at a time), and which form that adds one is open.
  const [open, setOpen] = useState<string | null>(null);
  const [adding, setAdding] = useState<'skill' | 'hook' | 'folder' | false>(false);
  const drafts = { skill: useDraft(), hook: useDraft() };
  const addingNow = useRef(adding);
  addingNow.current = adding;
  const bar = useRef<HTMLDivElement>(null);
  /** The form goes away with the focus in it: back to the button that opened it. */
  const stopAdding = () => (flushSync(() => setAdding(false)), bar.current?.querySelector<HTMLElement>('.btn.p')?.focus());
  // Ticket 991 C11: the custom item whose Remove asks first.
  const [removing, setRemoving] = useState<string | null>(null);
  // Ticket 456: the item whose On asks first (it can run commands), as `nunchiro extensions on` does.
  const [asking, setAsking] = useState<ExtItem | null>(null);

  /** The new list, or null with the error on the page. */
  const act = async (request: { op: string; [k: string]: unknown }) => {
    setBusy(true);
    setError('');
    try {
      const read = (await core.request(request)) as ExtList;
      setList(read);
      return read;
    } catch (e) {
      setError(rawError(e));
      return null;
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => void act(EXTENSIONS_LIST), [core]); // eslint-disable-line react-hooks/exhaustive-deps

  // The files of an item can change at any time: the question opens on a list read just then, and its answer reads again.
  const [pressed, during] = usePressed();
  const press = useRef(0); // the last press that turns an item on, or Cancel: the read of an older one opens nothing
  const toggle = async (i: ExtItem, on: boolean) => {
    if (!on) return void (await setEnabled(enabled.filter((x) => x !== i.id)));
    const mine = ++press.current;
    const read = await act(EXTENSIONS_LIST);
    if (read && press.current === mine) setAsking(read.items.find((x) => x.id === i.id) ?? null);
  };
  const askingNow = useRef(asking);
  askingNow.current = asking;
  const confirmOn = async (was: ExtItem) => {
    const mine = ++press.current; // the last press on Turn on counts, and Cancel ends it
    const read = await act(EXTENSIONS_LIST);
    if (!read || press.current !== mine || askingNow.current !== was) return;
    const now = read.items.find((x) => x.id === was.id);
    if (!now || inQuestion(now) !== inQuestion(was)) {
      flushSync(() => setAsking(null)); // the old question gives the focus back before the new one takes it
      return setAsking(now ?? null);
    }
    // The core takes the new id only with `extensions_confirmed` naming it (sessions.rs quit_settings).
    if (await setEnabled([...new Set([...enabled, was.id])], { extensions_confirmed: [was.id] }) && askingNow.current === was) setAsking(null); // a newer question stays
  };
  const custom = (list?.items ?? []).filter((i) => i.source === 'custom');
  const reload = () => void act(EXTENSIONS_LIST);
  const own = (kind: ExtItem['kind']) => custom.filter((i) => i.kind === kind).length;
  // The rows that each tab shows, with Nunchiro's own: two skills and one hook. No number while a part is not read.
  const counts = list
    ? {
        skills: baseShown && lib.data && !lib.unread ? 2 + own('skill') + lib.added.length + lib.found.length : undefined,
        mcp: list.mcp.length + list.own.length,
        hooks: baseShown ? 1 + own('hook') : undefined,
        plugins: own('plugin'),
      }
    : {};
  // Off first, so a later item of the same name does not start on; then the folder moves aside (the core keeps the files).
  const remove = async (id: string) => {
    if (enabled.includes(id) && !(await setEnabled(enabled.filter((x) => x !== id)))) return;
    if (await act({ op: 'extensions_item_remove', id })) (setRemoving(null), open === id && setOpen(null));
  };
  const canEdit = (i: ExtItem) => i.source === 'custom' && !isRemote;
  const viewButton = (i: ExtItem, name: string) => (
    <button type="button" className="btn" aria-expanded={open === i.id} aria-label={t(canEdit(i) ? 'extView.editOf' : 'extView.viewOf', { name })} onClick={() => setOpen(open === i.id ? null : i.id)}>
      {t(open === i.id ? 'extView.close' : canEdit(i) ? 'extView.edit' : 'extView.view')}
    </button>
  );
  const files = (i: ExtItem, name: string) => open === i.id && <ItemFiles core={core} t={t} id={i.id} name={name} onSaved={reload} hooks={i.hook_lines} readOnly={isRemote} />;
  // Another tab's rows are hidden as a whole, so the words of the shown tab decide for every row.
  const itemHit = (i: ExtItem) => open === i.id || removing === i.id || asking?.id === i.id || pressed.includes(i.id) || find(i.name, i.description, holds(t, i), ...(i.hook_lines ?? []).map((h) => h.command));
  const serverHit = (s: McpServer) => (s.name === change?.name && !change.removed && s.agent === 'nunchiro') || find(s.name, s.agent, joinWords(s.command), s.project && projectName(s.project));
  const itemRow = (i: ExtItem) => (
    <Fragment key={i.id}>
      <Row
        className={itemHit(i) ? undefined : 'ext-off'}
        setting={`ext:${i.id}`}
        label={<span className="mono">{i.name}</span>}
        desc={i.description || t('extView.noDescription')}
        extra={<div className="sds ext-meta">{holds(t, i)}</div>}
        control={
          <>
            <ReachDots t={t} reach={CLAUDE_ONLY} />
            {viewButton(i, i.name)}
            {i.source === 'custom' && !isRemote && (
              <button type="button" className="btn" disabled={busy} aria-label={t('extView.removeOf', { name: i.name })} onClick={() => setRemoving(i.id)}>
                {t('extView.remove')}
              </button>
            )}
            <Switch label={i.name} checked={enabled.includes(i.id)} disabled={isRemote || machineReadOnly} onChange={(on) => void during(i.id, toggle(i, on))} />
          </>
        }
      />
      {removing === i.id && (
        <div className="ext-remove" role="group" aria-label={t('extView.removeOf', { name: i.name })}>
          <p className="sds">{t('extView.removeAsk', { name: i.name, folder: `${list?.dir ?? 'extensions'}/.removed` })}</p>
          <button type="button" className="btn danger" disabled={busy} onClick={once(() => void during(i.id, remove(i.id)))}>
            {t('extView.remove')}
          </button>{' '}
          <button type="button" className="btn" autoFocus onClick={() => setRemoving(null)}>
            {t('extView.cancel')}
          </button>
        </div>
      )}
      {files(i, i.name)}
    </Fragment>
  );
  const shipped = (list?.items ?? []).find((i) => i.source === 'default');
  const showFolder = () => {
    if (isRemote) return;
    const dir = list?.dir;
    if (dir) void reveal(dir.slice(0, dir.lastIndexOf('/')), baseName(dir)).catch((e) => setError(message(e)));
  };
  const removeServer = (s: McpServer) => void act({ op: 'extensions_mcp_remove', name: s.name }).then((ok) => ok && setChange({ name: s.name, removed: s }));
  const server = (s: McpServer, remove?: boolean) => (
    <Row
      key={`${s.agent}:${s.name}`}
      className={serverHit(s) ? undefined : 'ext-off'}
      label={<span className="mono">{s.name}</span>}
      desc={
        <>
          <span className="mono">{`${s.agent}: ${tilde(escaped(joinWords(s.command)))}`}</span>
          {s.env.length > 0 && <span> · {t('settings.extensions.envHidden', { names: s.env.join(', ') })}</span>}
          {s.home_only && <span> · {t('settings.extensions.mcpHomeOnly')}</span>}
          {s.project && <span> · {t('settings.extensions.mcpOnly', { project: projectName(s.project) })}</span>}
          {s.changed && <span> · {t('settings.extensions.changedOutside')}</span>}
        </>
      }
      control={
        <>
          <ReachDots t={t} reach={s.agent !== 'nunchiro' ? { [s.agent]: 'yes' } : s.changed ? {} : OWN_MCP} />
          {remove && !isRemote && (
            <button className="btn" disabled={busy} onClick={() => removeServer(s)}>
              {t('settings.extensions.mcpRemove', { name: s.name })}
            </button>
          )}
        </>
      }
    />
  );
  // The sheet's own reading of a command line: quotes group words, and the core gets an argument list, never a shell line.
  const words = splitWords(command);
  const pasted = words?.length ? pastedServer(words) : null;
  const argv = pasted ? pasted.command : words;
  const typeCommand = (v: string) => {
    setCommand(v);
    const w = splitWords(v);
    if (!named) setName(w?.length ? pastedServer(w).name : '');
  };
  // With no server of your own yet, the MCP tab opens on its one field. By pointer only: arrow keys
  // walking the tabs keep the focus on the tab.
  const pick = (to: ExtTab, byPointer: boolean) => {
    flushSync(() => setTab(to));
    if (to === 'mcp' && byPointer && list?.own.length === 0) commandField.current?.focus({ preventScroll: true });
  };
  // Owner 11-25 Q3: the open agent session restarts with the server; Restart session resumes its conversation.
  // Only the agents own MCP servers reach (OWN_MCP): a restart does nothing for any other seat.
  const live = current && (current.kind === 'claude' || current.kind === 'codex') && current.state === 'running' && !current.side_chat ? current : null;
  // Restart waits until the session is idle: not working, not waiting on a question, not stale. Only a conversation id
  // says it resumes.
  const notIdle = !!live && status(live) !== 'idle';
  const resumes = !!live && !!restartStart(live).resume;
  const restartWith = async (s: Session) => {
    setError('');
    try {
      await restartKeeping(core, s, () => flushSync(closeSettings));
    } catch (e) {
      setError(message(e));
    }
  };
  const commandProblem = argv === null ? t('agents.sheet.unclosed') : argv.some(hasControl) ? t('agents.sheet.control') : pasted?.refused ? t(pasted.refused === 'agent' ? 'firstUse.mcp.agentLine' : 'firstUse.mcp.remote') : '';
  // Ticket 378: Add stays pressable; pressed with an empty box, that box turns red and one line says what is missing.
  const [tried, setTried] = useState(false);
  const noName = tried && !name.trim();
  const noCommand = tried && !argv?.length;
  const mcpProblem = commandProblem || (noName || noCommand ? t('settings.extensions.mcpNeed') : '');

  // A scoped server reaches only matching sessions: Restart only when the open session matches its scope.
  const changed = change && (change.removed ?? list?.own.find((s) => s.name === change.name));
  const forProject = changed?.project;
  const forHomeOnly = !!changed?.home_only;
  const restartable = live && (forHomeOnly ? Boolean(live.home_lock) : !live.home_lock && (!forProject || live.project === forProject));
  const newProject = forHomeOnly ? (live?.home_lock ? live.project : undefined) : (forProject ?? live?.project);
  // Under the server just added, before the empty field; a removed one says so on top.
  const changeLine = change && (
    <div className="srow ext-added">
      {restartable && !notIdle && resumes && <b className="ext-restart">{t('extTabs.restartKeep')}</b>}
      <p className="ok-line" role="status">
        {change.removed
          ? t('extTabs.removed', { name: change.name })
          : forHomeOnly
            ? t('settings.extensions.mcpAddedHomeOnly', { name: change.name })
            : forProject
              ? t('settings.extensions.mcpAddedFor', { name: change.name, project: projectName(forProject) })
              : t('firstUse.mcp.added', { name: change.name })}
      </p>
      <div className="ob-acts">
        {restartable && (
          <button type="button" className="btn p" data-go="restart" disabled={notIdle} aria-describedby={notIdle ? 'why-restart' : undefined} onClick={() => void restartWith(live)}>
            {t(change.removed ? 'extTabs.restartWithout' : 'firstUse.mcp.restart', { name: sessionName(live) })}
          </button>
        )}
        {restartable && notIdle && <Why id="why-restart" reason={t('firstUse.mcp.working', { name: sessionName(live) })} />}
        {restartable && !notIdle && resumes && <span className="ext-keeps">{t('firstUse.mcp.keeps')}</span>}
        <button type="button" className={restartable ? 'btn' : 'btn p'} data-go="new" onClick={() => (flushSync(closeSettings), askNew(newProject))}>
          {t('firstUse.mcp.new')}
        </button>
      </div>
    </div>
  );

  /** What a tab says about its custom folders. */
  // codex_flags (extensions.rs) passes own MCP servers only; custom folders reach Claude alone.
  const lede = (kind: ExtItem['kind']) =>
    kind === 'plugin' ? (
      `${t(MINE.plugin.lede)} ${t('extView.claudeOnlyPlugins')}`
    ) : (
      <>
        {t(kind === 'hook' ? 'extTabs.hooksWhat' : 'extTabs.baseLede')} <Info t={t} label={t(kind === 'hook' ? 'extTabs.hooks' : 'extTabs.skills')} text={`${t(MINE[kind].lede)} ${t('extView.claudeOnly')}`} />
      </>
    );
  /** One kind of custom folder, as rows of the card of its tab. */
  const mine = (kind: ExtItem['kind']) => {
    const { tab: on, empty } = MINE[kind];
    const items = custom.filter((i) => i.kind === kind);
    const making = adding === kind;
    const copying = kind === 'skill' && adding === 'folder';
    return (
      <div className={`ext-mine${tab === on ? '' : ' ext-off'}`}>
        {making && (
          <NewSkill<ExtList>
            key={kind}
            core={core}
            t={t}
            hook={kind === 'hook'}
            draft={drafts[kind]}
            onCancel={stopAdding}
            onMade={(made, id, own) => {
              setList(made);
              // An id left on by a folder deleted earlier must not turn the new skill on.
              if (enabled.includes(id)) void setEnabled(enabled.filter((x) => x !== id));
              if (!own || addingNow.current !== kind) return; // another form is open now, or none
              setAdding(false);
              setOpen(id); // straight into the new skill's text
            }}
          />
        )}
        {copying && <AddFolder t={t} lib={lib} onDone={() => addingNow.current === 'folder' && stopAdding()} />}
        {items.map(itemRow)}
        {!items.length && !making && !copying && !(kind === 'skill' && lib.added.length) && (
          <div className="empty ext-empty">
            <p>{t(empty)}</p>
          </div>
        )}
        {list && (
          <Row
            label={t('extView.folder')}
            desc={
              <code className="mono ext-dir" title={list.dir}>
                <bdi>{list.dir}</bdi>
              </code>
            }
            control={
              <button type="button" className="btn" disabled={isRemote} aria-label={t('extView.showFolder')} onClick={showFolder}>
                {t('extView.show')}
              </button>
            }
          />
        )}
        {kind === 'skill' && <AddedSkills t={t} lib={lib} find={find} />}
      </div>
    );
  };
  const addMenu = (
    <Pop
      className="btn p withicon"
      label={t('extView.addSkill')}
      end
      disabled={isRemote}
      trigger={
        <>
          <Icon name="plus" size={14} />
          {t('extView.addSkill')}
          <Icon name="chevron-down" size={12} />
        </>
      }
    >
      {(close) => (
        <>
          <Item icon={<Icon name="plus" size={12} />} label={t('extView.newSkill')} run={() => (close(), setAdding('skill'))} />
          <Item icon={<Icon name="file-directory" size={12} />} label={t('library.addFolder')} run={() => (close(), setAdding('folder'))} />
        </>
      )}
    </Pop>
  );

  return (
    <div className="ssec-group ext-page">
      <ErrorLines t={t} all={roles ? [] : [[error], [featureError, featureRetry]]} />
      <ExtTabs t={t} tab={tab} counts={counts} onPick={pick} />
      {(tab === 'skills' || searchLabel) && (
        <div className="ext-bar" ref={bar}>
          {tab === 'skills' && (
            <div className="rs-view" role="group" aria-label={t('roleSkills.view')}>
              {[false, true].map((on) => (
                <button key={String(on)} type="button" aria-pressed={byRole === on} onClick={() => setByRole(on)}>
                  {t(on ? 'roleSkills.roles' : 'roleSkills.all')}
                </button>
              ))}
            </div>
          )}
          {searchLabel && <input {...PLAIN} ref={searchField} type="search" className="sinp" aria-label={t(searchLabel)} placeholder={t(searchLabel)} value={query} onChange={(e) => setQueries({ ...queries, [tab]: e.target.value })} />}
          {tab === 'skills' && !roles && addMenu}
          {tab === 'hooks' && (
            <button type="button" className="btn p withicon" disabled={isRemote} aria-expanded={adding === 'hook'} onClick={() => !isRemote && setAdding('hook')}>
              <Icon name="plus" size={14} />
              {t('extView.newHook')}
            </button>
          )}
          {tab === 'mcp' && (
            <button type="button" className="btn p withicon" disabled={isRemote} onClick={() => commandField.current?.focus()}>
              <Icon name="plus" size={14} />
              {t('empty.addMcp')}
            </button>
          )}
        </div>
      )}
      <p className="ext-legend">{t('extTabs.legend')}</p>
      {/* Every tab stays drawn, so a typed name or an open sheet keeps its state, and a Settings search can show a match
          from any of them (extensions.css). */}
      <div className="ext-panel" role="tabpanel" id={PANEL} aria-labelledby={`ext-tab-${tab}`}>
        {/* A key for each Mac: no list, open menu or error goes from one to the next. */}
        {roles && <RolesView key={machine} core={core} t={t} mac={machine} />}
        <NunchiroBase
          core={core}
          t={t}
          full
          tab={tab}
          skills={skills}
          more={list && enabledRead ? { on: custom.filter((i) => enabled.includes(i.id)).length, all: custom.length, mcp: list.mcp.length + list.own.length } : undefined}
          onKnown={setBaseShown}
          shipped={shipped}
          view={shipped && viewButton(shipped, t('settings.extensions.skillName'))}
          panel={shipped && files(shipped, t('settings.extensions.skillName'))}
          hookView={
            !!list?.hooks?.length && (
              <button type="button" className="btn" aria-expanded={open === HOOKS} aria-label={t('extView.viewHooks')} onClick={() => setOpen(open === HOOKS ? null : HOOKS)}>
                {t(open === HOOKS ? 'extView.close' : 'extView.view')}
              </button>
            )
          }
          hookPanel={open === HOOKS && !!list?.hooks?.length && <HookLines t={t} lines={list.hooks} label={t('extView.hooksOfNunchiro')} note={t('extView.hooksNunchiroNote')} />}
          lede={lede(tab === 'hooks' ? 'hook' : 'skill')}
          mine={
            <>
              {mine('skill')}
              {mine('hook')}
            </>
          }
          find={find}
          clearSearch={query.trim() ? () => (setQueries({ ...queries, [tab]: '' }), searchField.current?.focus()) : undefined}
          found={(tab === 'skills' && lib.added.some((s) => find(s.name))) || custom.some((i) => MINE[i.kind].tab === tab && itemHit(i))}
        />
        <SkillLibrary t={t} lib={lib} find={find} searching={!!query.trim()} off={tab !== 'skills'} />
        <section className={`ssec${tab === 'plugins' ? '' : ' ext-off'}`} aria-labelledby="h-ext-plugins">
          <h2 id="h-ext-plugins">{t('settings.extensions.mine')}</h2>
          <p className="lede">{lede('plugin')}</p>
          <p className="lede">
            {t('extTabs.ownPlugins')}{' '}
            <button type="button" className="swhy-fix" onClick={() => openPage('plugins', '#h-plugins button')}>
              {t('plugins.title')}
            </button>
          </p>
          <div className="scard">{mine('plugin')}</div>
        </section>
        <section className={`ssec${tab === 'mcp' ? '' : ' ext-off'}`} aria-labelledby="h-ext-mcp">
          <h2 id="h-ext-mcp">{t('settings.extensions.mcp')}</h2>
          <p className="lede">
            {t('settings.extensions.mcpNote')} {t('extTabs.agyMcp')}
          </p>
          <div className="scard" data-mcp="agents">
            {list?.mcp.map((s) => server(s))}
            {!!list?.mcp.length && !list.mcp.some(serverHit) && <NoMatch t={t} />}
            {list?.mcp_too_large?.map((f) => (
              <p key={f.file} className="empty" role="status">
                {t('settings.extensions.mcpTooLarge', { file: f.file, mb: Math.ceil(f.bytes / 2 ** 20) })}
              </p>
            ))}
            {!list?.mcp.length && !list?.mcp_too_large?.length && (
              <p className="empty">
                {t('settings.extensions.mcpNone')}
              </p>
            )}
          </div>
          <h3>{t('settings.extensions.mcpOwn')}</h3>
          <div className="scard" data-mcp="own">
            {change?.removed && changeLine}
            {(list?.own ?? []).map((s) => (
              <Fragment key={s.name}>
                {server(s, true)}
                {s.name === change?.name && !change.removed && changeLine}
              </Fragment>
            ))}
            <form
              className="srow ext-add"
              onSubmit={(e) => {
                e.preventDefault();
                if (!name.trim() || !argv?.length || commandProblem) return setTried(true);
                const added = name.trim();
                const scope = only === HOME_ONLY_SCOPE ? { home_only: true } : only ? { project: only } : {};
                void act({ op: 'extensions_mcp_add', name: added, command: argv, ...scope }).then((ok) => ok && (setName(''), setNamed(false), setCommand(''), setOnly(''), setTried(false), setChange({ name: added })));
              }}
            >
              <div className="ext-paste">
                <input {...PLAIN} ref={commandField} aria-label={t('settings.extensions.mcpCommand')} placeholder={t('firstUse.mcp.paste')} className="mono" aria-invalid={!!commandProblem || noCommand} value={command} onChange={(e) => typeCommand(e.target.value)} />
                <button className="btn" type="submit" aria-label={t('settings.extensions.mcpAdd')} disabled={busy || isRemote || !!commandProblem} aria-busy={busy || undefined} aria-describedby={mcpProblem ? 'why-mcp' : undefined}>
                  <Icon name="plus" size={14} />
                  {t('settings.row.add')}
                </button>
              </div>
              <label className="ext-name">
                {t('firstUse.mcp.name')}
                <input {...PLAIN} className="mono" aria-label={t('settings.extensions.mcpName')} aria-invalid={noName} value={name} onChange={(e) => (setName(e.target.value), setNamed(true))} />
                <span>{t('firstUse.mcp.hint')}</span>
              </label>
              <label className="ext-name">
                {t('settings.extensions.mcpFor')}
                <select className="sinp" aria-label={t('settings.extensions.mcpForLabel')} value={only} onChange={(e) => setOnly(e.target.value)}>
                  <option value="">{t('settings.extensions.mcpAllProjects')}</option>
                  <option value={HOME_ONLY_SCOPE}>{t('settings.extensions.mcpHomeOnly')}</option>
                  {projects.map((p) => (
                    <option key={p} value={p}>
                      {projectName(p)}
                    </option>
                  ))}
                </select>
              </label>
            </form>
            {mcpProblem && (
              <p className="empty" role="alert" data-field="mcp-problem">
                <Why id="why-mcp" reason={mcpProblem} />
              </p>
            )}
            {!mcpProblem && !!pasted?.dropped.length && (
              <p className="empty" role="status" data-field="mcp-env">
                {t('firstUse.mcp.envDropped', { names: pasted.dropped.join(', ') })}
              </p>
            )}
          </div>
        </section>
      </div>
      {/* Not in a tab: after a new read the item can be of another kind. */}
      {asking && <TurnOnSheet t={t} item={asking} error={(error || featureError) && tipError(t, error || featureError)} onCancel={() => (press.current++, setAsking(null))} onConfirm={() => void during(asking.id, confirmOn(asking))} />}
    </div>
  );
}

// The id stays `extensions` (stored as a window's last page); the nav reads `settings.page.extensions` (Skill Library).
registerSettingsPage({ id: 'extensions', title: 'Skill Library', group: 'agents', order: 10, fields: [
  { key: 'extSkills', at: '[data-row="ext:nunchiro"] input[role="switch"], .ext-bar .btn.p' },
  { key: 'extMcp', at: '[data-mcp="own"] input' },
], render: (ctx) => <ExtensionsPage {...ctx} /> });
