// SET-PARITY-01: Settings > macOS permissions (the renamed page), Settings > Permissions & Approvals (Allow Full access,
// Pause everything, the Mac hold, Home chief of staff, which took the Assistants row), the two S5 values that left Git
// & worktrees, and the Chief's name on its Bot page. A real core and a fake Claude.
import { navGroups } from '../src/features/registry';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { BUILTIN_PAGES, FEATURE_PAGES, NAV, RAIL_MAX } from '../src/features/builtin';
import { KEY, STORE_VERSION } from '../src/settings';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { mates, owner, roster } from './leader-990';
import { add, listed } from './schedules-seed';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type Req = { op: string; [k: string]: unknown };
/** Every request the window sends. */
function watch(app: Page) {
  const sent: Req[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', (f) => {
      if (typeof f.payload !== 'string') return;
      const r = JSON.parse(f.payload).request;
      if (r) sent.push(r);
    }),
  );
  return { escapes: () => sent.filter((r) => r.op === 'send_keys' && (r.keys as string[]).join() === 'esc').map((r) => r.id as string), sent };
}

async function fakeTauri(app: Page) {
  await app.addInitScript(() => {
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke: (cmd: string) => Promise.resolve(cmd === 'permission_status' ? { full_disk: true, volumes: 'granted' } : null),
      transformCallback: () => 0,
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    };
  });
}

/** The core's answer to each request `match` takes is `error`. */
async function refuse(app: Page, match: (r: Req) => boolean, error: string) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Req };
      if (msg.request && match(msg.request)) ws.send(JSON.stringify({ id: msg.id, response: { Err: error } }));
      else server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
}

const features = (core: Core) => (JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features ?? {}) as Record<string, unknown>;
const h1 = (app: Page) => app.locator('.settings .phd h1');
const search = (app: Page) => app.locator('.settings > nav .snavsearch input.search');
const hold = (app: Page) => app.locator('.settings [data-setting="pauseEverything"]');
const paused = (app: Page) => app.locator('.settings [data-pause-result]');

async function openApprovals(app: Page) {
  await openSettings(app);
  await goPage(app, 'approvals');
  await expect(h1(app)).toHaveText('Permissions & Approvals');
}

/** One working agent (`idle`: not yet mid-turn), one idle shell, one schedule and one trigger, both on. */
function busy(core: Core, idle = false) {
  fs.writeFileSync(path.join(core.home, 'bin/claude'), fs.readFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode')), { mode: 0o700 });
  const project = core.project('demo');
  const agent = core.agent(project, 'worker', 'x');
  core.shell(project, 'idle');
  add(core, { project, task: 'Nightly check' }, '03:00');
  const reply = owner(core, { op: 'trigger', action: { do: 'add', name: 'hook', on: 'cli', run: { kind: 'claude', project, label: 'hook', task: 'Look.' }, mode: 'ask' } });
  if (!reply.Ok) throw new Error(`trigger refused: ${JSON.stringify(reply)}`);
  if (!idle) core.hook(agent.id, 'UserPromptSubmit');
  return agent;
}
const working = (core: Core, id: string) => (core.cli('snapshot', '--json').sessions as { id: string; attention: { working: boolean } }[]).find((s) => s.id === id)?.attention.working;
const triggers = (core: Core) => owner(core, { op: 'trigger', action: { do: 'list' } }).Ok.triggers as { name: string; paused?: boolean }[];

test('macos_permissions_title: the OS grants page keeps its id, reads macOS permissions, and "permissions" still finds it', async ({ app }) => {
  await fakeTauri(app);
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'permissions');
  await expect(h1(app)).toHaveText('macOS permissions');
  await expect(app.locator('.settings > nav button[data-page="permissions"] .lab')).toHaveText('macOS permissions');
  await goPage(app, 'general');
  await search(app).fill('permissions');
  await expect(app.locator('.settings > nav button[data-page="permissions"]')).toBeVisible();
  await expect(app.locator('.settings > nav button[data-page="approvals"]')).toBeVisible();
});

test('approvals_takes_the_assistants_row: the rail stays within 22 and the page holds its four sections', async ({ app }) => {
  expect(new Set(Object.values(NAV).flat()).size).toBeLessThanOrEqual(RAIL_MAX);
  expect(NAV.agents).toEqual(['providers', 'usage', 'team', 'approvals', 'inapp-browser', 'notes', 'extensions', 'plugins']);
  await openWindow(app);
  await openApprovals(app);
  await expect(app.locator('.settings > nav button[data-page="assistants"]')).toHaveCount(0);
  await expect(app.getByRole('checkbox', { name: 'Allow Full access' }).or(app.getByRole('switch', { name: 'Allow Full access' }))).toBeChecked();
  await expect(hold(app)).toHaveText('Hold to pause');
  await expect(app.locator('.settings [data-row="mac-hold"]')).toContainText('0.3s');
  await expect(app.locator('#h-home-chief')).toHaveText('Chief');
  const chief = app.locator('.settings section[aria-labelledby="h-home-chief"]');
  await expect(chief.locator('[data-setting="homeChief"]').first()).toBeVisible();
  await expect(chief.getByRole('button', { name: 'Set up', exact: true })).toBeVisible();
  // The old page name still finds it.
  await search(app).fill('assistants');
  await expect(app.locator('.settings > nav button[data-page="approvals"]')).toBeVisible();
});

test('assistants_redirects_to_home_chief: a stored Assistants page opens Permissions & Approvals at that section', async ({ app }) => {
  await app.addInitScript(
    ([key, version]) => {
      if (sessionStorage.getItem('seeded')) return;
      localStorage.setItem(key, JSON.stringify({ version, settingsPage: 'assistants' }));
      sessionStorage.setItem('seeded', '1');
    },
    [KEY, STORE_VERSION] as const,
  );
  await app.setViewportSize({ width: 1440, height: 600 });
  await openWindow(app);
  await openSettings(app);
  await expect(h1(app)).toHaveText('Permissions & Approvals');
  await expect.poll(() => app.locator('#h-home-chief').evaluate((e) => Math.round(e.getBoundingClientRect().top))).toBeLessThan(200);
});

test('allow_full_access_switch: off locks Full access in the chief modes and is stored; on again stores true', async ({ app, core }) => {
  await openWindow(app);
  await openApprovals(app);
  const sw = app.locator('.settings input[data-setting="allowFullAccess"]');
  const full = app.locator('.settings input[name="home-chief-mode"][value="full-access"]');
  await expect(sw).toBeChecked();
  await expect(full).toBeEnabled();
  await sw.click();
  await expect(sw).not.toBeChecked();
  await expect.poll(() => features(core)['permissions.allow_full_access']).toBe(false);
  await expect(full).toBeDisabled();
  await sw.click();
  await expect(sw).toBeChecked();
  await expect.poll(() => features(core)['permissions.allow_full_access']).toBe(true);
  await expect(full).toBeEnabled();
});

test('pause_everything_hold: a short press does nothing; a 300 ms hold stops working agents and switches schedules and triggers off', async ({ app, core }) => {
  const agent = busy(core);
  const sent = watch(app);
  await openWindow(app, {}, core);
  await expect.poll(() => working(core, agent.id)).toBe(true);
  await openApprovals(app);
  await hold(app).hover();
  await app.mouse.down();
  await app.mouse.up();
  await expect(app.locator('.settings [data-pause-hint]')).toContainText('Keep holding');
  await app.waitForTimeout(500); // longer than the hold: the released press must never fire
  expect(sent.escapes()).toEqual([]);
  expect(listed(core).map((s) => !!s.paused)).toEqual([false]);
  await hold(app).hover();
  await app.mouse.down();
  await expect(paused(app)).toHaveText('Mac apps: stopped · Stopped agents: 1 · Schedules off: 1 · Triggers off: 1');
  await app.mouse.up();
  expect(sent.escapes()).toEqual([agent.id]);
  await expect.poll(() => listed(core).map((s) => !!s.paused)).toEqual([true]);
  expect(triggers(core).map((t) => !!t.paused)).toEqual([true]);
});

test('pause_everything_keyboard: Enter on the button pauses at once', async ({ app, core }) => {
  const agent = busy(core);
  const sent = watch(app);
  await openWindow(app, {}, core);
  await expect.poll(() => working(core, agent.id)).toBe(true);
  await openApprovals(app);
  await hold(app).focus();
  await app.keyboard.press('Enter');
  await expect(paused(app)).toHaveText('Mac apps: stopped · Stopped agents: 1 · Schedules off: 1 · Triggers off: 1');
  expect(sent.escapes()).toEqual([agent.id]);
});

const DONE = 'Mac apps: stopped · Stopped agents: 1 · Schedules off: 1 · Triggers off: 1';

/** The page on a clock the test drives, with the pointer down on the hold button: its 300 ms have not passed. */
async function holding(app: Page) {
  await openApprovals(app);
  await app.clock.pauseAt(Date.now() + 60_000);
  await hold(app).hover();
  await app.mouse.down();
  await expect(hold(app)).toHaveAttribute('data-holding', 'true');
}

test('pause_everything_one_fire: Enter during a pointer hold pauses once; the hold does not fire after it', async ({ app, core }) => {
  const agent = busy(core);
  const sent = watch(app);
  await app.clock.install();
  await openWindow(app, {}, core);
  await expect.poll(() => working(core, agent.id)).toBe(true);
  await holding(app);
  await expect(hold(app)).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(paused(app)).toHaveText(DONE);
  await app.clock.runFor(500);
  await app.mouse.up();
  // A second run would find nothing left to stop and write zeros over the result.
  await app.waitForTimeout(500);
  await expect(paused(app)).toHaveText(DONE);
  expect(sent.escapes()).toEqual([agent.id]);
});

test('pause_everything_fresh_sessions: an agent that starts its turn during the hold is stopped too', async ({ app, core }) => {
  const agent = busy(core, true);
  const sent = watch(app);
  await app.clock.install();
  await openWindow(app, {}, core);
  await holding(app);
  core.hook(agent.id, 'UserPromptSubmit');
  await expect(app.locator('[data-s="working"]').first()).toBeAttached();
  await app.clock.runFor(500);
  await expect(paused(app)).toHaveText(DONE);
  expect(sent.escapes()).toEqual([agent.id]);
});

test('pause_everything_blur: a hold that loses the focus never fires', async ({ app, core }) => {
  const agent = busy(core);
  const sent = watch(app);
  await app.clock.install();
  await openWindow(app, {}, core);
  await expect.poll(() => working(core, agent.id)).toBe(true);
  await holding(app);
  await expect(hold(app)).toBeFocused();
  await search(app).focus();
  await expect(hold(app)).not.toHaveAttribute('data-holding', 'true');
  await app.clock.runFor(500);
  await app.waitForTimeout(500);
  expect(sent.escapes()).toEqual([]);
  expect(listed(core).map((s) => !!s.paused)).toEqual([false]);
});

test('pause_everything_refusal: a failed stop is an alert whose raw words open under Details', async ({ app, core }) => {
  await refuse(app, (r) => r.op === 'trigger' && (r.action as { do?: string }).do === 'list', 'trigger list refused for the test');
  await openWindow(app, {}, core);
  await openApprovals(app);
  await hold(app).focus();
  await app.keyboard.press('Enter');
  const result = paused(app);
  await expect(result).toHaveAttribute('role', 'alert');
  await expect(result).toHaveClass(/conflict/);
  await expect(result).toContainText('Not everything was paused: That did not work.');
  // Nothing in this row copies on a click, so it must not say that one does.
  await expect(result).not.toContainText('Click this note');
  await expect(result).not.toHaveAttribute('title', /./);
  await result.locator('summary').click();
  await expect(result.locator('details')).toContainText('trigger list refused for the test');
});

test('pause_everything_synonyms: the everyday words find the command first', async ({ app }) => {
  await openWindow(app);
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette [data-command]').first().waitFor();
  await app.keyboard.type('stop all agents');
  await expect(app.locator('.palette [data-command]').first()).toHaveAttribute('data-command', 'agents.pauseAll');
});

test('pause_everything_palette: the command palette runs the same pause', async ({ app, core }) => {
  const agent = busy(core);
  const sent = watch(app);
  await openWindow(app, {}, core);
  await expect.poll(() => working(core, agent.id)).toBe(true);
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette [data-command]').first().waitFor();
  await app.keyboard.type('Pause everything');
  // The action is above the Settings entry of the same name, so Enter runs it: no hold from the keyboard.
  await expect(app.locator('.palette [data-command]').first()).toHaveAttribute('data-command', 'agents.pauseAll');
  await app.keyboard.press('Enter');
  await expect.poll(() => sent.escapes()).toEqual([agent.id]);
  await expect.poll(() => listed(core).map((s) => !!s.paused)).toEqual([true]);
  await expect.poll(() => triggers(core).map((t) => !!t.paused)).toEqual([true]);
});

test('git_s5_rows_gone: the two values nothing acts on have no row and no search entry, and a file that holds them keeps them', async ({ app, core }) => {
  const file = path.join(core.home, 'settings.json');
  const before = JSON.parse(fs.readFileSync(file, 'utf8'));
  const old = { 'git.auto_enqueue_guard': false, 'git.stale_worktree_retention': 14 };
  fs.writeFileSync(file, JSON.stringify({ ...before, features: { ...before.features, ...old } }));
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'git');
  const clean = app.locator('.settings input[data-setting="autoCleanWorktrees"]');
  await expect(clean).toBeVisible();
  await expect(app.locator('.settings #h-merge-queue, .settings [data-row^="s5-"], .settings [data-setting="autoEnqueueGuard"], .settings [data-setting="staleRetention"]')).toHaveCount(0);
  // Another save on the page leaves the stored values as they were.
  await clean.click();
  await expect.poll(() => JSON.parse(fs.readFileSync(file, 'utf8')).auto_clean_worktrees).toBe(true);
  expect(features(core)).toMatchObject(old);
  for (const word of ['Auto-enqueue guard', 'Keep stale worktrees']) {
    await search(app).fill(word);
    await expect(app.locator('.settings > nav button[data-page="git"]')).toHaveCount(0);
  }
});

test('chief_rename_on_bot_page: the Chief\'s head holds the name input; other bots have none', async ({ app, core }) => {
  core.project('nunchiro');
  mates(core, [
    { id: 'bot-mina', name: 'Mina', lead: true },
    { id: 'bot-bom', name: 'Bom' },
  ]);
  await openWindow(app, {}, core);
  await openApprovals(app);
  await expect(app.locator('.settings input[data-assistant-name]')).toHaveCount(0);
  await app.locator('.settings [data-open-bots]').click();
  const view = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  await view.locator('[data-bot="bot-mina"]').click();
  const name = app.locator('[data-bot-page="bot-mina"] .bot-head input[data-assistant-name]');
  await expect(name).toHaveValue('Mina');
  await expect(name).toHaveAttribute('maxlength', '40');
  await name.fill('Draft');
  await name.press('Escape');
  await expect(name).toHaveValue('Mina');
  await name.fill('Friday');
  await name.press('Enter');
  await expect.poll(() => roster<{ name: string }>(core)[0]?.name).toBe('Friday');
  await expect(name).toHaveValue('Friday');
  await app.getByRole('button', { name: /All bots/ }).click();
  await view.locator('[data-bot="bot-bom"]').click();
  await expect(app.locator('[data-bot-page="bot-bom"] .bot-head input[data-assistant-name]')).toHaveCount(0);
});

test('chief_rename_refused: the error line sits after the heading, never inside it', async ({ app, core }) => {
  core.project('nunchiro');
  mates(core, [{ id: 'bot-mina', name: 'Mina', lead: true }]);
  await refuse(app, (r) => r.op === 'team_save', 'team save refused for the test');
  await openWindow(app, {}, core);
  await openApprovals(app);
  await app.locator('.settings [data-open-bots]').click();
  await app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots] [data-bot="bot-mina"]').click();
  const head = app.locator('[data-bot-page="bot-mina"] .bot-head');
  const name = head.locator('input[data-assistant-name]');
  await name.fill('Friday');
  await name.press('Enter');
  await expect(head.locator('h2 + [role="alert"]')).toBeVisible();
  await expect(head.locator('h2 [role="alert"], h2 details')).toHaveCount(0);
  await expect(name).toHaveValue('Mina');
});

const railIds = ['about', 'alerts', 'appearance', 'approvals', 'extensions', 'general', 'git', 'inapp-browser', 'keys', 'layout', 'libraries', 'machines', 'notes', 'onboarding', 'permissions', 'plugins', 'projects', 'providers', 'team', 'terminal', 'usage'];

test('skill library stays inside the same 21 Settings rows', () => {
  expect(Object.values(NAV).flat().sort()).toEqual([...railIds, 'onboarding'].sort());
  expect([...new Set(Object.values(NAV).flat())].sort()).toEqual(railIds);
  expect(railIds).toHaveLength(21);
  expect(RAIL_MAX).toBe(22);
  for (const complete of [false, true]) {
    const groups = navGroups([...BUILTIN_PAGES, ...FEATURE_PAGES], complete);
    expect(groups.flatMap((g) => g.pages).sort()).toEqual(railIds);
    expect(groups.find((g) => g.pages.includes('onboarding'))?.group).toBe(complete ? 'system' : 'general');
  }
  expect(fs.readFileSync(path.join(REPO, 'web/src/features/extensions.tsx'), 'utf8')).toContain('<SkillLibrary');
});

for (const complete of [false, true]) {
  test(`rendered Settings IDs match the rail with onboarding complete=${complete}`, async ({ app }) => {
    // The macOS permissions page is registered only by the desktop shell.
    await fakeTauri(app);
    await app.addInitScript(([key, version, done]) => {
      localStorage.setItem(key, JSON.stringify({ version, features: { 'onboarding.complete': done } }));
    }, [KEY, STORE_VERSION, complete] as const);
    await openWindow(app);
    await openSettings(app);
    const buttons = app.locator('.settings > nav button[data-page]');
    await expect(buttons).toHaveCount(21);
    const group = app.locator('.settings .sgrp').filter({ has: app.locator('[data-page="onboarding"]') });
    await expect(group.locator(complete ? '[data-page="about"]' : '[data-page="general"]')).toHaveCount(1);
    expect(await buttons.evaluateAll((all) => all.map((b) => b.getAttribute('data-page')).sort())).toEqual(railIds);
  });
}

test('staffing presets write only the style setting', async ({ app, core }) => {
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  const before = features(core);
  const style = app.getByRole('region', { name: 'Staffing style' });
  for (const [label, value] of [['Save', 'save'], ['One plan', 'one-plan'], ['All plans', 'all-plans'], ['Quality Boost', 'quality-boost'], ['Balanced', 'balanced']]) {
    const button = style.getByRole('button', { name: label });
    await button.click();
    await expect(button).toHaveAttribute('aria-pressed', 'true');
    await expect(style.getByText(/^Quality Boost:/)).toHaveCount(value === 'quality-boost' ? 1 : 0);
    await expect.poll(() => features(core)).toEqual({ ...before, 'team.style': value });
  }
});
