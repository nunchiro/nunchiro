// Settings Scope bar state and context (PR 1A-3 + SET-2 PR 2C):
// - Project scope persisted via settings.scope.project for Providers, Team, and Projects.
// - Machine scope (ephemeral, resets to This Mac on close/reopen; deep link supported) for General, Providers, Git, Skills & hooks.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { CoreClient } from '../../api';
import type { T } from '../../i18n';
import { basename } from '../../tree';
import { defineSetting, useFeatureSetting } from '../useFeatureSetting';
import { createMachineCore, machineDetails, readMachineSettings, type RemoteScopeStatus } from './machineCore';

/** Active project path in the Settings Scope bar; '' means "All projects". */
export const SCOPE_PROJECT = defineSetting<string>('settings.scope.project', '', (v) => (typeof v === 'string' ? v : undefined));

/** Event fired when paired machines are added, removed, or refreshed so ScopeBar updates immediately. */
export const MACHINES_CHANGED_EVENT = 'nunchiro:machines-changed';

/** Pages that support per-project overrides. */
export const PROJECT_SCOPED_PAGES: ReadonlySet<string> = new Set(['providers', 'team', 'projects']);
/** SET-2: Exact 4 pages that support the Machine scope selector (never Appearance, Terminal, Keyboard). */
export const MACHINE_SCOPED_PAGES: ReadonlySet<string> = new Set(['general', 'providers', 'git', 'extensions']);

export const isProjectScopedPage = (pageId: string) => PROJECT_SCOPED_PAGES.has(pageId);
export const isMachineScopedPage = (pageId: string) => MACHINE_SCOPED_PAGES.has(pageId);
export const isScopedPage = (pageId: string, hasMachines = false) =>
  PROJECT_SCOPED_PAGES.has(pageId) || (hasMachines && MACHINE_SCOPED_PAGES.has(pageId));

export interface ScopedMachine {
  alias: string;
  state: string;
  roleNote?: string | null;
  maxWorkers?: number | null;
  /** The folder links: a project of this Mac to its folder there. */
  links?: Record<string, string>;
}

export interface ScopeOverrideGroup {
  count: number;
  resetAll: () => void;
}

export interface ScopeContextValue {
  /** Active project path, or '' for "All projects". */
  project: string;
  setProject: (next: string) => void;
  projects: string[];
  /** What a project reads as: the owner's name for it, else its folder. */
  nameOf: (project: string) => string;
  /** What a folder in the settings of the Mac in view reads as: `nameOf` on this Mac; on another one the name of the
   *  project whose link leads to it, else its path. */
  placeOf: (folder: string) => string;
  /** Active machine alias, or '' for This Mac (ephemeral per Settings open). */
  machine: string;
  setMachine: (next: string) => void;
  machines: ScopedMachine[];
  isRemote: boolean;
  machineStatus: RemoteScopeStatus;
  machineReadOnly: boolean;
  rereading: boolean;
  readEpoch: number;
  readAgain: () => void;
  scopedCore: CoreClient | null;
  localCore: CoreClient | null;
  announcement: string;
  announce: (msg: string) => void;
  overrideCount: number;
  resetAllOverrides: () => void;
  registerOverrides: (id: string, group: ScopeOverrideGroup) => () => void;
}

const DEFAULT_SCOPE: ScopeContextValue = {
  project: '',
  setProject: () => {},
  projects: [],
  nameOf: basename,
  placeOf: basename,
  machine: '',
  setMachine: () => {},
  machines: [],
  isRemote: false,
  machineStatus: 'ready',
  machineReadOnly: false,
  rereading: false,
  readEpoch: 0,
  readAgain: () => {},
  scopedCore: null,
  localCore: null,
  announcement: '',
  announce: () => {},
  overrideCount: 0,
  resetAllOverrides: () => {},
  registerOverrides: () => () => {},
};

const ScopeContext = createContext<ScopeContextValue>(DEFAULT_SCOPE);

export const ScopeProvider = ScopeContext.Provider;

export const useScope = () => useContext(ScopeContext);

/** Register a card/section's active-scope override count and Reset-all handler with the Scope bar. */
export function useScopeOverrides(id: string, count: number, resetAll: () => void) {
  const { registerOverrides } = useScope();
  const resetRef = useRef(resetAll);
  resetRef.current = resetAll;
  useEffect(
    () =>
      registerOverrides(id, {
        count,
        resetAll: () => resetRef.current(),
      }),
    [registerOverrides, id, count],
  );
}

type DetailsReply = {
  machines?: { machine: string; role_note?: string | null; max_workers?: number | null; projects?: Record<string, string>; channel?: { state?: string } | null }[];
};

/** State owner for SettingsView: project scope (persisted) + machine scope (ephemeral, resets to This Mac on reopen).
 *  `worktrees`: folders with rules of their own that are no projects; the bar lists one only while it is the scope. */
export function useScopeState(known: string[], nameOf: (project: string) => string, t: T, core?: CoreClient, initialMachine = '', worktrees: string[] = []): ScopeContextValue {
  const [rawProject, setRawProject] = useFeatureSetting(SCOPE_PROJECT);
  const valid = (p: string) => (known.includes(p) || worktrees.includes(p) ? p : '');
  const validRef = useRef(valid);
  validRef.current = valid;
  const project = valid(rawProject);
  const projects = useMemo(() => (!project || known.includes(project) ? known : [...known, project]), [known, project]);

  const [machines, setMachines] = useState<ScopedMachine[]>([]);
  const [machinesLoaded, setMachinesLoaded] = useState(false);
  const [machine, setMachineRaw] = useState<string>(initialMachine);
  const [readEpoch, setReadEpoch] = useState(0);
  const [running, setRunning] = useState(false);
  const [uncertain, setUncertain] = useState(false);
  const [rereading, setRereading] = useState(false);
  const [offlineErr, setOfflineErr] = useState(false);
  const uncertainRef = useRef(false);
  uncertainRef.current = uncertain;
  const machineRef = useRef(machine);
  machineRef.current = machine;
  const rereadSeqRef = useRef(0);

  const [announcement, setAnnouncement] = useState('');
  const announce = useCallback((msg: string) => {
    setAnnouncement('');
    queueMicrotask(() => setAnnouncement(msg));
  }, []);

  const refreshMachines = useCallback(() => {
    if (!core) return;
    void machineDetails(core)
      .then((raw) => {
        const list = ((raw as DetailsReply).machines ?? []).map((m) => ({
          alias: m.machine,
          state: m.channel?.state ?? 'unknown',
          roleNote: m.role_note ?? null,
          maxWorkers: m.max_workers ?? null,
          links: m.projects ?? {},
        }));
        setMachines(list);
        setMachinesLoaded(true);
      })
      .catch(() => setMachinesLoaded(true));
  }, [core]);

  useEffect(() => {
    refreshMachines();
    const onChanged = () => refreshMachines();
    window.addEventListener(MACHINES_CHANGED_EVENT, onChanged);
    return () => window.removeEventListener(MACHINES_CHANGED_EVENT, onChanged);
  }, [refreshMachines]);

  const setProject = useCallback(
    (next: string) => {
      const scope = validRef.current(next);
      setRawProject(scope);
      announce(t('settings.scope.announced', { scope: scope ? nameOf(scope) : t('shell.scope.all') }));
    },
    [setRawProject, announce, t, nameOf],
  );

  const setMachine = useCallback(
    (next: string) => {
      rereadSeqRef.current += 1;
      setMachineRaw(next);
      setRunning(false);
      setUncertain(false);
      setRereading(false);
      setOfflineErr(false);
      setReadEpoch((e) => e + 1);
      announce(t('settings.scope.machineAnnounced', { machine: next || t('settings.scope.thisMac') }));
    },
    [announce, t],
  );

  // §2.2: keep `uncertain` (and write-blocking) active until the explicit remote re-read actually completes.
  const readAgain = useCallback(() => {
    const target = machineRef.current;
    if (!target || !core) {
      setUncertain(false);
      setOfflineErr(false);
      setRunning(false);
      refreshMachines();
      setReadEpoch((e) => e + 1);
      return;
    }
    const seq = ++rereadSeqRef.current;
    setRereading(true);
    void readMachineSettings(core, target)
      .then(
        () => {
          if (rereadSeqRef.current !== seq || machineRef.current !== target) return;
          setRereading(false);
          setUncertain(false);
          setOfflineErr(false);
          setRunning(false);
          refreshMachines();
          setReadEpoch((e) => e + 1);
        },
        () => {
          if (rereadSeqRef.current !== seq || machineRef.current !== target) return;
          setRereading(false);
          refreshMachines();
        },
      );
  }, [core, refreshMachines]);

  const selectedEntry = machine ? machines.find((m) => m.alias === machine) : undefined;
  const placeOf = useCallback(
    (folder: string) => {
      if (!machine) return nameOf(folder);
      const linked = Object.entries(selectedEntry?.links ?? {}).filter(([, there]) => there === folder);
      const here = linked.length === 1 ? linked[0]![0] : '';
      const name = here && nameOf(here);
      return name && name !== here ? name : folder; // a project that is not in this Mac's tree has no name to give
    },
    [machine, selectedEntry, nameOf],
  );
  const removed = !!machine && machinesLoaded && !selectedEntry;
  const versionMismatch = selectedEntry?.state === 'version_mismatch';
  const channelOffline = !!selectedEntry && (selectedEntry.state === 'down' || selectedEntry.state === 'reconnecting');
  // Controls stay disabled while version_mismatch, removed, OR uncertain (blocks writes in UI too).
  const machineReadOnly = versionMismatch || removed || uncertain;
  const readOnlyRef = useRef(false);
  readOnlyRef.current = versionMismatch || removed;

  const machineStatus: RemoteScopeStatus = !machine
    ? 'ready'
    : removed
      ? 'removed'
      : uncertain
        ? 'uncertain'
        : versionMismatch
          ? 'version_mismatch'
          : offlineErr || channelOffline
            ? 'offline'
            : running
              ? 'running'
              : 'ready';

  // StrictMode-safe controller holder: never aborts during render, and does NOT depend on machineReadOnly
  // so a MACHINES_CHANGED_EVENT refresh never aborts an in-flight write with ScopeCancelledError.
  const scopeCtrl = useMemo(() => ({ ctrl: new AbortController() }), [core, machine, readEpoch]);
  useEffect(() => {
    if (scopeCtrl.ctrl.signal.aborted) scopeCtrl.ctrl = new AbortController();
    return () => scopeCtrl.ctrl.abort();
  }, [scopeCtrl]);

  const scopedCore = useMemo(() => {
    if (!machine || !core) return null;
    return createMachineCore(core, machine, () => scopeCtrl.ctrl.signal, {
      isReadOnly: () => readOnlyRef.current,
      isUncertain: () => uncertainRef.current,
      onRunningChange: (v) => setRunning(v),
      onUncertain: () => setUncertain(true),
      onOffline: () => setOfflineErr(true),
    });
  }, [core, machine, scopeCtrl]);

  const groupsRef = useRef(new Map<string, ScopeOverrideGroup>());
  const [, setVersion] = useState(0);

  const registerOverrides = useCallback((id: string, group: ScopeOverrideGroup) => {
    groupsRef.current.set(id, group);
    setVersion((v) => v + 1);
    return () => {
      groupsRef.current.delete(id);
      setVersion((v) => v + 1);
    };
  }, []);

  let overrideCount = 0;
  for (const g of groupsRef.current.values()) overrideCount += g.count;

  const resetAllOverrides = useCallback(() => {
    let any = false;
    for (const g of groupsRef.current.values()) {
      if (g.count > 0) {
        any = true;
        g.resetAll();
      }
    }
    if (any) announce(t('settings.scope.resetAnnounced', { label: project ? nameOf(project) : t('settings.scope.label') }));
  }, [announce, project, t, nameOf]);

  return useMemo(
    () => ({
      project,
      setProject,
      projects,
      nameOf,
      placeOf,
      machine,
      setMachine,
      machines,
      isRemote: !!machine,
      machineStatus,
      machineReadOnly,
      rereading,
      readEpoch,
      readAgain,
      scopedCore,
      localCore: core ?? null,
      announcement,
      announce,
      overrideCount,
      resetAllOverrides,
      registerOverrides,
    }),
    [
      project,
      setProject,
      projects,
      nameOf,
      placeOf,
      machine,
      setMachine,
      machines,
      machineStatus,
      machineReadOnly,
      rereading,
      readEpoch,
      readAgain,
      scopedCore,
      core,
      announcement,
      announce,
      overrideCount,
      resetAllOverrides,
      registerOverrides,
    ],
  );
}
