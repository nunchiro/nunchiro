// Side-effect-free onboarding progress (PR 1A-3 D2): computes step completion without mounting OnboardingPage,
// without writing ONBOARDING_MARKS, and without invoking checkOnOpen(). Completion is persisted once reached
// (ONBOARDING_COMPLETE) and latched per Settings open so the rail row never jumps mid-session or regresses
// when a provider is temporarily offline.
import { useEffect, useMemo, useRef, useState } from 'react';
import type { Account, AccountAgent, AcpRow } from '../../api';
import { registeredPage, type PageContext } from '../../features/registry';
import { DEFAULT_HINT_KEYS } from '../../hintLabels';
import { DEFAULT_BINDINGS, merge } from '../../keys';
import { leadOf, useTeam } from '../../lead/lead';
import { readPermission, type Permission } from '../../queue/notify';
import type { Settings } from '../../settings';
import type { Session } from '../../types';
import { useOwnChecks, withOwnChecks } from '../accounts/ownCheck';
import { shownSigned } from '../accounts/sections';
import { defineSetting, useFeatureSetting } from '../useFeatureSetting';
import { ONBOARDING_MARKS, startedSession, type Mark } from './state';

export type Found = { agent: AccountAgent; found: boolean; version: string | null };
export type StepId = 'look' | 'providers' | 'notify' | 'keys' | 'project' | 'macos' | 'skills' | 'assistant' | 'session';
export type Step = { id: StepId; page?: string; done: boolean; skipped?: boolean };

/** Persisted once every onboarding step is done; prevents an offline provider from un-latching completed onboarding. */
export const ONBOARDING_COMPLETE = defineSetting<boolean>('onboarding.complete', false, (v) => (typeof v === 'boolean' ? v : undefined));

export interface OnboardingStepInput {
  marks: Mark[];
  settings: Settings;
  hasProject: boolean;
  projects: string[];
  sessions: Session[];
  found: Found[];
  acp: AcpRow[];
  accounts: Account[];
  notify: Permission;
  hasAssistant: boolean;
  hasPermissionsPage?: boolean;
}

/** Pure step calculation shared by OnboardingPage and the rail's useOnboardingProgress(). */
export function computeOnboardingSteps({
  marks,
  settings,
  hasProject,
  projects,
  sessions,
  found,
  acp,
  accounts,
  notify,
  hasAssistant,
  hasPermissionsPage = !!registeredPage('permissions'),
}: OnboardingStepInput): Step[] {
  const signedIn = (agent: AccountAgent) => accounts.some((a) => a.agent === agent && shownSigned(sessions, a) === 'yes');
  const providerDone = found.some((f) => f.found && signedIn(f.agent)) || acp.some((r) => r.state === 'approved');
  const skipped = !hasProject && marks.includes('project_skipped');
  const started = startedSession(sessions, projects);
  const prefix = merge(settings.bindings).prefix ?? [];
  const hintLetters = settings.hintKeys.alphabet.join('');
  return [
    { id: 'look', page: 'appearance', done: marks.includes('appearance') || settings.densityPicked || settings.language !== 'system' || settings.themeMode !== 'system' },
    { id: 'providers', page: 'providers', done: providerDone },
    { id: 'notify', page: 'alerts', done: notify === 'granted' && settings.notifyDefault !== 'muted' },
    { id: 'keys', page: 'keys', done: marks.includes('keys') || prefix.join() !== DEFAULT_BINDINGS.prefix.join() || hintLetters !== DEFAULT_HINT_KEYS.alphabet.join('') },
    { id: 'project', done: hasProject || skipped, skipped },
    ...(hasPermissionsPage ? [{ id: 'macos' as const, page: 'permissions', done: marks.includes('permissions') }] : []),
    { id: 'skills', page: 'extensions', done: marks.includes('skills') },
    { id: 'assistant', page: 'assistants', done: hasAssistant || marks.includes('assistant_skipped'), skipped: !hasAssistant && marks.includes('assistant_skipped') },
    { id: 'session', done: !!started || marks.includes('session') },
  ];
}

export interface OnboardingProgress {
  done: number;
  all: number;
  ready: boolean;
  /** Latched once per Settings open: true places Onboarding under System (no pill), false keeps it in General. */
  placementDone: boolean;
}

/** Side-effect-free onboarding progress hook for the Settings rail. Reads current state without triggering
 *  provider CLI probes (checkOnOpen) or writing ONBOARDING_MARKS. */
export function useOnboardingProgress({
  core,
  settings,
  hasProject,
  projects,
  sessions,
}: {
  core: PageContext['core'];
  settings: Settings;
  hasProject: boolean;
  projects: string[];
  sessions: Session[];
}): OnboardingProgress {
  const [marks] = useFeatureSetting(ONBOARDING_MARKS);
  const [storedComplete, setStoredComplete] = useFeatureSetting(ONBOARDING_COMPLETE);
  const checks = useOwnChecks();
  const team = useTeam(core, true);
  const [found, setFound] = useState<Found[]>([]);
  const [acp, setAcp] = useState<AcpRow[]>([]);
  const [listed, setListed] = useState<Account[]>([]);
  const [notify, setNotify] = useState<Permission>('unknown');
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let cancelled = false;
    const read = () => {
      void Promise.all([
        core.firstRun().then((r) => r.agents, () => [] as Found[]),
        core.acpAgents().then((r) => r.acp.filter((x) => x.acp && x.found_path && x.source !== 'service'), () => [] as AcpRow[]),
        core.accounts().then((r) => r.accounts, () => [] as Account[]),
        readPermission().catch(() => 'unknown' as Permission),
      ]).then(([cli, acpRows, accts, perm]) => {
        if (cancelled) return;
        setFound(cli);
        setAcp(acpRows);
        setListed(accts);
        setNotify(perm);
        setReady(true);
      });
    };
    read();
    window.addEventListener('focus', read);
    return () => {
      cancelled = true;
      window.removeEventListener('focus', read);
    };
  }, [core]);

  const accounts = useMemo(() => withOwnChecks(listed, checks), [listed, checks]);
  const hasAssistant = !!leadOf(team, '');
  const steps = useMemo(
    () => computeOnboardingSteps({ marks, settings, hasProject, projects, sessions, found, acp, accounts, notify, hasAssistant }),
    [marks, settings, hasProject, projects, sessions, found, acp, accounts, notify, hasAssistant],
  );
  const all = steps.length;
  const done = steps.filter((s) => s.done).length;

  // Persist completion latch once all steps are done so an offline provider later never un-latches it.
  useEffect(() => {
    if (ready && done === all && !storedComplete) setStoredComplete(true);
  }, [ready, done, all, storedComplete, setStoredComplete]);

  // Latch rail placement once per Settings open: never jump Onboarding between groups while Settings is open.
  const latched = useRef(storedComplete);
  const [placementDone, setPlacementDone] = useState(storedComplete);
  useEffect(() => {
    if (latched.current || !ready) return;
    latched.current = true;
    setPlacementDone(storedComplete || done === all);
  }, [ready, done, all, storedComplete]);

  return { done, all, ready, placementDone };
}
