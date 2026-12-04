// Settings Scope bar state and context (PR 1A-3): project scope persisted via settings.scope.project
// for Providers, Team, and Projects. Manages per-scope override counting, Reset all, and polite announcements.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { T } from '../../i18n';
import { basename } from '../../tree';
import { defineSetting, useFeatureSetting } from '../useFeatureSetting';

/** Active project path in the Settings Scope bar; '' means "All projects". */
export const SCOPE_PROJECT = defineSetting<string>('settings.scope.project', '', (v) => (typeof v === 'string' ? v : undefined));

/** Settings pages that show the sticky Scope bar. */
export const SCOPED_PAGES: ReadonlySet<string> = new Set(['providers', 'team', 'projects']);
export const isScopedPage = (pageId: string) => SCOPED_PAGES.has(pageId);

export interface ScopeOverrideGroup {
  count: number;
  resetAll: () => void;
}

export interface ScopeContextValue {
  /** Active project path, or '' for "All projects". */
  project: string;
  setProject: (next: string) => void;
  projects: string[];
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

/** State owner for SettingsView: persists settings.scope.project, falls back cleanly if a stored project
 *  no longer exists in `projects`, aggregates override counts, and tracks polite status announcements. */
export function useScopeState(projects: string[], t: T): ScopeContextValue {
  const [rawProject, setRawProject] = useFeatureSetting(SCOPE_PROJECT);
  const project = rawProject && projects.includes(rawProject) ? rawProject : '';

  const [announcement, setAnnouncement] = useState('');
  const announce = useCallback((msg: string) => {
    setAnnouncement('');
    queueMicrotask(() => setAnnouncement(msg));
  }, []);

  const setProject = useCallback(
    (next: string) => {
      const valid = next && projects.includes(next) ? next : '';
      setRawProject(valid);
      announce(t('settings.scope.announced', { scope: valid ? basename(valid) : t('shell.scope.all') }));
    },
    [projects, setRawProject, announce, t],
  );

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
    if (any) announce(t('settings.scope.resetAnnounced', { label: project ? basename(project) : t('settings.scope.label') }));
  }, [announce, project, t]);

  return useMemo(
    () => ({
      project,
      setProject,
      projects,
      announcement,
      announce,
      overrideCount,
      resetAllOverrides,
      registerOverrides,
    }),
    [project, setProject, projects, announcement, announce, overrideCount, resetAllOverrides, registerOverrides],
  );
}
