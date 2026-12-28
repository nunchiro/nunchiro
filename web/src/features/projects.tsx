// Ticket 1040 (mockup docs/design/projects-settings-1121/index.html; research docs/research/projects-settings-1121.md):
// Settings > Projects. The list has every project the core knows, in the tree's order; a row opens that project's page,
// the one home of what is set per project (its name and icon, its new-session defaults, its worktree settings, remove).
// Adding, opening, groups and pins stay in the tree. The page shape follows T3 Code's ProjectsSettings.tsx and
// ProjectSettingsPanel.tsx (a projects page, then one project's panel) and Orca's RepositoryPane.tsx (every per-project
// value in one pane); Locate follows GitHub Desktop's missing-repository.tsx. Shape only, no code taken.
import { useCallback, useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import type { CoreClient } from '../api';
import { ErrorLine, plainError, rawError } from '../errors';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { askAddProject } from '../NewSession';
import { pickFolder } from '../pickFolder';
import { PLAIN } from '../plainText';
import { AcrossFilter, FoldersCount, ProjectMachines, useFleetHere } from './project-machines';
import { ModelDefaults } from '../settings/accounts/defaults';
import { AGENTS_OFF, MODELS_OFF, NEW_DEFAULTS, useCustomModels, type AgentCli } from '../settings/agents/newDefaults';
import { sessionsSummary } from '../settings/agents/sessionsSummary';
import { leadOf, useTeam } from '../lead/lead';
import { LeadCard } from '../lead/LeadCard';
import { CHANGED, MergeRules, PLACE_FIELD, PlaceRules } from '../lead/place';
import { setPlace, useTasks, type Place } from '../lead/tasks';
import { multiMachine } from '../machines/fleet';
import { machineCall, projectFolders } from '../machines/wire';
import { PageTabs } from '../settings/shell/PageTabs';
import { Reset, Row, Sec, Select, tilde } from '../settings/shell/Row';
import { PageSummary } from '../settings/shell/PageActions';
import { SCOPE_PROJECT, useScope, useScopeOverrides } from '../settings/shell/scope';
import { currentFeature, useCoreFeature, useFeatureSetting, useStoredFeature, writeFeature } from '../settings/useFeatureSetting';
import { copyText } from '../terminal/clipboard';
import { basename, EMPTY_TREE, projectName, removeOff, TREE_SET, type ProjectHome } from '../tree';
import { AlertSheet, askRemoveProject } from '../tree/Dialogs';
import { iconChanged, pickIcon, ProjectIcon, readIcon } from '../tree/ProjectTools';
import type { Session, TreeState } from '../types';
import { registerSettingsPage, registerSettingsSection, type PageContext } from './registry';
import { KEY as SCRIPTS, SetupScripts } from './setup-scripts';
import { KEY as FILES, SharedFiles } from './wt-files';
import { imeKey } from '../keys';
import './projects.css';

/** The core's word for a project's folder (tree.rs `FolderState`); a project the core has not answered for reads `ok`. */
type Folder = 'ok' | 'missing' | 'offline' | 'no_access';
const CLIS: [AgentCli, string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];
/** `/Volumes/<disk>/…`: the disk a folder is on, for the row that cannot show a path. */
const diskOf = (p: string) => /^\/Volumes\/([^/]+)/.exec(p)?.[1] ?? '';
/** Locate's own refusals (sessions/locate.rs ALREADY, RUNNING; tree.rs DISK_SILENT): already plain sentences, shown as the
 *  core says them (English only until ticket 1035; a line of the error catalogue needs all eight languages). */
const LOCATE_SAYS = ['That folder is already a project in Nunchiro.', "Stop this project's sessions, then try again.", "That folder's disk did not answer. Try again."];
const groupOf = (tree: TreeState, p: string) => tree.groups.find((g) => g.projects.includes(p))?.name;
/** A remote project whose name another machine also has: its row names the machine. */
const sharesName = (h: ProjectHome, homes: ProjectHome[]) => !!h.machine && homes.some((q) => q.machine !== h.machine && basename(q.project) === basename(h.project));
/** The tree's order (tree.ts `place`): the ungrouped projects, then each group; pinned ones lead their part. */
function treeOrder(projects: string[], tree: TreeState) {
  const part = (ps: string[]) => [...ps.filter((p) => tree.pins.includes(p)), ...ps.filter((p) => !tree.pins.includes(p))];
  const grouped = tree.groups.map((g) => g.projects.filter((p) => projects.includes(p)));
  const taken = new Set(grouped.flat());
  return [...part(projects.filter((p) => !taken.has(p))), ...grouped.flatMap(part)];
}

/** How often an open Projects page reads its folders again (look v33 S3-4: a folder renamed while a project's page was
 *  open kept its stale path until the list was opened again). One stat per project. */
const FOLDERS_EVERY_MS = 5000;

/** The window's copy of the tree (names and groups) and each folder's state, read when the page opens, when the
 *  window regains focus, when the project list changes and every `FOLDERS_EVERY_MS` while it shows. The folder read is
 *  single-flight: a stalled disk (the core stats each folder) holds one request, never a growing pile, and a hidden
 *  window asks nothing. */
function useProjects(core: CoreClient, paths: string) {
  const [tree, setTree] = useState<TreeState>(EMPTY_TREE);
  const [folders, setFolders] = useState<Record<string, Folder>>({});
  const asking = useRef(false);
  const readFolders = useCallback(() => {
    if (asking.current || document.hidden) return;
    asking.current = true;
    void projectFolders(core)
      .then((r) => setFolders((r as { folders: Record<string, Folder> }).folders), () => {})
      .finally(() => (asking.current = false));
  }, [core]);
  const read = useCallback(() => {
    void core.tree().then(setTree, () => {});
    readFolders();
  }, [core, readFolders]);
  useEffect(() => {
    read();
    const set = (e: Event) => setTree((e as CustomEvent<TreeState>).detail);
    window.addEventListener('focus', read);
    window.addEventListener(TREE_SET, set);
    const every = setInterval(readFolders, FOLDERS_EVERY_MS);
    return () => (clearInterval(every), window.removeEventListener('focus', read), window.removeEventListener(TREE_SET, set));
  }, [read, readFolders, paths]);
  return { tree, folders, read };
}

/** The 24 px mark: the project's image, else its first letter. */
function Mark({ core, project, name }: { core: CoreClient; project: string; name: string }) {
  return (
    <span className="pj-mark" aria-hidden>
      {[...name][0]?.toUpperCase()}
      <ProjectIcon core={core} project={project} />
    </span>
  );
}

function StateChip({ t, folder }: { t: T; folder: Folder }) {
  return folder === 'ok' ? null : <span className={`pj-chip dot ${folder === 'missing' ? 'bad' : 'warn'}`}>{t(`projectsPage.state.${folder}`)}</span>;
}

/** Frame 4: the picked folder, confirmed once. A refusal is one line here and changes nothing. */
function LocateDialog({ core, t, project, name, to, onDone, onClose }: { core: CoreClient; t: T; project: string; name: string; to: string; onDone: (now: string, tree: TreeState) => void; onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const use = () => {
    setBusy(true);
    setError('');
    core
      .request({ op: 'project_locate', from: project, to })
      .then(
        (r) => {
          const { project: now, tree } = r as { project: string; tree: TreeState };
          // The new path's icon may have been read (and kept as none) from a snapshot that came before this reply,
          // while the core was still moving it: read it again now that the move is done.
          iconChanged(now);
          onDone(now, tree);
        },
        (e) => setError(LOCATE_SAYS.includes(rawError(e)) ? rawError(e) : plainError(t, e)),
      )
      .finally(() => setBusy(false));
  };
  return (
    <AlertSheet wide resize="locate-project" label={t('projectsPage.locate.title', { name })} onClose={() => void (busy || onClose())}>
      {[
        ['was', project],
        ['now', to],
      ].map(([k, p]) => (
        <div key={k} className="rmpath pj-was-now">
          <small>{t(`projectsPage.locate.${k as 'was' | 'now'}`)}</small>
          {tilde(p)}
        </div>
      ))}
      <ul className="rmfacts">
        <li className="stay">
          <Icon name="check" size={14} />
          <span>{t('projectsPage.locate.moves')}</span>
        </li>
        <li className="stay">
          <Icon name="check" size={14} />
          <span>{t('projectsPage.locate.disk')}</span>
        </li>
        {/* The grants fail closed (sessions/locate.rs): none follows the project to its new folder. */}
        <li className="gone">
          <Icon name="x" size={14} />
          <span>{t('projectsPage.locate.askedAgain')}</span>
        </li>
      </ul>
      {error && (
        <div role="alert" className="rmerr">
          {error}
        </div>
      )}
      <p className="rmacts">
        <button className="btn" onClick={() => void (busy || onClose())}>
          {t('dialog.cancel')}
        </button>
        <button className="btn p" disabled={busy} onClick={use}>
          {t('projectsPage.locate.use')}
        </button>
      </p>
    </AlertSheet>
  );
}

/** A linked worktree, or the linked folder on another Mac, is no row of the list, but the core still reads what is stored under its own path. Each one that has a
 *  value of its own in any setting of this page is one line here that opens its page; nothing is copied or dropped. */
function WorktreeRules({ core, t, project, sessions, tree, open }: { core: CoreClient; t: T; project: string; sessions: Session[]; tree: TreeState; open: (path: string) => void }) {
  const [read, setRead] = useState<string[]>([]);
  const scripts = useCoreFeature<Record<string, unknown>>(SCRIPTS, {})[0];
  const files = useCoreFeature<Record<string, unknown>>(FILES, {})[0];
  const { projects: defaults } = useFeatureSetting(NEW_DEFAULTS)[0];
  const team = useTeam(core, true);
  const machines = useFleetHere(core, t)?.machines ?? [];
  const there = machines.flatMap((m) => (!m.local && m.projects[project] ? [m.projects[project]] : []));
  const paths = [...new Set([...sessions.filter((s) => !s.machine && s.repo === project).map((s) => s.project), ...there])].filter((p) => p !== project).join('\n');
  useEffect(() => {
    let live = true;
    const placed = async (p: string) => {
      const { place } = (await machineCall(core, 'task', { operation: 'list', project: p })) as { place?: Place };
      return !!place && Object.values(CHANGED).some((changed) => changed(place));
    };
    // One request at a time: the core refuses more than a few at once. A refusal says nothing about the values, so that
    // worktree is asked again, later each round.
    void (async () => {
      let left = paths.split('\n').filter(Boolean);
      for (let wait = 500; live && left.length; wait = Math.min(wait * 2, 30_000)) {
        const refused: string[] = [];
        for (const p of left) {
          if (!live) return;
          const has = await placed(p).then((own) => own || readIcon(core, p).then((i) => !!i)).catch(() => null);
          if (has === null) refused.push(p);
          else if (live) setRead((old) => [...old.filter((q) => q !== p), ...(has ? [p] : [])]);
        }
        left = refused;
        if (left.length) await new Promise((next) => setTimeout(next, wait));
      }
    })();
    return () => void (live = false);
  }, [core, paths]);
  const own = paths.split('\n').filter((p) => p && (read.includes(p) || p in scripts || p in files || p in defaults || !!tree.names?.[p] || !!leadOf(team, p) || machines.some((m) => !m.local && !!m.projects[p])));
  return own.map((p) => (
    <p key={p} className="pj-own">
      {t('projectsPage.ownRules')}{' '}
      <button type="button" className="pj-ownlink" onClick={() => open(p)}>
        {tilde(p)}
      </button>
    </p>
  ));
}

/** What the window itself keeps under the old path (localStorage): the new-session defaults. The core's reply came first. */
function moveWindowValues(from: string, to: string) {
  const stored = currentFeature(NEW_DEFAULTS);
  const { [from]: mine, ...rest } = stored.projects;
  if (mine) writeFeature(NEW_DEFAULTS, { ...stored, projects: { ...rest, [to]: mine } });
}

function DefaultBaseBranchRow({ core, t, project, sessions }: { core: CoreClient; t: T; project: string; sessions: Session[] }) {
  const { place } = useTasks(core, project, true, sessions);
  const stored = place?.default_branch ?? '';
  const [picked, setPicked] = useState<string | null>(null); // shown from the choice until the stored value is read again
  const value = picked ?? stored;
  const [branches, setBranches] = useState<string[]>([]);
  const [autoBase, setAutoBase] = useState<string>('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => setPicked(null), [stored]);

  useEffect(() => {
    let live = true;
    void core
      .worktree({ operation: 'branches', project })
      .then((r) => {
        if (!live) return;
        const reply = r as { branches?: { name: string; remote?: boolean }[]; default_base?: string | null };
        const local = (reply.branches ?? []).filter((b) => !b.remote).map((b) => b.name);
        setBranches(local);
        setAutoBase(reply.default_base ?? '');
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [core, project]);

  const save = async (next: string) => {
    setPicked(next);
    setBusy(true);
    setError('');
    try {
      await setPlace(core, project, 'default-branch', next);
    } catch (e) {
      setPicked(null);
      setError(plainError(t, e));
    } finally {
      setBusy(false);
    }
  };

  const autoLabel =
    !value && autoBase
      ? t('projectsPage.defaultBranchAutoWith', { base: autoBase })
      : t('projectsPage.defaultBranchAuto');

  return (
    <Row
      setting="projects.defaultBranch"
      label={t('projectsPage.defaultBranch')}
      desc={t('projectsPage.defaultBranchDesc')}
      reset={<Reset t={t} label={t('projectsPage.defaultBranch')} show={value !== ''} run={() => void save('')} />}
      extra={<ErrorLine t={t} error={error} className="err" />}
      control={
        <Select
          label={t('projectsPage.defaultBranch')}
          value={value}
          disabled={busy || !place}
          onChange={(v) => void save(v)}
        >
          <option value="">{autoLabel}</option>
          {branches.map((b) => (
            <option key={b} value={b}>
              {b}
            </option>
          ))}
          {value && !branches.includes(value) && <option value={value}>{value}</option>}
        </Select>
      }
    />
  );
}

function Name({ t, value, folderName, save }: { t: T; value: string; folderName: string; save: (name: string) => Promise<string | null> }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState('');
  const commit = () => {
    if (draft === null) return;
    const name = draft.trim() === folderName ? '' : draft.trim(); // the folder name is "no name", as an empty field
    if (name !== (value === folderName ? '' : value)) void save(name).then((refused) => setError(refused ?? ''));
    setDraft(null);
  };
  return (
    <>
      <input {...PLAIN} className="sinp pj-name-in" aria-label={t('projectsPage.name')} autoComplete="off" spellCheck={false} maxLength={64} placeholder={folderName} value={draft ?? value} onChange={(e) => setDraft(e.target.value)} onBlur={commit} onKeyDown={(e) => (imeKey(e) ? e.key === 'Escape' && e.stopPropagation() : e.key === 'Enter' && commit())} />
      <ErrorLine t={t} error={error} className="err" />
    </>
  );
}

type ProjectTab = 'general' | 'worktrees' | 'lead';
/** The fields of a project's page and the tab that holds each. */
const PAGE_FIELDS: { key: string; at: string; tab: ProjectTab }[] = [
  { key: PLACE_FIELD, at: '[data-setting="place"]', tab: 'lead' },
  { key: 'testCommand', at: '[data-row="projects.testCommand"] > .sctl :is(select, input)', tab: 'lead' },
  { key: 'workerRights', at: '[data-row="projects.workerRights"] input', tab: 'lead' },
  { key: 'unattendedRun', at: '[data-row="projects.unattendedRun"] input', tab: 'lead' },
  { key: 'smallFixes', at: '[data-row="projects.smallFixes"] input', tab: 'lead' },
  { key: 'autoAdvance', at: '[data-row="projects.autoAdvance"] input', tab: 'lead' },
  { key: 'writers', at: '[data-row="projects.writers"] .place-enforced', tab: 'lead' },
  { key: 'setupScript', at: '[data-setting="setupScript"]', tab: 'worktrees' },
  { key: 'cleanupScript', at: '[data-setting="cleanupScript"]', tab: 'worktrees' },
  { key: 'setupPolicy', at: '[data-setting="setupPolicy"]:checked', tab: 'worktrees' },
  { key: 'setupWait', at: '[data-setting="setupWait"]', tab: 'worktrees' },
  // data-row: a data-setting key belongs in the static FIELDS list.
  { key: 'sharedFiles', at: '[data-row="worktree.shared.files"] > .sctl button', tab: 'worktrees' },
  { key: 'sparsePreset', at: '[data-row="worktree.shared.sparse"] .btn', tab: 'worktrees' },
];

let answered: PageContext['focus'] = null;
/** The shown tab. Set while rendering: Settings focuses the asked field right after, and a hidden one takes no focus. */
function useProjectTab(focus: PageContext['focus']) {
  const asked = focus === answered ? undefined : PAGE_FIELDS.find((f) => f.key === focus?.key)?.tab;
  const [tab, setTab] = useState<ProjectTab>(asked ?? 'general');
  const [seen, setSeen] = useState(focus);
  if (focus !== seen) {
    setSeen(focus);
    if (asked) setTab(asked);
  }
  useEffect(() => void (answered = focus), [focus]);
  return [tab, setTab] as const;
}

/** Sessions you start: one row that says what this project stores, and Claude's and Codex's own rows behind its button. */
function YourSessions({ core, t, project }: { core: CoreClient; t: T; project: string }) {
  const [open, setOpen] = useState(false);
  const [off] = useFeatureSetting(AGENTS_OFF);
  const [modelsOff] = useFeatureSetting(MODELS_OFF);
  const custom = useCustomModels(core);
  const [stored, setStored] = useFeatureSetting(NEW_DEFAULTS);
  const from = useStoredFeature(NEW_DEFAULTS);
  const mine = stored.projects[project] ?? {};
  const clear = (kind: AgentCli) => {
    const { [kind]: _gone, ...rest } = mine;
    const { [project]: _mine, ...others } = stored.projects;
    setStored({ ...stored, projects: Object.keys(rest).length ? { ...others, [project]: rest } : others });
  };
  const overrideCount = CLIS.reduce(
    (n, [kind]) => n + Number(!!mine[kind]?.model) + Number(!!mine[kind]?.effort),
    0,
  );
  useScopeOverrides('projects.defaults', overrideCount, () => {
    if (!stored.projects[project]) return;
    const { [project]: _gone, ...others } = stored.projects;
    setStored({ ...stored, projects: others });
  });
  const title = t('projectsPage.card.yourSessions');
  const shut = open ? undefined : 'pj-off'; // hidden, not absent: a Settings search finds these rows too
  return (
    <Sec
      id="h-pj-sessions"
      title={title}
      lede={
        <>
          {t('projectsPage.card.yourSessionsNote')} {open && t('projectsPage.card.sessionsNote')}
        </>
      }
    >
      <Row
        setting="projects.sessions"
        label={sessionsSummary(t, { ...from, project, agentsOff: off, modelsOff, custom })}
        control={
          <button type="button" className="btn" aria-label={`${t('bots.new.change')} ${title}`} aria-expanded={open} onClick={() => setOpen(!open)}>
            {t('bots.new.change')}
          </button>
        }
      />
      {CLIS.filter(([kind]) => !off.includes(kind)).map(([kind, agent]) => (
        <Row
          key={kind}
          className={shut}
          setting={`projects.defaults.${kind}`}
          label={agent}
          control={
            <div className="pj-defaults">
              <ModelDefaults t={t} core={core} kind={kind} name={agent} project={project} />
              {/* One reset for the pair, at the row's end. */}
              <Reset t={t} label={t('projectsPage.modelAndEffort', { name: agent })} show={!!mine[kind]?.model || !!mine[kind]?.effort} run={() => clear(kind)} />
            </div>
          }
        />
      ))}
      {CLIS.every(([kind]) => off.includes(kind)) && <Row className={shut} label={t('projectsPage.noAgents')} />}
    </Sec>
  );
}

function OneProject({ ctx, project, tree, folder, back, locate, open }: { ctx: PageContext; project: string; tree: TreeState; folder: Folder; back: () => void; locate: () => void; open: (path: string) => void }) {
  const { core, t } = ctx;
  const [tab, setTab] = useProjectTab(ctx.focus);
  const name = projectName(tree, project);
  const group = groupOf(tree, project);
  const [iconError, setIconError] = useState('');
  const fleet = useFleetHere(core, t);
  const linked = !!fleet && multiMachine(fleet.machines); // the folder of this Mac is then a row of the Machines card
  const file = useRef<HTMLInputElement>(null);
  const top = useRef<HTMLButtonElement>(null);
  useEffect(() => top.current?.focus(), [project]);
  const rename = (next: string) =>
    core.treeEdit({ op: 'project_name', project, name: next }).then(
      (now) => (window.dispatchEvent(new CustomEvent(TREE_SET, { detail: now })), null),
      (e) => plainError(t, e),
    );
  const disk = diskOf(project);
  const locateButton = (primary?: boolean) => (
    <button type="button" className={primary ? 'btn p' : 'btn'} onClick={locate}>
      {t('projectsPage.locate')}
    </button>
  );
  const folderButtons = (
    <>
      <button type="button" className="btn pj-ghost" onClick={() => void copyText(project)}>
        {t('projectsPage.copyPath')}
      </button>
      {folder === 'missing'
        ? locateButton()
        : '__TAURI_INTERNALS__' in window && (
            <button type="button" className="btn" disabled={folder !== 'ok'} onClick={() => void import('@tauri-apps/plugin-opener').then((o) => o.revealItemInDir(project)).catch(() => {})}>
              {t('projectsPage.reveal')}
            </button>
          )}
    </>
  );
  const folderPath = (
    <span className={folder === 'missing' ? 'pj-gone' : undefined}>
      <code>{tilde(project)}</code>
      {folder === 'missing' && ` · ${t('projectsPage.notFound')}`}
    </span>
  );
  const rules = { core, t, project, sessions: ctx.sessions ?? [] };
  const stays = removeOff(rules.sessions, project);
  const panel = (id: ProjectTab) => ({ role: 'tabpanel', id: `pj-panel-${id}`, 'aria-labelledby': `pj-tab-${id}`, className: tab === id ? undefined : 'pj-off' });
  return (
    <div className="pj-one" data-project={project}>
      <div className="pj-head">
        <button ref={top} type="button" className="btn icon pj-crumb" aria-label={t('projectsPage.back')} onClick={back}>
          <span aria-hidden>‹</span>
        </button>
        <Mark core={core} project={project} name={name} />
        <h2>{name}</h2>
        {group && <span className="pj-chip">{group}</span>}
        <StateChip t={t} folder={folder} />
        <PageTabs
          label={t('projectsPage.tabs')}
          tabs={[
            ['general', t('projectsPage.tab.general')],
            ['worktrees', t('projectsPage.card.worktrees')],
            ['lead', t('projectsPage.tab.lead')],
          ]}
          tab={tab}
          onPick={setTab}
          prefix="pj-tab"
          panel={(id) => `pj-panel-${id}`}
        />
      </div>
      {folder !== 'ok' && (
        <div className={`pj-banner ${folder === 'missing' ? 'bad' : 'warn'}`} role="alert">
          <div className="pj-btx">
            {folder === 'missing' ? (
              <>
                <b>{t('projectsPage.banner.missing')}</b> <code>{tilde(project)}</code>
                <div>{t('projectsPage.banner.missingWhy')}</div>
              </>
            ) : folder === 'offline' ? (
              t('projectsPage.banner.offline', { disk })
            ) : (
              t('projectsPage.banner.no_access')
            )}
          </div>
          {folder === 'missing' && locateButton(true)}
          {folder === 'no_access' && '__TAURI_INTERNALS__' in window && (
            <button type="button" className="btn" onClick={() => ctx.reveal('permissions', 'h1')}>
              {t('projectsPage.openPermissions')}
            </button>
          )}
        </div>
      )}
      <WorktreeRules {...rules} tree={tree} open={open} />
      <div {...panel('general')}>
        <Sec id="h-pj-project" title={t('projectsPage.card.project')}>
          <Row setting="projects.name" label={t('projectsPage.name')} desc={t('projectsPage.nameDesc')} control={<Name key={project} t={t} value={name} folderName={basename(project)} save={rename} />} />
          <Row
            setting="projects.icon"
            label={t('projectsPage.icon')}
            desc={t('projectsPage.iconDesc')}
            extra={<ErrorLine t={t} error={iconError} className="err" />}
            control={
              <>
                <Mark core={core} project={project} name={name} />
                <button type="button" className="btn" onClick={() => file.current?.click()}>
                  {t('projectsPage.iconPick')}
                </button>
                <input ref={file} type="file" hidden accept="image/png,image/jpeg,image/svg+xml" aria-label={t('projectsPage.icon')} onChange={(e) => (void pickIcon(core, project, e.target.files?.[0], setIconError, t), (e.target.value = ''))} />
              </>
            }
          />
          {!linked && (
            <Row
              setting="projects.folder"
              label={t('projectsPage.folder')}
              desc={folderPath}
              control={folderButtons}
            />
          )}
        </Sec>
        <ProjectMachines key={`m:${project}`} core={core} t={t} project={project} home={{ path: folderPath, buttons: folderButtons }} />
        <YourSessions key={`y:${project}`} core={core} t={t} project={project} />
        <Sec id="h-pj-remove" title={t('projectsPage.card.remove')} className="pj-danger">
          <Row
            setting="projects.remove"
            label={t('projectsPage.remove')}
            desc={t(stays ?? 'projectsPage.removeDesc')}
            control={
              <button type="button" className="btn pj-x" disabled={!!stays} onClick={() => askRemoveProject(project)}>
                {t('projectsPage.removeAction')}
              </button>
            }
          />
        </Sec>
      </div>
      <div {...panel('worktrees')}>
        <Sec id="h-pj-branch" title={t('projectsPage.card.branch')}>
          <DefaultBaseBranchRow key={`b:${project}`} {...rules} />
          <MergeRules key={`g:${project}`} {...rules} />
        </Sec>
        <Sec id="h-pj-setup" title={t('projectsPage.card.setup')}>
          <SetupScripts key={`s:${project}`} t={t} project={project} />
        </Sec>
        <Sec id="h-pj-files" title={t('projectsPage.card.files')}>
          <SharedFiles key={`f:${project}`} t={t} project={project} />
        </Sec>
      </div>
      <div {...panel('lead')}>
        <LeadCard {...rules} place={name} />
        <PlaceRules key={`p:${project}`} {...rules} />
      </div>
    </div>
  );
}

function ProjectsPage(ctx: PageContext) {
  const { core, t } = ctx;
  const { home } = useTeam(core, true);
  // One path on two machines is one page. The bots' folder and the user's home folder can hold sessions, so the tree has
  // them, but they are no projects. A linked worktree is none either: the tree draws it in its repository's block.
  const projects = [...new Set(ctx.projects)].filter((p) => p !== home && tilde(p) !== '~');
  const { tree, folders, read } = useProjects(core, projects.join('\n'));
  const { project: scopeProject, setProject } = useScope();
  const [asking, setAsking] = useState<{ project: string; to: string } | null>(null);
  const [error, setError] = useState('');
  const [across, setAcross] = useState<{ id: string; has: ((p: string) => boolean) | null }>({ id: '', has: null });
  const fleet = useFleetHere(core, t);
  const state = (p: string): Folder => folders[p] ?? 'ok';
  const locate = (project: string) => {
    setError('');
    pickFolder(project.replace(/\/[^/]+\/*$/, '') || '/').then(
      (to) => to && setAsking({ project, to }),
      () => setError(t('projectsPage.locate.noPicker')),
    );
  };
  const dialog = asking && (
    <LocateDialog
      core={core}
      t={t}
      project={asking.project}
      name={projectName(tree, asking.project)}
      to={asking.to}
      onClose={() => setAsking(null)}
      onDone={(now, next) => {
        const name = projectName(tree, asking.project);
        moveWindowValues(asking.project, now);
        window.dispatchEvent(new CustomEvent(TREE_SET, { detail: next }));
        if (scopeProject === asking.project) writeFeature(SCOPE_PROJECT, now);
        setAsking(null);
        read();
        ctx.toast?.(t('projectsPage.locate.done', { name, path: tilde(now) }));
      }}
    />
  );
  // A removed project's page is the list again (scope.ts drops it). A folder that is no row still has its page: its rules are read there.
  const shown = scopeProject || null;
  if (shown)
    return (
      <>
        <ErrorLine t={t} error={error} className="err" />
        <OneProject ctx={ctx} project={shown} tree={tree} folder={state(shown)} back={() => setProject('')} locate={() => locate(shown)} open={setProject} />
        {dialog}
      </>
    );
  const missing = projects.filter((p) => state(p) === 'missing').length;
  return (
    <div className="pj-page">
      {/* Ticket 1043: the count line is the page's summary under its title. */}
      <PageSummary parts={[[t('summary.projects'), projects.length], [t('summary.notFound'), missing > 0 && <span className="pj-missing">{missing}</span>]]} />
      <ErrorLine t={t} error={error} className="err" />
      {projects.length > 0 && <AcrossFilter core={core} t={t} value={across.id} onChange={(id, m) => setAcross({ id, has: m && !m.local ? (p) => !!m.projects[p] : null })} />}
      {projects.length === 0 ? (
        <Sec label={t('settings.page.projects')}>
          <div className="sempty-card">
            <Icon name="file-directory" size={16} />
            <p>{t('projectsPage.empty')}</p>
            <button type="button" className="btn" onClick={() => (flushSync(ctx.closeSettings), askAddProject())}>
              {t('projectsPage.addProject')}
            </button>
          </div>
        </Sec>
      ) : (
        <ul className="pj-list" aria-label={t('settings.page.projects')}>
          {treeOrder(projects, tree).filter((p) => !across.has || across.has(p)).map((p) => {
            const [name, folder, group] = [projectName(tree, p), state(p), groupOf(tree, p)];
            return (
              <li key={p} className="pj-row" data-project={p} data-folder={folder}>
                <Mark core={core} project={p} name={name} />
                <button type="button" className="pj-open" onClick={() => setProject(p)}>
                  <span className="pj-nm">
                    <span className="pj-name">{name}</span>
                    {name !== basename(p) && <span className="pj-was">{t('projectsPage.wasFolder', { name: basename(p) })}</span>}
                    {group && <span className="pj-chip">{group}</span>}
                    {ctx.homes.filter((h) => h.project === p && sharesName(h, ctx.homes)).map((h) => (
                      <span key={h.machine} className="sbar-local-tag" data-machine-badge>
                        {h.machine}
                      </span>
                    ))}
                  </span>
                  {folder === 'offline' ? <span className="pj-path disk">{t('projectsPage.onDisk', { name: basename(p), disk: diskOf(p) })}</span> : <code className="pj-path">{tilde(p)}</code>}
                </button>
                <span className="pj-st">
                  <FoldersCount t={t} fleet={fleet} project={p} />
                  <StateChip t={t} folder={folder} />
                  {folder === 'missing' && (
                    <button type="button" className="btn" onClick={() => locate(p)}>
                      {t('projectsPage.locate')}
                    </button>
                  )}
                </span>
                <span className="pj-chv" aria-hidden>
                  ›
                </span>
              </li>
            );
          })}
        </ul>
      )}
      {dialog}
    </div>
  );
}

registerSettingsPage({
  id: 'projects',
  title: 'Projects',
  group: 'code',
  order: 0,
  // The moved fields (ticket 1040): found by the settings search and the palette as before; with no project open the
  // page shows the list, as a field of one project needs a project first.
  fields: PAGE_FIELDS.map(({ key, at }) => ({ key, at })),
  render: (ctx) => <ProjectsPage {...ctx} />,
});

// Where the two sections were on Git & Worktrees: one line and the way to their new home.
registerSettingsSection({
  page: 'git',
  id: 'git.projects-moved',
  order: 20,
  render: ({ t, reveal }) => (
    <Sec label={t('settings.page.projects')}>
      <Row
        label={t('projectsPage.moved')}
        control={
          <button type="button" className="btn" onClick={() => reveal('projects', '.pj-open')}>
            {t('projectsPage.open')}
          </button>
        }
      />
    </Sec>
  ),
});
