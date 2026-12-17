// The shared agent, model and thinking-level popover: three columns, search, favorites, quick keys, IME, contrast and fit,
// on the start screen and in a running chat. Fake agents only.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import type { PendingSwitch, Session } from '../src/types';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { lowContrast } from './contrast-scan';
import { gitRepo } from './decision-rows-seed';
import { type Core, expect, goTab, openWindow, REPO, test } from './fixtures';

const FIXTURES = path.join(REPO, 'crates/nunchiro/tests/fixtures');
function fakeAgents(core: Core) {
  fs.copyFileSync(path.join(FIXTURES, 'claude-picker'), path.join(core.home, 'bin/claude'));
  fs.copyFileSync(path.join(FIXTURES, 'codex-picker'), path.join(core.home, 'bin/codex'));
}
const start = (core: Core, ...flags: string[]) =>
  core.cli('session', 'start', '--kind', 'claude', '--project', core.project('demo'), '--label', 'claude', ...flags).session as { id: string };
const LONG = 'a-rather-long-project-name';

const chip = (app: Page) => app.locator('.composer [data-picker="model"]');
const landingChip = (app: Page) => app.locator('.composer[data-landing] .lc-agent');
const pop = (app: Page) => app.locator('.pk-pop');
const search = (app: Page) => pop(app).getByRole('textbox', { name: 'Search models' });
const models = (app: Page) => pop(app).locator('[data-menu="model"]');
const levels = (app: Page) => pop(app).locator('[data-menu="effort"]');
const row = (app: Page, name: string) => models(app).getByRole('menuitemradio', { name, exact: true });
const level = (app: Page, name: string) => levels(app).getByRole('menuitemradio', { name, exact: true });
const rail = (app: Page, name: string) => pop(app).getByRole('tab', { name, exact: true });

const sentSwitches = (app: Page) => {
  const sent: Record<string, unknown>[] = [];
  app.on('websocket', (ws) => ws.on('framesent', (f) => typeof f.payload === 'string' && f.payload.includes('switch_model') && sent.push(JSON.parse(f.payload).request)));
  return sent;
};

async function startScreen(app: Page, core: Core) {
  const shell = core.shell(gitRepo(core, 'repo'), 'sh');
  await openWindow(app);
  await goTab(app, core, shell.id);
  await app.locator('.tab[data-tab][aria-selected="true"]').hover();
  await app.locator('[aria-label^="Close tab "]').first().click();
  await expect(app.locator('.composer[data-landing] textarea')).toBeEnabled();
}

/** Every one of `rows` is drawn whole: inside the popover and the window, and nothing lies over its middle. */
async function whole(rows: Locator) {
  const bad = await rows.evaluateAll((els) =>
    els.flatMap((e) => {
      const r = e.getBoundingClientRect();
      const box = e.closest('.pk-pop')!.getBoundingClientRect();
      const inside = r.top >= box.top - 0.5 && r.bottom <= box.bottom + 0.5 && r.left >= box.left - 0.5 && r.right <= box.right + 0.5;
      const onScreen = r.top >= 0 && r.bottom <= innerHeight && r.left >= 0 && r.right <= innerWidth;
      const hit = e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2));
      return inside && onScreen && hit ? [] : [`${e.textContent} ${JSON.stringify({ inside, onScreen, hit, r, box })}`];
    }),
  );
  expect(bad).toEqual([]);
}

/** No level's name is shortened. */
const uncut = async (app: Page) => expect(await levels(app).locator('.pk-lab').evaluateAll((els) => els.filter((e) => e.scrollWidth > e.clientWidth).map((e) => e.textContent))).toEqual([]);

async function threeColumns(app: Page) {
  await expect(pop(app)).toBeVisible();
  const boxes = await Promise.all([pop(app).getByRole('tablist'), models(app), levels(app)].map((l) => l.boundingBox()));
  const [tabs, list, effort] = boxes.map((b) => b!);
  expect(tabs.x + tabs.width).toBeLessThanOrEqual(list.x + 0.5);
  expect(list.x + list.width).toBeLessThanOrEqual(effort.x + 0.5);
  await expect(search(app)).toBeVisible();
  const box = (await pop(app).boundingBox())!;
  const view = app.viewportSize()!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(view.width);
  expect(box.y + box.height).toBeLessThanOrEqual(view.height);
  expect(await app.evaluate(() => [document.documentElement.scrollWidth - innerWidth, document.documentElement.scrollHeight - innerHeight])).toEqual([0, 0]);
  expect(await pop(app).evaluate((e) => [...e.querySelectorAll<HTMLElement>('.pk-scroll, .pk-eff')].filter((x) => x.scrollWidth > x.clientWidth).map((x) => x.className))).toEqual([]);
}

for (const size of [{ width: 1024, height: 768 }, { width: 1440, height: 900 }]) {
  test(`model_popover_start_screen (${size.width}): three columns, every level whole`, async ({ app, core }) => {
    fakeAgents(core);
    await app.setViewportSize(size);
    await startScreen(app, core);
    await landingChip(app).click();
    await threeColumns(app);
    for (const name of ['Favorites', 'Claude', 'Codex']) await expect(rail(app, name)).toBeVisible();
    const rows = levels(app).getByRole('menuitemradio');
    await expect(rows).toHaveText([/^Default/, /^Low/, /^Medium/, /^High/, /^Extra/, /^Max/]);
    await whole(rows);
    await uncut(app);
    await level(app, 'High').click();
    await expect(level(app, 'High')).toHaveAttribute('aria-checked', 'true');
    await expect(landingChip(app)).toContainText('High');
  });

  test(`model_popover_chat (${size.width}): the same three columns, every level whole`, async ({ app, core }) => {
    fakeAgents(core);
    await app.setViewportSize(size);
    start(core, '--model', 'opus', '--effort', 'high');
    await openWindow(app);
    await chip(app).click();
    await threeColumns(app);
    const rows = levels(app).getByRole('menuitemradio');
    await expect(rows).toHaveText([/^Low/, /^Medium/, /^High/, /^Extra/, /^Max/]);
    await expect(level(app, 'High')).toHaveAttribute('aria-checked', 'true');
    await whole(levels(app).locator('[role="menuitemradio"], [role="menuitemcheckbox"]'));
    await uncut(app);
  });
}

test('model_popover_search_and_favorites: search filters every agent; a star is kept in the Favorites tab', async ({ app, core }) => {
  fakeAgents(core);
  await startScreen(app, core);
  await landingChip(app).click();
  await rail(app, 'Favorites').click();
  await expect(models(app).getByRole('menuitemradio')).toHaveCount(0);
  await expect(pop(app)).toContainText('Star a model and it shows here.');
  await search(app).fill('son');
  await expect(models(app).getByRole('menuitemradio')).toHaveText([/Sonnet/]);
  await search(app).fill('codex');
  await expect(models(app).getByRole('menuitemradio').first()).toBeVisible();
  await expect(models(app).getByRole('menuitemradio', { name: 'Sonnet' })).toHaveCount(0);
  await search(app).fill('zzzz');
  await expect(pop(app)).toContainText('No matching models');
  await search(app).fill('');
  await rail(app, 'Claude').click();
  await models(app).getByRole('menuitemcheckbox', { name: 'Favorite Sonnet' }).click();
  await expect(models(app).getByRole('menuitemcheckbox', { name: 'Favorite Sonnet' })).toHaveAttribute('aria-checked', 'true');
  await app.reload();
  await landingChip(app).click();
  await rail(app, 'Favorites').click();
  await expect(models(app).getByRole('menuitemradio')).toHaveText([/Sonnet/]);
  await models(app).getByRole('menuitemcheckbox', { name: 'Favorite Sonnet' }).click();
  await expect(models(app).getByRole('menuitemradio')).toHaveCount(0);
});

test('model_popover_show_more: more than seven models fold behind Show more', async ({ app, core }) => {
  fakeAgents(core);
  await startScreen(app, core);
  await landingChip(app).click();
  await rail(app, 'Codex').click();
  await expect(models(app).getByRole('menuitemradio')).toHaveCount(7);
  await models(app).getByRole('menuitem', { name: 'Show more' }).click();
  expect(await models(app).getByRole('menuitemradio').count()).toBeGreaterThan(7);
  await models(app).getByRole('menuitem', { name: 'Show less' }).click();
  await expect(models(app).getByRole('menuitemradio')).toHaveCount(7);
});

test('model_popover_quick_keys: ⌘3 picks the third row and never jumps tabs; model and level go as one switch on close', async ({ app, core }) => {
  fakeAgents(core);
  core.shell(core.project('demo'), 'sh');
  const s = start(core, '--model', 'opus', '--effort', 'high');
  const sent = sentSwitches(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${s.id}"]`).click();
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await chip(app).click();
  await app.keyboard.press('Meta+Digit3');
  await expect(row(app, 'Sonnet')).toHaveAttribute('aria-checked', 'true');
  await expect(app.locator('.tab[aria-selected="true"]')).toHaveAttribute('data-tab', s.id);
  await level(app, 'Low').click();
  await expect(level(app, 'Low')).toHaveAttribute('aria-checked', 'true');
  expect(sent).toEqual([]);
  await app.keyboard.press('Escape');
  await expect(pop(app)).toHaveCount(0);
  await expect.poll(() => sent).toEqual([{ op: 'switch_model', id: s.id, model: 'sonnet', effort: 'low' }]);
});

test('model_popover_ime_and_escape: a composing Escape or Enter stays in the search box; plain Escape closes and returns focus', async ({ app, core }) => {
  fakeAgents(core);
  start(core, '--model', 'opus');
  const sent = sentSwitches(app);
  await openWindow(app);
  await chip(app).focus();
  await app.keyboard.press('Enter');
  await expect(row(app, 'Opus')).toBeFocused();
  await search(app).focus();
  await search(app).fill('son');
  for (const key of ['Escape', 'Enter'])
    await search(app).evaluate((e, k) => {
      const event = new KeyboardEvent('keydown', { key: k, code: k, bubbles: true, cancelable: true });
      Object.defineProperty(event, 'keyCode', { get: () => 229 });
      e.dispatchEvent(event);
    }, key);
  await expect(pop(app)).toBeVisible();
  await expect(row(app, 'Sonnet')).toHaveAttribute('aria-checked', 'false');
  await app.keyboard.press('Escape');
  await expect(pop(app)).toHaveCount(0);
  await expect(chip(app)).toBeFocused();
  expect(sent).toEqual([]);
});

for (const scheme of ['dark', 'light'] as const)
  test(`model_popover_contrast (${scheme}): every word reads at 4.5:1 at 1024px`, async ({ app, core }) => {
    fakeAgents(core);
    await app.emulateMedia({ colorScheme: scheme });
    await app.setViewportSize({ width: 1024, height: 768 });
    start(core, '--model', 'opus', '--effort', 'high');
    await openWindow(app);
    await chip(app).click();
    await threeColumns(app);
    await app.evaluate(() => {
      for (const e of document.body.children) if (!e.querySelector('.pk-pop') && !e.matches('.pk-pop')) (e as HTMLElement).style.visibility = 'hidden';
    });
    await models(app).getByRole('menuitemradio', { name: 'Haiku' }).hover();
    expect(await app.evaluate(lowContrast)).toEqual([]);
    await rail(app, 'Codex').click();
    expect(await app.evaluate(lowContrast)).toEqual([]);
  });

test('model_popover_pending_and_tooltip: the queued pill, its cancel button and the chip tooltip', async ({ app, core }) => {
  fakeAgents(core);
  const s = core.cli('session', 'start', '--kind', 'claude', '--project', core.project(LONG), '--label', 'claude', '--model', 'opus').session as { id: string };
  let pending: PendingSwitch | null = null;
  const replays = new Map<object, () => void>(); // one per socket: the window has more than one
  const again = () => replays.forEach((send) => send());
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m !== 'string' || (JSON.parse(m) as { event?: string }).event !== 'snapshot') return ws.send(m);
      const send = () => {
        const frame = JSON.parse(m) as { sessions?: (Session & { pending_switch?: PendingSwitch | null })[] };
        frame.sessions = frame.sessions?.map((x) => (x.id === s.id ? { ...x, pending_switch: pending } : x));
        ws.send(JSON.stringify(frame));
      };
      replays.set(ws, send);
      send();
    });
    ws.onClose(() => replays.delete(ws));
  });
  await openWindow(app);
  await expect(chip(app)).toContainText('Opus');
  pending = { model: 'sonnet', effort: null, state: 'queued', at: 1 };
  again();
  await expect(app.locator('.composer .pk-pend-t')).toHaveText('→ Sonnet · next turn');
  const x = (await app.locator('.composer .pk-x').boundingBox())!;
  expect(x.width).toBeGreaterThanOrEqual(24);
  expect(x.height).toBeGreaterThanOrEqual(24);
  // The short queued line takes its own width only: the project's name in the same row stays whole.
  const project = app.locator('.composer .chips .chip-t').filter({ hasText: LONG });
  await expect(project).toBeVisible();
  expect(await project.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  pending = { model: 'sonnet', effort: null, state: 'applying', at: 2 };
  again();
  await expect(chip(app)).toHaveAttribute('title', /Opus.*switching/);
});

test('model_popover_acp_names: an agent model with no listed name yet is written out, never as a raw id', async ({ app, core }) => {
  const name = 'popover-acp';
  fs.writeFileSync(agentsToml(core), tomlEntry(name, fakeAcp(core, name, `${name} 1.0`)));
  ownerOk(core, { op: 'acp_agent_grant', name, hash: (ownerOk(core, { op: 'acp_agent_status', name }) as { view: { hash: string } }).view.hash });
  ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('acp-name'), args: [name], model: null, effort: null, resume: null } });
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as { model?: string | null }[])[0]?.model).toBe('fast');
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'acp_agents') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'listing refused' } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app);
  await app.locator('.tab[data-tab]').first().click();
  await expect(chip(app)).toContainText('Fast');
  await expect(chip(app)).not.toContainText('fast');
});

test('model_popover_commits_before_a_send: a message sent, or a click outside, with the popover open switches first', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, '--model', 'opus');
  const frames: string[] = [];
  app.on('websocket', (ws) => ws.on('framesent', (f) => typeof f.payload === 'string' && frames.push(f.payload)));
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  const box = app.locator('.composer textarea');
  await box.fill('hello there');
  await box.focus();
  await chip(app).click(); // by pointer: the focus stays in the box
  await row(app, 'Sonnet').click();
  await expect(box).toBeFocused();
  expect(frames.filter((f) => f.includes('switch_model'))).toEqual([]);
  await app.keyboard.press('Enter');
  await expect(pop(app)).toHaveCount(0);
  await expect.poll(() => frames.filter((f) => f.includes('switch_model') || f.includes('hello there')).map((f) => (f.includes('switch_model') ? 'switch' : 'words'))[0]).toBe('switch');
  await expect.poll(() => frames.some((f) => f.includes('hello there'))).toBe(true);
  await expect(chip(app)).toContainText('Sonnet');
  await chip(app).click();
  await row(app, 'Haiku').click();
  await app.mouse.click(5, 5);
  await expect(pop(app)).toHaveCount(0);
  await expect.poll(() => frames.filter((f) => f.includes('switch_model')).length).toBe(2);
});

test('model_popover_closes_once: an outside press and a repeated Escape in one tick send one switch', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, '--model', 'opus');
  const sent = sentSwitches(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await chip(app).click();
  await row(app, 'Sonnet').click();
  // Synchronous: React has not re-rendered between the events, so a stale close would send the draft twice.
  await app.evaluate(() => {
    document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    for (const repeat of [false, true])
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', repeat, bubbles: true, cancelable: true }));
  });
  await expect(pop(app)).toHaveCount(0);
  await expect(chip(app)).toContainText('Sonnet');
  expect(sent).toHaveLength(1);
});

test('model_popover_shift_enter_newline: Shift+Enter in the composer keeps the popover open and the draft unsent', async ({ app, core }) => {
  fakeAgents(core);
  start(core, '--model', 'opus');
  const sent = sentSwitches(app);
  await openWindow(app);
  const box = app.locator('.composer textarea');
  await box.fill('hello');
  await box.focus();
  await chip(app).click();
  await row(app, 'Sonnet').click();
  await box.focus();
  await app.keyboard.press('Shift+Enter');
  await expect(box).toHaveValue('hello\n');
  await expect(pop(app)).toBeVisible();
  expect(sent).toEqual([]);
  await app.keyboard.press('Escape');
  await expect(pop(app)).toHaveCount(0);
  await expect.poll(() => sent.length).toBe(1);
});

test('model_popover_ime_arrow_down: ArrowDown while the search box composes keeps the focus there', async ({ app, core }) => {
  fakeAgents(core);
  start(core, '--model', 'opus');
  await openWindow(app);
  await chip(app).focus();
  await app.keyboard.press('Enter');
  await search(app).focus();
  await search(app).fill('son');
  await search(app).evaluate((e) => e.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', code: 'ArrowDown', isComposing: true, bubbles: true, cancelable: true })));
  await expect(search(app)).toBeFocused();
  await search(app).press('ArrowDown');
  await expect(search(app)).not.toBeFocused();
});
