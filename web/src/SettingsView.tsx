// Settings tab (FINAL-SPEC §3-§4: 1-click grouped 248px rail, 48px top bar with breadcrumb, page actions and close,
// centred 760px / 920px reading column, one page shown at a time).
import { PLAIN } from './plainText';
import { SETTINGS_CLOSED } from './firstrun/ever';
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { merge, type Command } from './keys';
import { KeyChip } from './KeyChip';
import type { CoreClient } from './api';
import type { Session } from './types';
import { LifetimeSection } from './settings/lifetime/LifetimeSection';
import { AppearancePage } from './settings/appearance/AppearancePage';
import { LayoutPage } from './settings/layout/LayoutPage';
import { AlertsPage } from './settings/alerts/AlertsPage';
import { KeysPage } from './settings/keys/KeysPage';
import { AccountsPage } from './settings/accounts/AccountsPage';
import { UsagePage } from './usage/UsagePage';
import { openSchedules } from './schedule/schedules';
import { openBots } from './bots/bots';
import { LibsPage } from './settings/libs/LibsPage';
import { MachinesPage } from './settings/machines/MachinesPage';
import { GitPage } from './settings/git/GitPage'; // v25f F7
import { LanguagePicker } from './settings/general/LanguagePicker';
import './settings/settings-ia.css';
import './settings/shell/shell.css'; // loaded after settings-ia.css so the shell rules win
import { EN, makeT, type Key } from './i18n';
import { OLD_PAGE_NAMES } from './i18n/lib/commandTitle';
import { fieldLabel, fieldMatches, fieldRank, FIELDS, PAGES, rankedMatches, resultLabel, ROW_TITLE, takeMovedAnchor, type Settings, type SettingsPage } from './settings';
import { MOVED_PAGE_ANCHORS, MOVED_PAGES } from './features/builtin';
import { groupOf, navGroups, registeredPage, sectionsOf, useRegistry, type PageContext } from './features/registry';
import { CoreFeatureClient, useFeatureSetting } from './settings/useFeatureSetting';
import { ONBOARDING_MARKS } from './settings/onboarding/state';
import { useOnboardingProgress } from './settings/onboarding/progress';
import { NavIcon } from './settings/shell/NavIcon';
import { ActionsSlot, SummarySlot } from './settings/shell/PageActions';
import { useProjectName } from './tree/projectNames';
import { isMachineScopedPage, isScopedPage, ScopeProvider, useScopeState } from './settings/shell/scope';
import { ScopeBar } from './settings/shell/ScopeBar';
import { Icon } from './icons/Icon';
import { Sec } from './settings/shell/Row';
import { availableUpdateCount, useLocalUpdates } from './settings/accounts/updateRow';
import { AGENTS_OFF } from './settings/agents/newDefaults';
import './features'; // V2.5-33d: loads every feature file, which registers its own page

interface Props {
  core: CoreClient;
  settings: Settings;
  commands: Command[];
  plugins?: PageContext['plugins'];
  update: (patch: Partial<Settings>) => void;
  /** v1a-57: a setting to focus, from the palette; `n` repeats the same one. */
  focus?: { key: string; n: number; at?: string; machine?: string } | null;
  /** V2-4b: an agent whose card to open on the Providers page (a problem card's "Fix command", the picker); `n` repeats it. */
  agent?: { name: string; n: number } | null;
  toast?: (text: string) => void;
  hasProject: boolean;
  project: PageContext['project'];
  projects: string[];
  homes: PageContext['homes'];
  sessions?: Session[];
  current?: Session | null;
  onClose: () => void;
}

// An unlisted field (V1A-73) carries its DOM label; a listed one is named from the catalogue.
type Field = (typeof FIELDS)[number] & { label?: string };

/** D3: section anchors and fields that moved to another page keep redirecting cleanly. */
const ANCHOR_REDIRECT: Record<string, SettingsPage> = {
  'general#h-digest': 'alerts',
  'team:place': 'projects',
};
const anchorOf = (page: string, key: string, at?: string) => `${page}${at ?? (key.startsWith('#') ? key : `:${key}`)}`;

/** The pages that predate the registry; a feature added later registers its own (features/registry.ts). */
const BUILTIN_VIEWS: Record<string, (c: PageContext) => ReactNode> = {
  general: ({ core, t, settings, update }) => (
    <>
      <Sec id="h-language" title={t('settings.section.language')}>
        <LanguagePicker t={t} settings={settings} update={update} />
      </Sec>
      <LifetimeSection core={core} t={t} part="general" />
    </>
  ),
  appearance: ({ t, core, settings, update }) => <AppearancePage core={core} t={t} settings={settings} update={update} part="interface" />,
  terminal: ({ core, t, settings, update }) => <AppearancePage core={core} t={t} settings={settings} update={update} part="terminal" />,
  layout: ({ t, core, settings, update, commands, closeSettings }) => <LayoutPage t={t} core={core} settings={settings} update={update} commands={commands} closeSettings={closeSettings} />,
  alerts: ({ core, t, settings, update }) => <AlertsPage core={core} t={t} settings={settings} update={update} />,
  keys: ({ t, core, settings, commands, plugins, update }) => <KeysPage t={t} core={core} settings={settings} commands={commands} plugins={plugins} update={update} />,
  // Ticket 391: Agents and Accounts as one page.
  providers: ({ t, core, agent, reveal, projects, sessions }) => {
    const hooks = FIELDS.find((f) => f.key === 'hooks');
    return (
      <AccountsPage
        t={t}
        core={core}
        open={agent}
        projects={projects}
        live={sessions}
        onViewUsage={(agent, id) => reveal('usage', `[data-limit="${CSS.escape(`${agent}:${id}`)}"]`)}
        onHooks={() => hooks && reveal(hooks.page, hooks.at)}
        onOpenPage={(page) => reveal(page, '')}
      />
    );
  },
  usage: ({ t, core, focus }) => <UsagePage t={t} core={core} focus={focus} />,
  git: ({ core, t, settings }) => <GitPage core={core} t={t} bindings={settings.bindings} />,
  machines: ({ core, t, toast, closeSettings, projects, reveal }) => <MachinesPage core={core} t={t} toast={toast} closeSettings={closeSettings} projects={projects} reveal={reveal} />,
  libraries: ({ t, core }) => <LibsPage t={t} core={core} />,
};

// Search keywords a page is also found by: old page names and what the whole page holds (ticket 427; FINAL-SPEC §7.3).
const ALIAS: Partial<Record<SettingsPage, string>> = {
  general: 'Lifetime Sessions and startup',
  terminal: 'History Scrollback Terminal history 터미널 기록',
  providers: 'Agents Accounts Sign in',
  usage: 'Tokens Cost Limits',
  approvals: 'Assistants Full access Pause Hands Mac apps Reach 비서 Bots 봇',
  permissions: 'Hands Accessibility Full Disk Access Local network macOS',
  team: 'Bots 봇 Team Staffing 배정 割り当て 分配 分派 Asignación Affectation Alocação',
  alerts: 'What comes to you Digest Reporting 나에게 오는 것 요약 보고',
  keys: 'Keys Hints Shortcuts',
  machines: 'Machines SSH SSH machines SSH 머신 Remote',
  'inapp-browser': 'In-app browser 앱 안 브라우저',
  libraries: 'Libraries Extensions',
  extensions: `Skills & hooks Agent plugins MCP Orchestration Advanced Agent extensions ${OLD_PAGE_NAMES.extensions}`,
};

/** A13: the last deep link an open took (App keeps the last one in its state, so a link seen before is not this open's). */
const linked = { focus: 0, agent: 0 };

export function SettingsView({ core, settings, commands, plugins, update, focus, agent, toast, hasProject, project, projects, homes, sessions, current, onClose }: Props) {
  const rawPage = settings.settingsPage;
  const page = Object.hasOwn(MOVED_PAGES, rawPage) ? MOVED_PAGES[rawPage]! : rawPage;
  const t = makeT(settings.language, navigator.language); // V2-14a
  useRegistry(); // a page registered after this drew joins the nav
  useEffect(() => () => void window.dispatchEvent(new Event(SETTINGS_CLOSED)), []); // the Landing's setup offer reads the sign-ins made here
  // A registered page with `settings.page.<id>` / `settings.desc.<id>` in its area file shows them in the window's language
  // (ticket 262: About); else its English title and own description.
  const own = (p: SettingsPage, k: 'page' | 'desc') => !registeredPage(p) || Object.hasOwn(EN, `settings.${k}.${p}`);
  const TITLES = Object.fromEntries(PAGES.map((p) => [p, own(p, 'page') ? t(`settings.page.${p}` as Key) : registeredPage(p)!.title])) as Record<SettingsPage, string>;
  // Ticket 492: a registered page's own getters read <html lang>, which changes after this render; its catalogue key wins.
  const describe = (p: SettingsPage) => (registeredPage(p) && own(p, 'desc') ? t(`settings.desc.${p}` as Key) : (registeredPage(p)?.description ?? (own(p, 'desc') ? t(`settings.desc.${p}` as Key) : '')));
  const scroller = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const chosen = useRef<'key' | 'quiet' | null>(null);
  const keyed = useRef<SettingsPage | null>(null); // the rail button Enter or Space went down on
  // S-19: SettingsView owns the top-bar actions slot and the page header summary slot directly.
  const [actsSlot, setActsSlot] = useState<HTMLElement | null>(null);
  const [sumSlot, setSumSlot] = useState<HTMLElement | null>(null);
  // v1a-57 (needs 69): one search over every page's settings; a match opens its page focused on the field.
  const [query, setQuery] = useState('');
  const [want, setWant] = useState<{ key: string; n: number; at?: string } | null>(null);
  const box = useRef<HTMLInputElement>(null);
  // A13: opening Settings focuses the search box, unless this open carries a new deep link (a field from the palette, an
  // agent's setup sheet), whose focus goes where it went before.
  const deepOpen = useRef(!!(focus && focus.n > linked.focus) || !!(agent && agent.n > linked.agent));
  // D1: if a stored/old page id redirected into a section of its new page (e.g. history -> terminal #h-history), scroll there.
  // Consume pendingAnchor inside the effect (after commit), never during render: a discarded concurrent render must not clear it.
  useEffect(() => void (deepOpen.current || box.current?.focus()), []);
  useEffect(() => {
    if (deepOpen.current) return;
    const anchor =
      (Object.hasOwn(MOVED_PAGE_ANCHORS, rawPage) ? MOVED_PAGE_ANCHORS[rawPage]! : null) ??
      takeMovedAnchor(page) ??
      '';
    if (!anchor) return;
    let frame = 0;
    const until = performance.now() + 3000;
    const tick = () => {
      const el = body.current?.querySelector<HTMLElement>(anchor);
      if (el) {
        const box = scroller.current;
        if (box) box.scrollTop += el.getBoundingClientRect().top - box.getBoundingClientRect().top - 24;
        else el.scrollIntoView({ block: 'center' });
      } else if (performance.now() < until) {
        frame = requestAnimationFrame(tick);
      }
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const initialMachine = focus && focus.n > linked.focus && focus.machine ? focus.machine : '';
  const worktrees = (sessions ?? []).filter((s) => s.repo && !s.machine).map((s) => s.project);
  const scope = useScopeState(projects, useProjectName([...projects, ...worktrees]), t, core, initialMachine, worktrees);
  const onboarding = useOnboardingProgress({ core, settings, hasProject, projects, sessions: sessions ?? [] });
  const [agentsOff] = useFeatureSetting(AGENTS_OFF);
  const localUpdates = useLocalUpdates(core, !scope.isRemote, 'background');
  const providerUpdateCount = availableUpdateCount(localUpdates, agentsOff);
  useEffect(() => {
    if (!focus || focus.n <= linked.focus) return;
    linked.focus = focus.n;
    const anchorKey = anchorOf(page, focus.key, focus.at);
    if (Object.hasOwn(ANCHOR_REDIRECT, anchorKey)) {
      update({ settingsPage: ANCHOR_REDIRECT[anchorKey]! });
    }
    if (focus.machine !== undefined) scope.setMachine(focus.machine);
    setWant(focus);
  }, [focus, page, update, scope.setMachine]);
  useEffect(() => void (agent && (linked.agent = Math.max(linked.agent, agent.n))), [agent]);
  useEffect(() => {
    if (!want) return;
    const at = want.at ?? FIELDS.find((x) => x.key === want.key)?.at ?? `[data-setting="${CSS.escape(want.key)}"]`;
    // Core-backed pages read the core first, so their fields may arrive a frame or two later.
    let frame = 0;
    const until = performance.now() + 3000;
    const tick = () => {
      const els = [...(body.current?.querySelectorAll<HTMLInputElement>(at) ?? [])];
      const el = els.find((e) => e.checked) ?? els[0];
      if (el) (el.closest('details')?.setAttribute('open', ''), el.focus(), found(el));
      else if (performance.now() < until) frame = requestAnimationFrame(tick);
    };
    tick();
    return () => cancelAnimationFrame(frame);
  }, [want]);
  const q = query.trim().toLowerCase();
  // The listed fields, plus any field the shown page marks with data-setting that the list lacks yet (V1A-73), named by
  // its own label. Read after the page commits, on each query or page change.
  const [unlisted, setUnlisted] = useState<Field[]>([]);
  useLayoutEffect(() => {
    const foundFields: Field[] = [];
    for (const el of body.current?.querySelectorAll<HTMLElement>('[data-setting]') ?? []) {
      const key = el.dataset.setting!;
      const label = (el.getAttribute('aria-label') ?? el.closest('label')?.textContent ?? el.textContent ?? key).trim();
      if (![...FIELDS, ...foundFields].some((f) => f.key === key)) {
        foundFields.push({ page: el.closest<HTMLElement>('[data-page-host]')?.dataset.pageHost ?? page, key, label, at: `[data-setting="${CSS.escape(key)}"]` });
      }
    }
    setUnlisted(foundFields);
  }, [q, page, scope.project, scope.machine, scope.readEpoch]);
  const fields = [...FIELDS, ...unlisted];
  // Ticket 991 C14: a result reads as its row's own title; the field's longer name stays a search word.
  const labelOf = (f: Field) => f.label ?? resultLabel(t, f.key);
  // Ticket 516: the words a user would type for a row (`searchWords.<key>`), in the window's language and in English.
  const wordsOf = (f: Field) => {
    const k = `searchWords.${f.key}`;
    const named = ROW_TITLE[f.key] ? `, ${fieldLabel(t, f.key)}` : '';
    if (!Object.hasOwn(EN, k)) return named.slice(2);
    const ownWord = t(k as Key);
    return (ownWord === EN[k as Key] ? ownWord : `${ownWord}, ${EN[k as Key]}`) + named;
  };
  // Ticket 427: a setting's own label first, then its search words, then its page's title, then the page's keywords.
  const matches = q ? rankedMatches(fields, (f) => fieldRank(q, TITLES[f.page], ALIAS[f.page] ?? '', labelOf(f), wordsOf(f))) : [];
  // B17: the nav keeps the pages with a match, a page whose title or alias matches shows whole, and the shown page keeps
  // only its matching rows. The chosen page stays shown while it has a match.
  const wholePage = (p: SettingsPage) => !!q && fieldMatches(q, TITLES[p], ALIAS[p] ?? '', '');
  // Ticket 993: Schedules left Settings for its own widget; a search for it offers the one result that opens it.
  const sched = !!q && fieldMatches(q, t('schedule.title'), 'Schedules Scheduled', '');
  const goSchedules = () => (onClose(), openSchedules());
  // Bots is its own view too. The whole word only: a part of it ("o", "ot") is a word of many settings, and Enter is theirs.
  const bots = !!q && ['bot', 'bots', '봇', 'ボット', '机器人', '機器人', t('bots.title').toLowerCase()].includes(q);
  const goBots = () => (onClose(), openBots());
  const hits = q ? PAGES.filter((p) => wholePage(p) || matches.some((f) => f.page === p)) : PAGES;
  const hitPages = !hits.length && (sched || bots) ? PAGES : hits;
  // No match anywhere: the chosen page stays drawn (hidden), so a row only it marks (V1A-73) can still be found on it.
  const none = !hitPages.length;
  const groups = navGroups(hitPages, onboarding.placementDone);
  const shown: SettingsPage = hitPages.includes(page) ? page : (groups[0]?.pages[0] ?? page);
  const shownGroup = groupOf(shown, onboarding.placementDone);
  const breadGroup = shownGroup === 'general' ? t('settings.region') : t(`settings.group.${shownGroup}` as Key);
  const hasMachines = scope.machines.length > 0 || !!scope.machine;
  const scoped = !none && isScopedPage(shown, hasMachines);
  const machineScoped = !none && isMachineScopedPage(shown) && !!scope.machine;
  const activeCore = machineScoped && scope.scopedCore ? scope.scopedCore : core;
  const slotKey = `${shown}:${machineScoped ? scope.machine : ''}:${machineScoped ? scope.readEpoch : 0}`;
  useEffect(() => {
    document.getElementById(`snav-${shown}`)?.scrollIntoView?.({ block: 'nearest' });
  }, [shown]);
  // Ticket 414 L: only a page opened from the keyboard (Enter or Space on its rail button) draws the ring on its title.
  const focusTitle = (by: 'key' | 'quiet') => {
    const h = title.current;
    if (!h) return;
    if (by === 'quiet') {
      h.dataset.quiet = '';
      h.addEventListener('blur', () => delete h.dataset.quiet, { once: true });
    } else delete h.dataset.quiet;
    h.focus({ focusVisible: by === 'key' } as FocusOptions);
  };
  useEffect(() => {
    const by = chosen.current;
    chosen.current = null;
    if (by) focusTitle(by);
  }, [shown]);
  // Ticket 391: onboarding counts Appearance and Permissions as done once they were shown, however they were reached.
  const [marks, setMarks] = useFeatureSetting(ONBOARDING_MARKS);
  useEffect(() => {
    const seen = none ? null : shown === 'appearance' ? 'appearance' : shown === 'permissions' ? 'permissions' : null;
    if (seen && !marks.includes(seen)) setMarks([...marks, seen]);
  }, [shown, none, marks, setMarks]);
  // The rows a query keeps on the shown page: a page whose title or keyword matches shows whole.
  const rowAt = q && !none && !wholePage(shown) ? matches.filter((f) => f.page === shown).map((f) => f.at) : [];
  const rowKey = rowAt.join('\n');
  useLayoutEffect(() => {
    const root = body.current;
    if (!root) return;
    const apply = () => {
      for (const el of root.querySelectorAll('[data-sfilter]')) el.removeAttribute('data-sfilter');
      if (rowKey) filterRows(root, rowKey.split('\n'));
    };
    apply();
    if (!rowKey) return;
    // Core-backed pages draw their rows a little later; a row drawn while the query stands is filtered too.
    const watch = new MutationObserver(apply);
    watch.observe(root, { childList: true, subtree: true });
    return () => watch.disconnect();
  }, [rowKey, shown]);
  const clear = () => {
    setQuery('');
    box.current?.focus();
  };
  const open = (settingsPage: SettingsPage, key: string, at?: string) => {
    const anchorKey = anchorOf(settingsPage, key, at);
    const redirected = Object.hasOwn(ANCHOR_REDIRECT, anchorKey) ? ANCHOR_REDIRECT[anchorKey]! : settingsPage;
    const nextPage = Object.hasOwn(MOVED_PAGES, redirected) ? MOVED_PAGES[redirected]! : redirected;
    setQuery('');
    update({ settingsPage: nextPage });
    setWant((d) => ({ key, at, n: (d?.n ?? 0) + 1 }));
  };
  const openField = (f: Field) => open(f.page, f.key);
  // A click from Enter or Space follows the key on the same button and has no click count (detail 0).
  const choose = (p: SettingsPage, detail: number) => {
    const byKey = keyed.current === p && detail === 0;
    keyed.current = null;
    const by = byKey ? 'key' : 'quiet';
    // Clicking the active rail item scrolls the page back to the top (and preserves PR 444).
    if (p === shown && !q) {
      if (scroller.current) scroller.current.scrollTop = 0;
      return focusTitle(by);
    }
    chosen.current = by;
    if (scroller.current) scroller.current.scrollTop = 0;
    update({ settingsPage: p });
  };
  const keyOn = (p: SettingsPage) => (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === 'Enter' || e.key === ' ') keyed.current = p;
  };
  const results = useRef<HTMLUListElement>(null);
  // Search keys (ticket 202, needs 172): Enter opens the first match, Down reaches the results, Esc clears and keeps focus here.
  const onSearchKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'Enter') {
      if (e.nativeEvent.isComposing || e.keyCode === 229) return;
      if (!matches.length && !sched && !bots) return;
      e.preventDefault();
      if (sched) goSchedules();
      else if (bots) goBots();
      else openField(matches[0]);
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.stopPropagation(); // not the page list's arrows (onNavKey)
      e.preventDefault();
      if (e.key === 'ArrowDown') results.current?.querySelector('button')?.focus();
    } else if (e.key === 'Escape' && query) {
      e.preventDefault();
      e.stopPropagation();
      setQuery('');
    }
  };
  const onResultKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      clear();
      return;
    }
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    e.stopPropagation(); // the results sit in the nav: not the page list's arrows (onNavKey)
    const buttons = [...e.currentTarget.querySelectorAll('button')];
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (i + step < 0) box.current?.focus();
    else buttons[Math.min(i + step, buttons.length - 1)]?.focus();
  };
  const onNavKey = (e: KeyboardEvent<HTMLElement>) => {
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const buttons = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('.sgroups button[data-page]')];
    if (!buttons.length) return;
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
    buttons[(i + step + buttons.length) % buttons.length]?.focus();
  };
  const bindings = merge(settings.bindings);
  const searchKey = bindings['settings.search']?.[0];
  const ctx: PageContext = { core: activeCore, t, settings, commands, plugins, update, focus: want, agent, toast, reveal: (p, at) => open(p, at, at), hasProject, project, projects, homes, closeSettings: onClose, sessions, current };
  // `/` jumps to search while no field takes typing; Esc keeps its old work (clears search, else closes).
  const onRootKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.nativeEvent.isComposing) return;
    if ((e.target as HTMLElement).closest('input:not([type="checkbox"], [type="radio"]), textarea, select, [contenteditable]:not([contenteditable="false"])')) return;
    if (e.key === '/') (e.preventDefault(), box.current?.focus());
  };
  const desc = describe(shown);
  return (
    <ScopeProvider value={scope}>
      <div className="settings" role="region" aria-label={t('settings.region')} data-page={shown} data-scoped={scoped ? '' : undefined} onKeyDown={onRootKey}>
        <nav aria-label={t('settings.nav')} onKeyDown={onNavKey}>
          <div className="snavsearch">
            <Icon name="search" size={14} />
            <input
              {...PLAIN}
              ref={box}
              className="search"
              type="search"
              data-idle-park=""
              placeholder={t('settings.searchField')}
              aria-label={t('settings.search')}
              // A13: macOS autocorrect drew its chip over the page.
              spellCheck={false}
              autoCorrect="off"
              autoCapitalize="off"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={onSearchKey}
            />
            {searchKey ? <KeyChip binding={searchKey} bindings={bindings} /> : <span className="kbd" aria-hidden="true">/</span>}
          </div>
          {(matches.length > 0 || sched || bots) && (
            <ul className="smatches" aria-label={t('settings.matches')} ref={results} onKeyDown={onResultKey}>
              {sched && (
                <li>
                  <button className="smatch" data-match="schedules" title={`${t('schedule.title')} · ${t('schedule.found')}`} onClick={goSchedules}>
                    {t('schedule.title')} <span className="dim">· {t('schedule.found')}</span>
                  </button>
                </li>
              )}
              {bots && (
                <li>
                  <button className="smatch" data-match="bots" title={t('bots.open')} onClick={goBots}>
                    {t('bots.open')}
                  </button>
                </li>
              )}
              {matches.map((f) => (
                <li key={f.key}>
                  <button className="smatch" title={`${labelOf(f)} · ${TITLES[f.page]}`} onClick={() => openField(f)}>
                    {labelOf(f)} <span className="dim">· {TITLES[f.page]}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
          <div className="sgroups">
            {groups.map(({ group, pages }) => {
              const heading = group === 'general' ? null : t(`settings.group.${group}` as Key);
              return (
                <div key={group} role="group" className="sgrp" aria-label={heading ?? t('settings.region')}>
                  {heading && <h3>{heading}</h3>}
                  {pages.map((p) => {
                    const showPill = p === 'onboarding' && !onboarding.placementDone;
                    const showUpdatesPill = p === 'providers' && !scope.isRemote && providerUpdateCount > 0;
                    const navLabel =
                      showPill && onboarding.ready
                        ? t('settings.onboarding.navLabel', { done: onboarding.done, all: onboarding.all })
                        : showUpdatesPill
                          ? t(providerUpdateCount === 1 ? 'providerUpdate.navLabelOne' : 'providerUpdate.navLabelMany', {
                              title: TITLES[p],
                              n: providerUpdateCount,
                            })
                          : undefined;
                    return (
                      <button
                        key={p}
                        id={`snav-${p}`}
                        data-page={p}
                        aria-current={p === shown ? 'page' : undefined}
                        aria-label={navLabel}
                        title={navLabel ?? TITLES[p]}
                        onKeyDown={keyOn(p)}
                        onClick={(e) => choose(p, e.detail)}
                      >
                        <NavIcon page={p} />
                        <span className="lab">{TITLES[p]}</span>
                        {showPill && (
                          <span className="spill" aria-hidden="true">
                            {onboarding.ready ? `${onboarding.done}/${onboarding.all}` : '…'}
                          </span>
                        )}
                        {showUpdatesPill && (
                          <span className="spill" data-field="providers-update-badge" aria-hidden="true">
                            {providerUpdateCount}
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              );
            })}
          </div>
        </nav>
        <div className="smain">
          <header className="stopbar">
            <div className="sbread">
              <span>{breadGroup}</span>
              <span className="ssep" aria-hidden="true">
                /
              </span>
              <span className="scur">{TITLES[shown]}</span>
            </div>
            <div key={`acts-${slotKey}`} className="acts" ref={setActsSlot} />
            <button
              type="button"
              className="sclose"
              aria-label={t('mw.agents.close', { name: t('settings.region') })}
              title={t('rest.st.closeEsc')}
              onClick={onClose}
            >
              <Icon name="x" size={14} />
            </button>
          </header>
          <div className="spage" ref={scroller}>
            {scoped && <ScopeBar t={t} page={shown} />}
            {!none && (
              <header className="phd">
                <h1 ref={title} tabIndex={-1}>
                  {TITLES[shown]}
                </h1>
                <p key={`sum-${slotKey}`} className="ssum" ref={setSumSlot} />
                {desc && <p className="sdesc">{desc}</p>}
              </header>
            )}
            <div className={none ? 'sbody snone' : 'sbody'} data-page-host={shown} ref={body}>
              {none && (
                <section className="sempty" aria-label={t('settings.results')}>
                  <p role="status">{t('settings.none', { query })}</p>
                  <button className="btn" onClick={clear}>
                    {t('settingsA.clear')}
                  </button>
                </section>
              )}
              <CoreFeatureClient.Provider value={activeCore}>
                <ActionsSlot.Provider value={actsSlot}>
                  <SummarySlot.Provider value={sumSlot}>
                    <Fragment key={slotKey}>
                      {(BUILTIN_VIEWS[shown] ?? registeredPage(shown)?.render)?.(ctx)}
                      {sectionsOf(shown).map((sec) => (
                        <Fragment key={sec.id}>{sec.render(ctx)}</Fragment>
                      ))}
                    </Fragment>
                  </SummarySlot.Provider>
                </ActionsSlot.Provider>
              </CoreFeatureClient.Provider>
            </div>
          </div>
        </div>
      </div>
    </ScopeProvider>
  );
}

/** Ticket 516: the row a search hit (or a deep link) focused is scrolled into view and highlighted for about 1.5 s
 *  (shell.css `[data-found]`; with reduced motion the outline alone, no fade). */
let foundTimer = 0;
function found(el: HTMLElement) {
  const row = el.closest<HTMLElement>('.srow') ?? el.closest<HTMLElement>('[data-setting]') ?? el;
  for (const r of document.querySelectorAll('[data-found]')) r.removeAttribute('data-found');
  row.scrollIntoView({ block: 'nearest' });
  row.setAttribute('data-found', '');
  clearTimeout(foundTimer);
  foundTimer = window.setTimeout(() => row.removeAttribute('data-found'), 1500);
}

/**
 * B17: hides, in place, every block of the shown page that holds none of the matching rows. A block is a section's direct
 * child; a kept block keeps the headings right above it and its group heading (h3), and a section keeps its title (h2).
 * The mark is a data attribute no component renders, so React never resets it; the caller clears it first.
 */
function filterRows(root: HTMLElement, at: string[]) {
  const hits = at.flatMap((sel) => [...root.querySelectorAll(sel)]);
  for (const sec of root.querySelectorAll('section')) {
    const kids = [...sec.children];
    const keep = new Set(kids.filter((k) => hits.some((h) => k.contains(h))));
    if (!keep.size) {
      sec.setAttribute('data-sfilter', '');
      continue;
    }
    for (const k of [...keep]) {
      const idx = kids.indexOf(k);
      for (let i = idx - 1; i >= 0 && /^H[2-6]$/.test(kids[i].tagName); i--) keep.add(kids[i]);
      const group = kids.slice(0, idx).reverse().find((h) => h.tagName === 'H3');
      if (group) keep.add(group);
    }
    const titleEl = kids.find((h) => h.tagName === 'H2');
    if (titleEl) keep.add(titleEl);
    for (const k of kids) if (!keep.has(k)) k.setAttribute('data-sfilter', '');
  }
}
