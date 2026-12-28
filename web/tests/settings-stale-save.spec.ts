// A window that read a setting before another window changed it must not save its old copy over the newer value: the core
// compares the tag each save sends (sessions/tests/stale_save_tests.rs), and the page shows the newer value and says so.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page, WebSocketRoute } from '@playwright/test';
import { ownerOk } from './acp-fakes';
import { expect, openWindow, stripOnTop, test, type Core } from './fixtures';
import { mates } from './leader-990';
import { openLevels, openRouting, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type Features = Record<string, any>;
const features = (core: Core): Features => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features ?? {};
/** Another window, or the command line: a save of its own. */
const elsewhere = (core: Core, patch: Features) => ownerOk(core, { op: 'quit_settings', patch: { features: patch } });
const CHANGED = 'This setting was changed in another window.';
const LOADING = 'This setting is still loading. Try again.';

type Frame = { id: number; request?: { op: string; patch?: Record<string, any> }; response?: any };
const links = new WeakMap<Page, Awaited<ReturnType<typeof link>>>();
/** The window's link to the core: the settings saves it sent, and a hand on each frame. `toCore` and `toWindow` return false
 *  to keep a frame back (`release` sends the kept ones on), or an answer to give instead of the core. */
async function link(page: Page) {
  const asked = new Map<number, Frame['request']>();
  const l = {
    saves: [] as Record<string, any>[],
    toCore: (_f: Frame): boolean | object => true,
    other: (_f: Frame): true | object => true, // the requests that are not of the settings
    toWindow: (_f: Frame, _asked?: Frame['request']): boolean => true,
    kept: [] as (() => void)[],
    release: () => l.kept.splice(0).forEach((send) => send()),
    /** The kept frames never reach the core: each request gets this refusal, late. */
    refuse: (error: string) => (l.kept.splice(0), [...asked.keys()].forEach((id) => (asked.delete(id), l.ws!.send(JSON.stringify({ id, response: { Err: error } }))))),
    /** The connection breaks, and the window connects again by itself. */
    drop: async () => (l.kept.splice(0), asked.clear(), await l.ws!.close()),
    /** Every settings request has its answer: an edit made before that is refused, as the page still reads. */
    idle: async () => {
      await page.waitForTimeout(100); // a request of the last click is on its way to this route
      await expect.poll(() => asked.size).toBe(0);
    },
    ws: null as WebSocketRoute | null,
  };
  links.set(page, l);
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    l.ws = ws;
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      if (f?.request?.op !== 'quit_settings') {
        const go = f ? l.other(f) : true;
        return go === true ? server.send(m) : ws.send(JSON.stringify({ id: f!.id, response: go }));
      }
      asked.set(f.id, f.request);
      if (f.request.patch) l.saves.push(f.request.patch);
      const go = l.toCore(f);
      if (go === true) server.send(m);
      else if (go === false) l.kept.push(() => server.send(m));
      else (asked.delete(f.id), ws.send(JSON.stringify({ id: f.id, response: go })));
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      if (!f || !asked.has(f.id)) return ws.send(m);
      const pass = l.toWindow(f, asked.get(f.id));
      asked.delete(f.id);
      const out = JSON.stringify(f);
      if (pass) ws.send(out);
      else l.kept.push(() => ws.send(out));
    });
  });
  return l;
}
/** A second window of the same core. */
async function another(app: Page, core: Core) {
  const page = await app.context().newPage();
  await page.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
  return page;
}
const open = async (page: Page, id: string) => {
  const l = links.get(page) ?? (await link(page));
  await openWindow(page);
  await openSettings(page);
  await goPage(page, id);
  await l.idle();
  return page.locator('.spage > .sbody');
};
const openRouter = async (page: Page) => {
  await open(page, 'providers');
  await expect(page.locator('#s-accounts .psplit-loading')).toHaveCount(0);
  await page.locator('#s-accounts [role="option"][data-agent="__add__"]').click();
  await page.locator('#s-accounts [data-tile="openrouter"]').getByRole('button').click();
  return page.locator('#s-accounts').getByRole('group', { name: 'OpenRouter' });
};

const undoLine = (page: Page) => page.locator('footer.status .undoline');

test.beforeEach(({ core }) => {
  stripOnTop(core);
  core.shell(core.project('demo'), 'alpha');
});

test('stale_save_paid_use_stays_off: off in one window stays off when an older window changes the harness', async ({ app, core }) => {
  elsewhere(core, { 'team.overflow': { enabled: true, mode: 'per_day', per_run_micro_usd: 100_000, per_day_micro_usd: 1_000_000, harness: 'claude' } });
  const other = await another(app, core);
  const a = await openRouter(app);
  const b = await openRouter(other);
  await expect(b.getByRole('radio', { name: '$ per day' })).toHaveAttribute('aria-checked', 'true');
  await a.getByRole('radio', { name: 'Off', exact: true }).click();
  await expect.poll(() => features(core)['team.overflow'].enabled).toBe(false);
  await b.getByRole('radio', { name: 'Codex' }).click();
  await expect.soft(b.getByRole('alert')).toContainText(CHANGED);
  expect.soft(features(core)['team.overflow'].enabled, 'paid use').toBe(false);
  await expect(b.getByRole('radio', { name: 'Off', exact: true })).toHaveAttribute('aria-checked', 'true');
  expect(features(core)['team.overflow']).toMatchObject({ enabled: false, harness: 'claude' });
});

test('stale_save_paid_draft: a harness picked but not saved is dropped when another window turned paid use on', async ({ app, core }) => {
  const card = await openRouter(app);
  await card.getByRole('radio', { name: 'Codex' }).click();
  await card.getByRole('radio', { name: '$ per day' }).click();
  await card.getByRole('spinbutton', { name: '$ per run' }).fill('0.10');
  await card.getByRole('spinbutton', { name: '$ per day' }).fill('1.25');
  elsewhere(core, { 'team.overflow': { enabled: true, mode: 'per_day', per_run_micro_usd: 200_000, per_day_micro_usd: 2_000_000, harness: 'claude' } });
  await card.getByRole('button', { name: 'Save cap' }).click();
  await expect(card.getByRole('alert')).toContainText(CHANGED);
  await expect(card.getByRole('radio', { name: 'Claude Code' })).toHaveAttribute('aria-checked', 'true');
  // The next save of a limit keeps the stored harness, too.
  await card.getByRole('spinbutton', { name: '$ per day' }).fill('3');
  await card.getByRole('button', { name: 'Save cap' }).click();
  await expect.poll(() => features(core)['team.overflow'].per_day_micro_usd).toBe(3_000_000);
  expect(features(core)['team.overflow'].harness).toBe('claude');
});

test('stale_save_list: an older window does not take back a site that another window added, and the next edit works', async ({ app, core }) => {
  const other = await another(app, core);
  const a = await open(app, 'inapp-browser');
  const b = await open(other, 'inapp-browser');
  await expect(b.locator('[data-row="browserSites"]')).toContainText('No sites yet');
  const add = async (body: typeof a, host: string) => {
    await body.getByLabel('Site', { exact: true }).fill(host);
    await body.getByRole('button', { name: 'Add', exact: true }).click();
  };
  const hosts = () => [...new Set((features(core)['browser.site_permissions'] ?? []).map((s: { host: string }) => s.host))];
  await add(a, 'one.example');
  await expect.poll(hosts).toEqual(['one.example']);
  await add(b, 'two.example');
  await expect(b.locator('[data-row="browserSites"]').getByRole('alert')).toContainText(CHANGED);
  await expect(b.getByRole('list', { name: 'Site permissions' })).toContainText('one.example');
  expect(hosts()).toEqual(['one.example']);
  await add(b, 'two.example');
  await expect.poll(hosts).toEqual(['one.example', 'two.example']);
  await expect(b.locator('[data-row="browserSites"]').getByRole('alert')).toHaveCount(0);
});

test('stale_save_field: a refused home page shows the newer one, and leaving the field sends nothing again', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const home = body.getByLabel('Home page', { exact: true });
  await expect(home).toHaveValue('');
  await home.fill('mine.example');
  elsewhere(core, { 'browser.home_page': 'https://newer.example/' });
  await home.press('Enter');
  await expect(body.locator('[data-row="browserHome"]').getByRole('alert')).toContainText(CHANGED);
  await expect(home).toHaveValue('https://newer.example/');
  await home.blur();
  await app.waitForTimeout(300);
  expect(l.saves).toHaveLength(1);
  expect(features(core)['browser.home_page']).toBe('https://newer.example/');
});

test('stale_save_quick_edits: the second waits for the first and is saved, also when the core stores another form', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const zoom = body.getByLabel('Default zoom', { exact: true });
  await expect(zoom).toHaveValue('100');
  l.toWindow = (f, asked) => {
    if (!asked?.patch) return true;
    f.response.Ok.settings.features['browser.zoom'] += 1; // the stored form differs from the one sent
    return false;
  };
  const plus = body.getByRole('button', { name: /Default zoom/ }).last();
  await plus.click();
  await plus.click();
  await expect(zoom).toHaveValue('120');
  await expect.poll(() => l.kept.length).toBe(1);
  expect(l.saves, 'the second waits').toHaveLength(1);
  l.toWindow = () => true;
  l.release();
  await expect.poll(() => features(core)['browser.zoom']).toBe(120);
  expect(l.saves[1].expected['browser.zoom']).toMatch(/^[0-9a-f]{64}$/);
  await expect(zoom).toHaveValue('120');
  await expect(body.getByRole('alert')).toHaveCount(0);
});

test('stale_save_cancels_behind: a refused save takes the waiting one with it', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const zoom = body.getByLabel('Default zoom', { exact: true });
  await expect(zoom).toHaveValue('100');
  elsewhere(core, { 'browser.zoom': 200 });
  l.toCore = (f) => !f.request?.patch;
  const plus = body.getByRole('button', { name: /Default zoom/ }).last();
  await plus.click();
  await plus.click();
  await expect.poll(() => l.kept.length).toBe(1);
  l.toCore = () => true;
  l.release();
  await expect(body.locator('[data-row="browserZoom"]').getByRole('alert')).toContainText(CHANGED);
  await expect(zoom).toHaveValue('200');
  expect(l.saves).toHaveLength(1);
  expect(features(core)['browser.zoom']).toBe(200);
});

test('stale_save_before_first_read: an edit made before the value is in sends nothing', async ({ app, core }) => {
  elsewhere(core, { 'team.workers': { level_max: 'standard' } });
  const l = await link(app);
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'team');
  await goPage(app, 'general');
  l.toCore = () => false; // every read of the page waits
  const fold = await openRouting(app);
  const level = fold.getByRole('combobox', { name: 'Task size for workers' });
  await level.selectOption('deep');
  await expect(fold.getByRole('alert').filter({ hasText: LOADING })).toBeVisible();
  expect(l.saves).toEqual([]);
  l.toCore = () => true;
  l.release();
  await l.idle();
  await expect(fold.getByRole('alert')).toContainText(LOADING); // the choice was not saved, also after the read
  await level.selectOption('deep');
  await expect.poll(() => features(core)['team.workers']).toEqual({ level: 'deep', level_max: 'standard' });
  await expect(fold.getByRole('alert')).toHaveCount(0);
});

test('stale_save_loading_choice: a choice refused before the first read keeps its message when the read ends, until a choice is saved', async ({ app, core }) => {
  elsewhere(core, { 'team.levels': { claude: { deep: { model: 'opus', effort: 'low' } } } });
  const l = await link(app);
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'team');
  await l.idle();
  l.toCore = () => false; // every read of the table waits
  const levels = (await openLevels(app)).getByRole('region', { name: 'Levels', exact: true });
  await levels.getByRole('button', { name: 'Edit Levels', exact: true }).click();
  const model = levels.getByRole('combobox', { name: 'Light, Claude Model' });
  const was = await model.inputValue();
  await model.selectOption('sonnet');
  await expect(levels.getByRole('alert')).toContainText(LOADING);
  l.toCore = () => true;
  l.release();
  await l.idle();
  await expect(levels.getByRole('combobox', { name: 'Deep, Claude Effort' })).toHaveValue('low'); // the stored table is in
  // The choice is not on the page and not stored, and it is never saved later by itself: the page must still say so.
  await expect(model).toHaveValue(was);
  expect(l.saves).toEqual([]);
  await expect(levels.getByRole('alert')).toContainText(LOADING);
  await model.selectOption('sonnet');
  await expect.poll(() => features(core)['team.levels']?.claude?.light?.model).toBe('sonnet');
  expect(features(core)['team.levels'].claude.deep).toEqual({ model: 'opus', effort: 'low' }); // the stored choice stays
  await expect(levels.getByRole('alert')).toHaveCount(0);
});

test('stale_save_failed_reread: when the read after a refusal fails, the error stays with Try again', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const engine = body.getByLabel('Search engine', { exact: true });
  await expect(engine).toHaveValue('google');
  elsewhere(core, { 'browser.search_engine': 'kagi' });
  l.toCore = (f) => (f.request?.patch ? true : { Err: 'settings unreadable' });
  await engine.selectOption('bing');
  const row = body.locator('[data-row="browserEngine"]');
  await expect(row.getByRole('alert')).toContainText(CHANGED);
  const again = row.getByRole('button', { name: 'Try again' });
  await expect(again).toBeVisible();
  await engine.selectOption('duckduckgo');
  await expect(row.getByRole('alert')).toContainText(CHANGED);
  expect(l.saves, 'nothing is sent before a read worked').toHaveLength(1);
  l.toCore = () => true;
  await again.click();
  await expect(engine).toHaveValue('kagi');
  await expect(row.getByRole('alert')).toHaveCount(0);
  await engine.selectOption('bing');
  await expect.poll(() => features(core)['browser.search_engine']).toBe('bing');
});

test('stale_save_link_closes: the waiting edits end, and Try again reads after the link is back', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const zoom = body.getByLabel('Default zoom', { exact: true });
  await expect(zoom).toHaveValue('100');
  l.toCore = (f) => !f.request?.patch;
  const plus = body.getByRole('button', { name: /Default zoom/ }).last();
  await plus.click();
  await plus.click();
  await expect.poll(() => l.kept.length).toBe(1);
  l.kept.length = 0; // lost with the link
  l.toCore = () => true;
  await l.ws!.close();
  const row = body.locator('[data-row="browserZoom"]');
  await expect(row.getByRole('alert')).toContainText('Lost the connection');
  await expect(zoom).toHaveValue('100');
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await row.getByRole('button', { name: 'Try again' }).click();
  await expect(row.getByRole('alert')).toHaveCount(0);
  await plus.click();
  await expect.poll(() => features(core)['browser.zoom']).toBe(110);
  expect(l.saves).toHaveLength(2);
});

test('stale_save_reset: a refused reset offers no Undo, and Undo after a newer change is refused', async ({ app, core }) => {
  elsewhere(core, { 'browser.viewport': '1440x900' });
  const body = await open(app, 'inapp-browser');
  const size = body.getByLabel('Agent page size', { exact: true });
  const reset = body.getByRole('region', { name: 'Agent access' }).getByRole('button', { name: /^Reset .* to defaults$/ });
  const undo = undoLine(app);
  await expect(size).toHaveValue('1440x900');
  elsewhere(core, { 'browser.viewport': '1920x1080' });
  await reset.click();
  await expect(body.locator('[data-row="browserViewport"]').getByRole('alert')).toContainText(CHANGED);
  await expect(size).toHaveValue('1920x1080');
  await expect(undo).toHaveCount(0);
  // Saved: Undo puts it back.
  await reset.click();
  await expect.poll(() => features(core)['browser.viewport']).toBeUndefined();
  await expect(undo.getByRole('button')).toBeVisible();
  await app.keyboard.press('Meta+z');
  await expect.poll(() => features(core)['browser.viewport']).toBe('1920x1080');
  // Saved, then changed by another window: Undo leaves the newer value and says why.
  await reset.click();
  await expect.poll(() => features(core)['browser.viewport']).toBeUndefined();
  elsewhere(core, { 'browser.viewport': '1024x768' });
  await expect(undo.getByRole('button')).toBeVisible();
  await app.keyboard.press('Meta+z');
  await expect(undo).toContainText(`Could not undo: ${CHANGED}`);
  await expect(size).toHaveValue('1024x768');
  expect(features(core)['browser.viewport']).toBe('1024x768');
});

test('stale_save_window_reset: a reset of the window switch alone needs no save, and Undo puts it back after a newer page size', async ({ app, core }) => {
  const body = await open(app, 'inapp-browser');
  const pane = body.locator('[data-setting="browserShowPane"][role="switch"]');
  const size = body.getByLabel('Agent page size', { exact: true });
  const reset = body.getByRole('region', { name: 'Agent access' }).getByRole('button', { name: /^Reset .* to defaults$/ });
  await expect(size).toHaveValue('1280x800');
  await pane.click();
  await expect(pane).not.toBeChecked();
  elsewhere(core, { 'browser.viewport': '1440x900' });
  await reset.click();
  await expect(pane).toBeChecked();
  await expect(body.getByRole('alert')).toHaveCount(0);
  expect(features(core)['browser.viewport']).toBe('1440x900');
  // Both parts reset, then the page size changes elsewhere: Undo still puts the switch back.
  await pane.click();
  await size.selectOption('1920x1080'); // refused once: this window had not seen 1440x900
  await expect(size).toHaveValue('1440x900');
  await reset.click();
  await expect.poll(() => features(core)['browser.viewport']).toBeUndefined();
  await expect(pane).toBeChecked();
  elsewhere(core, { 'browser.viewport': '1024x768' });
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  await app.keyboard.press('Meta+z');
  await expect(undoLine(app)).toContainText(`Could not undo: ${CHANGED}`);
  await expect(pane).not.toBeChecked();
});

test('stale_save_levels_undo: Undo of a reset level table does not take back a newer table', async ({ app, core }) => {
  elsewhere(core, { 'team.levels': { claude: { light: { model: 'sonnet' } } } });
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'team');
  const table = (await openLevels(app)).getByRole('region', { name: 'Levels', exact: true });
  await table.getByRole('button', { name: 'Edit Levels', exact: true }).click();
  const light = table.getByRole('combobox', { name: 'Light, Claude Model' });
  await expect(light).toHaveValue('sonnet');
  await table.getByRole('button', { name: 'Reset Levels to defaults' }).click();
  await expect.poll(() => features(core)['team.levels']).toBeUndefined();
  elsewhere(core, { 'team.levels': { claude: { light: { model: 'opus' } } } });
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  await app.keyboard.press('Meta+z');
  await expect(table.getByRole('alert')).toContainText(CHANGED);
  await expect(light).toHaveValue('opus');
  expect(features(core)['team.levels']).toEqual({ claude: { light: { model: 'opus' } } });
});

test('stale_save_odd_value: a number that JavaScript cannot hold can be replaced', async ({ app, core }) => {
  core.run(['serve', 'stop']);
  const file = path.join(core.home, 'settings.json');
  const stored = JSON.parse(fs.readFileSync(file, 'utf8'));
  stored.features = { ...stored.features, 'git.auto_pull': 'NUMBER' };
  fs.writeFileSync(file, JSON.stringify(stored).replace('"NUMBER"', '9007199254740993'));
  await core.restart();
  const page = await another(app, core);
  const body = await open(page, 'git');
  const pull = body.locator('[data-setting="autoPull"]');
  await expect(pull).not.toBeChecked();
  await pull.click();
  await expect.poll(() => features(core)['git.auto_pull']).toBe(true);
  await expect(body.getByRole('alert')).toHaveCount(0);
});

test('stale_save_older_core: a core with no tags gets no comparison and still saves', async ({ app, core }) => {
  const l = await link(app);
  l.toWindow = (f) => (delete f.response.Ok?.settings?.feature_tags, true);
  const body = await open(app, 'inapp-browser');
  const engine = body.getByLabel('Search engine', { exact: true });
  await expect(engine).toHaveValue('google');
  await engine.selectOption('bing');
  await expect.poll(() => features(core)['browser.search_engine']).toBe('bing');
  expect(l.saves.every((patch) => !('expected' in patch))).toBe(true);
});

test('stale_save_codex_rule: the rule of the Codex resets shows its refusal', async ({ app, core }) => {
  const body = await open(app, 'usage');
  await app.locator('#s-usage [data-usage-modes] [role="tab"][data-mode="limits"]').click();
  await app.locator('#s-usage details.u5-quiet-prefs summary').click();
  await links.get(app)!.idle();
  const ask = body.locator('input[name="cxr-agent"]');
  await expect(ask.nth(1)).toBeChecked();
  elsewhere(core, { 'usage.codex_reset_agent': 'off' });
  await ask.nth(2).click();
  await expect(body.locator('[data-row="usage.codex_reset_agent"]').getByRole('alert')).toContainText(CHANGED);
  await expect(ask.nth(0)).toBeChecked();
  expect(features(core)['usage.codex_reset_agent']).toBe('off');
});

const codexRow = async (page: Page) => {
  const body = await open(page, 'usage');
  await page.locator('#s-usage [data-usage-modes] [role="tab"][data-mode="limits"]').click();
  await page.locator('#s-usage details.u5-quiet-prefs summary').click();
  await links.get(page)!.idle();
  return body.locator('[data-row="usage.codex_reset_agent"]');
};
const toDefaults = (body: Locator, section: string) => body.getByRole('region', { name: section }).getByRole('button', { name: /^Reset .* to defaults$/ });

test('stale_save_codex_reset: a reset that another window overtook saves none of its five settings', async ({ app, core }) => {
  elsewhere(core, { 'usage.codex_reset_agent': 'off', 'usage.codex_reset_weekly_only': false, 'usage.codex_reset_week_max': 5, 'usage.codex_reset_keep_last': false, 'usage.codex_reset_expiring': false });
  const l = await link(app);
  const row = await codexRow(app);
  const ask = row.locator('input[name="cxr-agent"]');
  await expect(ask.nth(0)).toBeChecked();
  elsewhere(core, { 'usage.codex_reset_agent': 'allow' });
  const theirs = features(core);
  const reset = row.getByRole('button', { name: /^Reset / }).first();
  await reset.click();
  await expect(row.getByRole('alert')).toHaveText(CHANGED);
  await expect(ask.nth(2)).toBeChecked();
  await app.waitForTimeout(300);
  expect(features(core), 'the policy is that of the other window').toEqual(theirs);
  expect(l.saves).toHaveLength(1);
  // The same reset on the policy that is now on the page: one save again.
  await reset.click();
  await expect.poll(() => Object.keys(features(core)).filter((k) => k.startsWith('usage.codex_reset_'))).toEqual([]);
  await expect(ask.nth(1)).toBeChecked();
  await expect(row.getByRole('alert')).toHaveCount(0);
  expect(l.saves).toHaveLength(2);
});

test('stale_save_codex_reset_rule: a mode that another window set counts, also when this window shows its default', async ({ app, core }) => {
  elsewhere(core, { 'usage.codex_reset_expiring': false });
  const l = await link(app);
  const row = await codexRow(app);
  const reset = row.getByRole('button', { name: /^Reset / }).first();
  await expect(reset).toBeVisible();
  elsewhere(core, { 'usage.codex_reset_agent': 'allow' });
  const theirs = features(core);
  await reset.click();
  await expect(row.getByRole('alert')).toHaveText(CHANGED);
  await expect(row.locator('input[name="cxr-agent"]').nth(2)).toBeChecked();
  await app.waitForTimeout(300);
  expect(features(core), 'the exception stays off under Allow').toEqual(theirs);
  expect(l.saves.map((patch) => patch.features)).toEqual([{ 'usage.codex_reset_expiring': null }]);
});

test('stale_save_section_reset: a reset of one changed setting sends that one, and its Undo touches no other', async ({ app, core }) => {
  elsewhere(core, { 'browser.search_engine': 'bing' });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const engine = body.getByLabel('Search engine', { exact: true });
  const reset = toDefaults(body, 'Browser defaults');
  await expect(engine).toHaveValue('bing');
  elsewhere(core, { 'browser.search_engine': 'kagi' });
  await reset.click();
  await expect(body.locator('[data-row="browserEngine"]').getByRole('alert')).toContainText(CHANGED);
  await expect(engine).toHaveValue('kagi');
  await app.waitForTimeout(300);
  await expect(undoLine(app), 'nothing was saved').toHaveCount(0);
  expect(l.saves.map((patch) => patch.features)).toEqual([{ 'browser.search_engine': null }]);
  await reset.click();
  await expect.poll(() => features(core)['browser.search_engine']).toBeUndefined();
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  elsewhere(core, { 'browser.zoom': 150 });
  await app.keyboard.press('Meta+z');
  await expect.poll(() => features(core)['browser.search_engine']).toBe('kagi');
  await expect(engine).toHaveValue('kagi');
  await app.waitForTimeout(300);
  await expect(undoLine(app).filter({ hasText: 'Could not undo' })).toHaveCount(0);
  await expect(body.getByRole('alert')).toHaveCount(0);
  expect(features(core)['browser.zoom']).toBe(150);
});

test('stale_save_section_reset_whole: several settings are reset and put back together, or not at all', async ({ app, core }) => {
  const mine = { 'browser.search_engine': 'bing', 'browser.zoom': 120, 'browser.user_agent': 'safari' };
  elsewhere(core, mine);
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const zoom = body.getByLabel('Default zoom', { exact: true });
  const reset = toDefaults(body, 'Browser defaults');
  await expect(zoom).toHaveValue('120');
  elsewhere(core, { 'browser.zoom': 200 });
  const theirs = features(core);
  await reset.click();
  await expect(body.locator('[data-row="browserZoom"]').getByRole('alert')).toContainText(CHANGED);
  await expect(zoom).toHaveValue('200');
  await app.waitForTimeout(300);
  expect(features(core)).toEqual(theirs);
  await expect(undoLine(app)).toHaveCount(0);
  const stored = () => Object.keys(mine).map((k) => features(core)[k]);
  await reset.click();
  await expect.poll(stored).toEqual([undefined, undefined, undefined]);
  await expect(body.getByRole('alert')).toHaveCount(0);
  // Undo of all three is one save, too: a newer value of one keeps all of them.
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  elsewhere(core, { 'browser.zoom': 90 });
  await app.keyboard.press('Meta+z');
  await expect(undoLine(app)).toContainText(`Could not undo: ${CHANGED}`);
  expect(stored()).toEqual([undefined, 90, undefined]);
  await l.idle();
  await reset.click();
  await expect.poll(stored).toEqual([undefined, undefined, undefined]);
  await expect(undoLine(app)).not.toContainText('Could not undo');
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  await app.keyboard.press('Meta+z');
  await expect.poll(stored).toEqual([undefined, 90, undefined]);
  expect(l.saves).toHaveLength(5);
});

test('stale_save_extensions_reset: the skill list and the switches are reset and put back in one save', async ({ app, core }) => {
  ownerOk(core, { op: 'quit_settings', patch: { orchestration: { enabled: false }, features: { 'extensions.enabled': [] } } });
  const l = await link(app);
  const body = await open(app, 'extensions');
  const orch = body.getByRole('switch', { name: 'Orchestration skill for new sessions' });
  const skill = body.locator('[data-row="ext:nunchiro"]').getByRole('switch');
  await expect(orch).not.toBeChecked();
  await toDefaults(body, 'Nunchiro defaults').click();
  await expect(orch).toBeChecked();
  await expect(skill).toBeChecked();
  expect(l.saves).toHaveLength(1);
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  elsewhere(core, { 'extensions.enabled': [] });
  await app.keyboard.press('Meta+z');
  await expect(undoLine(app)).toContainText(`Could not undo: ${CHANGED}`);
  await expect(skill).not.toBeChecked();
  await expect(orch, 'the switch stays with the list').toBeChecked();
  // Undo of a save that still stands puts both back.
  await orch.click();
  await expect(orch).not.toBeChecked();
  await toDefaults(body, 'Nunchiro defaults').click();
  await expect(orch).toBeChecked();
  await expect(undoLine(app)).not.toContainText('Could not undo');
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  await app.keyboard.press('Meta+z');
  await expect(orch).not.toBeChecked();
  await expect(skill).not.toBeChecked();
  await expect.poll(() => features(core)['extensions.enabled']).toEqual([]);
});

test('stale_save_extensions_reset_other: after a reset, and after its Undo, the switches are the stored ones', async ({ app, core }) => {
  const orchestration = (enabled: boolean) => ownerOk(core, { op: 'quit_settings', patch: { orchestration: { enabled } } });
  ownerOk(core, { op: 'quit_settings', patch: { orchestration: { enabled: true }, features: { 'extensions.enabled': [] } } });
  const l = await link(app);
  const body = await open(app, 'extensions');
  const orch = body.getByRole('switch', { name: 'Orchestration skill for new sessions' });
  const skill = body.locator('[data-row="ext:nunchiro"]').getByRole('switch');
  await expect(orch).toBeChecked();
  await expect(skill).not.toBeChecked();
  orchestration(false); // another window; the reset sends only the skill, as this page shows the switch as on
  await toDefaults(body, 'Nunchiro defaults').click();
  await expect(skill).toBeChecked();
  await expect(orch).not.toBeChecked();
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  await l.idle();
  orchestration(true);
  await app.keyboard.press('Meta+z');
  await expect(skill).not.toBeChecked();
  await expect(orch).toBeChecked();
});

test('stale_save_extensions_reset_lost: after a reset on a lost connection the switches are the stored ones, and Undo puts all back', async ({ app, core }) => {
  const off = () => ownerOk(core, { op: 'quit_settings', patch: { orchestration: { enabled: false }, features: { 'extensions.enabled': [] } } });
  const stored = () => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8'));
  off();
  const l = await link(app);
  const body = await open(app, 'extensions');
  const orch = body.getByRole('switch', { name: 'Orchestration skill for new sessions' });
  const skill = body.locator('[data-row="ext:nunchiro"]').getByRole('switch');
  const base = body.locator('.ext-base');
  await expect(orch).not.toBeChecked();
  // The core saves it and answers, and no read after that works.
  l.toCore = (f) => (f.request?.patch ? true : { Err: 'core disconnected' });
  await toDefaults(body, 'Nunchiro defaults').click();
  await expect.poll(() => stored().features['extensions.enabled']).toEqual(['nunchiro']);
  await l.idle();
  await expect(skill).toBeChecked();
  await expect(orch, 'the switch that was saved with the list').toBeChecked();
  await expect(undoLine(app).getByRole('button')).toBeVisible();
  await app.keyboard.press('Meta+z');
  await expect(orch).not.toBeChecked();
  await expect(skill).not.toBeChecked();
  expect(stored().orchestration.enabled).toBe(false);
  expect(stored().features['extensions.enabled']).toEqual([]);

  // The core saves it, and its answer is lost with the connection.
  l.toCore = () => true;
  l.toWindow = (_f, asked) => !asked?.patch;
  await toDefaults(body, 'Nunchiro defaults').click();
  await expect.poll(() => l.kept.length).toBe(1);
  l.toWindow = () => true;
  await l.drop();
  await expect(base.getByRole('button', { name: 'Try again' })).toBeVisible();
  await expect(orch, 'no switch in a state that nobody knows').toHaveCount(0);
  await expect(skill).toHaveCount(0);
  await expect(async () => {
    await base.getByRole('button', { name: 'Try again' }).click({ timeout: 1000 });
    await expect(orch).toBeChecked({ timeout: 1000 });
  }).toPass();
  await expect(skill).toBeChecked();
  await expect(body.getByRole('alert')).toHaveCount(0);
  await expect(toDefaults(body, 'Nunchiro defaults')).toHaveCount(0);
});

test('stale_save_late_field: text refused before the first read is not sent when the field is left', async ({ app, core }) => {
  const l = await link(app);
  await openWindow(app);
  await openSettings(app);
  l.toCore = () => false;
  await goPage(app, 'inapp-browser');
  const row = app.locator('[data-row="browserHome"]');
  const home = row.getByLabel('Home page', { exact: true });
  await home.fill('mine.example');
  await home.press('Enter');
  await expect(row.getByRole('alert')).toContainText(LOADING);
  elsewhere(core, { 'browser.home_page': 'https://newer.example/' });
  l.toCore = () => true;
  l.release();
  await l.idle();
  // The read worked, and the text is still not saved: its message stays with it.
  await expect(row.getByRole('alert')).toContainText(LOADING);
  await home.blur();
  await home.focus();
  await home.blur();
  await app.waitForTimeout(300);
  expect(l.saves).toEqual([]);
  // Enter asks again, but the page never showed the newer value: it is shown now, not replaced.
  await home.press('Enter');
  await expect(home).toHaveValue('https://newer.example/');
  await expect(row.getByRole('alert')).toContainText(CHANGED);
  expect(features(core)['browser.home_page']).toBe('https://newer.example/');
  await home.fill('mine.example');
  await home.press('Enter');
  await expect.poll(() => features(core)['browser.home_page']).toBe('https://mine.example/');
  await expect(row.getByRole('alert')).toHaveCount(0);
});

test('stale_save_text_loaded: a text refused before the first read is saved by Enter when nothing newer is stored', async ({ app, core }) => {
  const l = await link(app);
  await openWindow(app);
  await openSettings(app);
  l.toCore = () => false;
  await goPage(app, 'inapp-browser');
  const row = app.locator('[data-row="browserHome"]');
  const home = row.getByLabel('Home page', { exact: true });
  await home.fill('mine.example');
  await home.press('Enter');
  await expect(row.getByRole('alert')).toContainText(LOADING);
  l.toCore = () => true;
  l.release();
  await l.idle();
  await expect(row.getByRole('alert')).toContainText(LOADING);
  // The message is there for this text only as long as it is not saved.
  await home.fill('mine.example/a');
  await expect(row.getByRole('alert')).toContainText(LOADING);
  await home.press('Enter');
  await expect.poll(() => features(core)['browser.home_page']).toBe('https://mine.example/a');
  await expect(row.getByRole('alert')).toHaveCount(0);
});

test('stale_save_loading_read_fails: a first read that fails says so in place of "still loading", also after the text is given up', async ({ app, core }) => {
  const l = await link(app);
  await openWindow(app);
  await openSettings(app);
  l.toCore = () => false;
  await goPage(app, 'inapp-browser');
  const row = app.locator('[data-row="browserHome"]');
  const home = row.getByLabel('Home page', { exact: true });
  await home.fill('mine.example');
  await home.press('Enter');
  await expect(row.getByRole('alert')).toContainText(LOADING);
  l.refuse('settings unreadable');
  await expect(row.getByRole('alert')).toContainText('settings unreadable');
  await expect(row.getByRole('alert')).not.toContainText(LOADING);
  // The setting is still unread without the text: its error and Try again stay.
  await home.fill('');
  await home.press('Enter');
  await expect(row.getByRole('alert')).toContainText('settings unreadable');
  l.toCore = () => true;
  await row.getByRole('button', { name: 'Try again' }).click();
  await expect(row.getByRole('alert')).toHaveCount(0);
  await home.fill('mine.example');
  await home.press('Enter');
  await expect.poll(() => features(core)['browser.home_page']).toBe('https://mine.example/');
});

test('stale_save_loading_given_up: a text taken back before the first read ends leaves no message behind', async ({ app }) => {
  const l = await link(app);
  await openWindow(app);
  await openSettings(app);
  l.toCore = () => false;
  await goPage(app, 'inapp-browser');
  const row = app.locator('[data-row="browserHome"]');
  const home = row.getByLabel('Home page', { exact: true });
  await home.fill('mine.example');
  await home.press('Enter');
  await expect(row.getByRole('alert')).toContainText(LOADING);
  await home.fill('');
  await home.press('Enter');
  l.toCore = () => true;
  l.release();
  await l.idle();
  await expect(row.getByRole('alert')).toHaveCount(0);
  expect(l.saves).toEqual([]);
});

test('stale_save_text_second_enter: a refused text is not saved by a second Enter over a value that came later', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const refuse = (f: Frame) => (f.request?.patch ? { Err: 'settings unreadable' } : true);

  const home = body.getByLabel('Home page', { exact: true });
  const row = body.locator('[data-row="browserHome"]');
  elsewhere(core, { 'browser.home_page': 'https://newer.example/' });
  l.toCore = refuse;
  await home.fill('mine.example');
  await home.press('Enter');
  await expect(row.getByRole('alert')).toBeVisible();
  await l.idle();
  l.toCore = () => true;
  await home.press('Enter');
  await expect(home).toHaveValue('https://newer.example/');
  await expect(row.getByRole('alert')).toContainText(CHANGED);
  expect(features(core)['browser.home_page']).toBe('https://newer.example/');
});

test('stale_save_text_name_enter: a refused profile name is not saved by a second Enter over a name that came later', async ({ app, core }) => {
  const profiles = (...names: string[]) => ({ default: 'default', list: names.map((name, i) => ({ id: `p-${i}`, name })) });
  elsewhere(core, { 'browser.profiles': profiles('Work', 'Docs') });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const refuse = (f: Frame) => (f.request?.patch ? { Err: 'settings unreadable' } : true);
  const list = body.getByRole('region', { name: 'Browser profiles' });
  await body.getByRole('button', { name: 'Rename: Work' }).click();
  const name = body.getByLabel('New name for Work');
  l.toCore = refuse;
  await name.fill('Mine');
  elsewhere(core, { 'browser.profiles': profiles('Newer', 'Docs') });
  await name.press('Enter');
  await expect(list.getByRole('alert')).toBeVisible();
  await l.idle();
  l.toCore = () => true;
  const field = body.locator('[data-row="browserProfile-p-0"]').getByRole('textbox', { name: /^New name for / });
  await expect(field).toHaveValue('Mine');
  await field.press('Enter');
  await expect(body.getByRole('button', { name: 'Rename: Newer' })).toBeVisible();
  await expect(list.getByRole('alert')).toContainText(CHANGED);
  expect(features(core)['browser.profiles'].list[0].name).toBe('Newer');
});

test('stale_save_text_message_stays: another save in the same list does not take the message of a text that is not saved', async ({ app, core }) => {
  elsewhere(core, { 'browser.profiles': { default: 'default', list: [{ id: 'p-0', name: 'Work' }, { id: 'p-1', name: 'Docs' }] } });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const list = body.getByRole('region', { name: 'Browser profiles' });
  await body.getByRole('button', { name: 'Rename: Work' }).click();
  const name = body.getByLabel('New name for Work');
  l.toCore = (f) => (f.request?.patch ? { Err: 'settings unreadable' } : true);
  await name.fill('Mine');
  await name.press('Enter');
  await expect(list.getByRole('alert')).toBeVisible();
  await l.idle();
  l.toCore = () => true;
  await body.getByRole('button', { name: 'Make default: Docs' }).click();
  await expect.poll(() => features(core)['browser.profiles'].default).toBe('p-1');
  await l.idle();
  await expect(name).toHaveValue('Mine');
  await expect(list.getByRole('alert')).toBeVisible();
  // The page showed the name that this text replaces all the time: Enter saves it, and the other change stays.
  await name.press('Enter');
  await expect.poll(() => features(core)['browser.profiles'].list[0].name).toBe('Mine');
  expect(features(core)['browser.profiles'].default).toBe('p-1');
  await expect(list.getByRole('alert')).toHaveCount(0);
});

test('stale_save_text_same_name: a late failure of one profile name does not stop another profile from taking it', async ({ app, core }) => {
  const list = [{ id: 'p-0', name: 'Work' }, { id: 'p-1', name: 'Docs' }];
  elsewhere(core, { 'browser.profiles': { default: 'default', list } });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const names = () => features(core)['browser.profiles'].list.map((p: { name: string }) => p.name);
  const twice = async (from: [string, string], fail: () => void) => {
    l.toCore = (f) => !f.request?.patch;
    await body.getByRole('button', { name: `Rename: ${from[0]}` }).click();
    await body.getByLabel(`New name for ${from[0]}`).fill('Same');
    await body.getByLabel(`New name for ${from[0]}`).press('Enter');
    await expect.poll(() => l.kept.length).toBe(1);
    await body.getByRole('button', { name: `Rename: ${from[1]}` }).click();
    const second = body.getByLabel(`New name for ${from[1]}`);
    await second.fill('Same');
    l.toCore = () => true;
    fail();
    await l.idle();
    await expect(body.getByRole('region', { name: 'Browser profiles' }).getByRole('alert')).toBeVisible();
    await expect(second).toHaveValue('Same');
    await second.blur();
    await expect.poll(names).toEqual([from[0], 'Same']);
  };
  await twice(['Work', 'Docs'], () => l.refuse('settings unreadable'));
  // Refused because another window changed the list: this name is still the one that the page showed.
  elsewhere(core, { 'browser.profiles': { default: 'default', list } });
  await goPage(app, 'extensions');
  await goPage(app, 'inapp-browser');
  await l.idle();
  await twice(['Work', 'Docs'], () => {
    elsewhere(core, { 'browser.profiles': { default: 'p-0', list } });
    l.release();
  });
  expect(features(core)['browser.profiles'].default).toBe('p-0');
});

/** Two texts in one field, the second sent before the first has its answer. `second` says what becomes of it. */
const twoTexts = async (app: Page, l: Awaited<ReturnType<typeof link>>, field: Locator, [a, b]: [string, string]) => {
  l.toCore = (f) => !f.request?.patch;
  await field.fill(a);
  await field.press('Enter');
  await expect.poll(() => l.kept.length).toBe(1);
  await field.fill(b);
  await field.press('Enter');
  await app.waitForTimeout(100);
  expect(l.saves, 'the second waits for the first').toHaveLength(1);
};

test('stale_save_text_two_fails: the first of two texts is saved and the second fails: Enter sends the second again', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const home = body.getByLabel('Home page', { exact: true });
  const row = body.locator('[data-row="browserHome"]');
  await twoTexts(app, l, home, ['a.example', 'b.example']);
  l.toCore = (f) => (f.request?.patch ? { Err: 'settings unreadable' } : true);
  l.release();
  await expect(row.getByRole('alert')).toBeVisible();
  await l.idle();
  expect(features(core)['browser.home_page']).toBe('https://a.example/');
  await expect(home).toHaveValue('b.example');
  l.toCore = () => true;
  await home.press('Enter');
  await expect.poll(() => features(core)['browser.home_page']).toBe('https://b.example/');
  await expect(row.getByRole('alert')).toHaveCount(0);
});

test('stale_save_text_two_names: two names for one profile are both saved, and the field closes', async ({ app, core }) => {
  elsewhere(core, { 'browser.profiles': { default: 'default', list: [{ id: 'p-0', name: 'Work' }] } });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  await body.getByRole('button', { name: 'Rename: Work' }).click();
  const field = body.locator('[data-row="browserProfile-p-0"]').getByRole('textbox', { name: /^New name for / });
  await twoTexts(app, l, field, ['First', 'Second']);
  l.toCore = () => true;
  l.release();
  await expect.poll(() => features(core)['browser.profiles'].list[0].name).toBe('Second');
  await expect(body.getByRole('button', { name: 'Rename: Second' })).toBeVisible();
  await expect(field).toHaveCount(0);
});

test('stale_save_text_two_changed: the second of two texts is refused for a newer value, and that value shows', async ({ app, core }) => {
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const home = body.getByLabel('Home page', { exact: true });
  await twoTexts(app, l, home, ['a.example', 'b.example']);
  // The first is saved; before the second arrives, another window saves.
  l.toCore = (f) => (f.request?.patch && elsewhere(core, { 'browser.home_page': 'https://newer.example/' }), true);
  l.release();
  await expect(body.locator('[data-row="browserHome"]').getByRole('alert')).toContainText(CHANGED);
  await expect(home).toHaveValue('https://newer.example/');
  expect(features(core)['browser.home_page']).toBe('https://newer.example/');
});

test('stale_save_refused_field: a field that saves when it is left sends a refused text only after more typing', async ({ app, core }) => {
  elsewhere(core, { 'browser.profiles': { default: 'default', list: [{ id: 'p-work', name: 'Work' }] } });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const refuse = (f: Frame) => (f.request?.patch ? { Err: 'settings unreadable' } : true);
  const leave = async (field: Locator) => {
    await field.focus();
    await field.blur();
    await app.waitForTimeout(300);
  };
  const home = body.getByLabel('Home page', { exact: true });
  await expect(home).toHaveValue('');
  l.toCore = refuse;
  await home.fill('mine.example');
  await home.press('Enter');
  await expect(body.locator('[data-row="browserHome"]').getByRole('alert')).toBeVisible();
  l.toCore = () => true;
  await leave(home);
  expect(l.saves).toHaveLength(1);
  await home.fill('mine.example/start');
  await home.blur();
  await expect.poll(() => features(core)['browser.home_page']).toBe('https://mine.example/start');

  await body.getByRole('button', { name: 'Rename: Work' }).click();
  const name = body.getByLabel('New name for Work');
  l.toCore = refuse;
  await name.fill('Job');
  await name.press('Enter');
  await expect(body.getByRole('region', { name: 'Browser profiles' }).getByRole('alert')).toBeVisible();
  l.toCore = () => true;
  await leave(name);
  expect(l.saves).toHaveLength(3);
  await name.fill('Jobs');
  await name.blur();
  await expect.poll(() => features(core)['browser.profiles'].list[0].name).toBe('Jobs');

  await goPage(app, 'git');
  const root = body.locator('[data-setting="worktreeRoot"]');
  l.toCore = refuse;
  await root.fill('/tmp/trees');
  await root.press('Enter');
  await expect(body.locator('.git-root').getByRole('alert')).toBeVisible();
  l.toCore = () => true;
  await leave(root);
  expect(l.saves).toHaveLength(5);
  await root.press('Enter');
  await expect.poll(() => l.saves.length).toBe(6);
});

test('stale_save_own_reseal: the bot profiles wait until the core has renewed them', async ({ app, core }) => {
  mates(core, [{ id: 'alice', name: 'Alice' }]);
  const list = [{ id: 'p-work', name: 'Work' }, { id: 'p-docs', name: 'Docs' }];
  elsewhere(core, { 'browser.agent_default': 'sealed', 'browser.profiles': { default: 'default', list } });
  elsewhere(core, { 'browser.bot_profiles': { alice: { profile_id: 'p-work' } } });
  elsewhere(core, { 'browser.agent_default': 'built-in' });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const alice = body.getByLabel('Browser profile for Alice');
  const mode = body.getByRole('region', { name: 'Agent browsers' });
  await expect(alice).toHaveValue('p-work');
  await expect(alice).toBeEnabled();
  // A refused change brings them back.
  l.toCore = (f) => (f.request?.patch ? { Err: 'settings unreadable' } : true);
  await mode.getByRole('radio', { name: 'Sealed' }).click();
  await expect(mode.getByRole('radio', { name: 'Shared' })).toBeChecked();
  await expect(alice).toBeEnabled();
  await l.idle();
  // The core has stored the change, and its reply is on the way.
  l.toCore = () => true;
  l.toWindow = () => false;
  await mode.getByRole('radio', { name: 'Sealed' }).click();
  await expect.poll(() => l.kept.length).toBe(1);
  await expect(alice).toBeDisabled();
  l.release();
  await expect.poll(() => l.kept.length, 'the bindings are read again').toBe(1);
  await expect(alice).toBeDisabled();
  l.toWindow = () => true;
  l.release();
  await expect(alice).toBeEnabled();
  await alice.selectOption('p-docs');
  await expect.poll(() => features(core)['browser.bot_profiles'].alice.profile_id).toBe('p-docs');
  await expect(body.getByRole('alert').filter({ hasText: CHANGED })).toHaveCount(0);
  // A read that fails brings them back too, with Try again.
  await mode.getByRole('radio', { name: 'Shared' }).click();
  await expect.poll(() => features(core)['browser.agent_default']).toBe('built-in');
  await expect(alice).toBeEnabled();
  l.toCore = (f) => (f.request?.patch ? true : { Err: 'settings unreadable' });
  await mode.getByRole('radio', { name: 'Sealed' }).click();
  const bots = body.getByRole('region', { name: 'Bot profile bindings' });
  await expect(bots.getByRole('button', { name: 'Try again' })).toBeVisible();
  await expect(alice).toBeEnabled();
});

test('stale_save_late_reset: a slow reset and its Undo leave a newer choice of the window switch', async ({ app, core }) => {
  elsewhere(core, { 'browser.viewport': '1440x900' });
  const l = await link(app);
  const body = await open(app, 'inapp-browser');
  const pane = body.locator('[data-setting="browserShowPane"][role="switch"]');
  const size = body.getByLabel('Agent page size', { exact: true });
  const reset = toDefaults(body, 'Agent access');
  await expect(size).toHaveValue('1440x900');
  await expect(pane).toBeChecked();
  const slowly = async (meanwhile: () => Promise<void>) => {
    l.toWindow = (_f, asked) => !asked?.patch;
    await reset.click();
    await expect.poll(() => l.kept.length).toBe(1);
    await meanwhile();
    l.toWindow = () => true;
    l.release();
    await expect(undoLine(app).getByRole('button')).toBeVisible();
  };
  await slowly(() => pane.click());
  await expect(pane).not.toBeChecked();
  await undoLine(app).getByRole('button').click();
  await expect.poll(() => features(core)['browser.viewport']).toBe('1440x900');
  await expect(size).toHaveValue('1440x900');
  await expect(pane, 'the reset did not change it').not.toBeChecked();
  // Off at the reset, then on and off again: the last choice is off.
  await slowly(async () => {
    await pane.click();
    await expect(pane).toBeChecked();
    await pane.click();
  });
  await expect(pane).not.toBeChecked();
});

test('stale_save_row_goes: a refusal stays when the value that was read again hides its row', async ({ app, core }) => {
  elsewhere(core, { 'home.connectors_off': true, 'env.strip_secrets': false, 'env.keep_secrets': ['ONE_KEY'] });
  let body = await open(app, 'approvals');
  const row = body.locator('[data-row="legacyHomeConnectors"]');
  const clear = row.getByRole('button', { name: 'Clear legacy switch' });
  await expect(clear).toBeVisible();
  elsewhere(core, { 'home.connectors_off': false });
  await clear.click();
  await expect(clear).toHaveCount(0);
  await expect(row.getByRole('alert')).toContainText(CHANGED);

  await goPage(app, 'providers');
  body = app.locator('.spage > .sbody');
  const env = body.locator('.env-cache-bottom');
  const refused = env.getByRole('alert').filter({ hasText: CHANGED });
  await expect(env.locator('[data-setting="envKeepSecrets"]')).toHaveValue('ONE_KEY');
  elsewhere(core, { 'env.keep_secrets': null });
  await env.locator('.srow').filter({ has: app.locator('[data-setting="envKeepSecrets"]') }).getByRole('button', { name: /^Reset / }).click();
  await expect(refused).toBeVisible();
  await expect(env.locator('[data-setting="envKeepSecrets"]')).toHaveValue('');
  await app.waitForTimeout(300);
  await expect(refused).toBeVisible();
});

test('stale_save_two_errors: each of two errors in one place is shown, with its Try again', async ({ app, core }) => {
  const l = await link(app);
  // Extensions: the list of files fails, and the setting could not be read.
  l.other = (f) => (f.request?.op === 'extensions_list' ? { Err: 'list unreadable' } : true);
  await openWindow(app);
  await openSettings(app);
  l.toCore = () => ({ Err: 'settings unreadable' });
  await goPage(app, 'extensions');
  const page = app.locator('.ext-page');
  await expect(page.locator(':scope > [role="alert"]')).toHaveCount(2);
  l.toCore = () => true;
  await page.locator(':scope > [role="alert"]').getByRole('button', { name: 'Try again' }).click();
  await page.locator('.ext-base').getByRole('button', { name: 'Try again' }).click();
  const skill = page.locator('[data-row="ext:nunchiro"]').getByRole('switch');
  await expect(skill).toBeChecked();
  await skill.click();
  await expect.poll(() => features(core)['extensions.enabled']).toEqual([]);

  // Team: the pace setting could not be read again after its refusal, then the style is refused.
  await goPage(app, 'team');
  const style = app.getByRole('region', { name: 'Auto style' });
  const advanced = app.locator('[data-routing-advanced]');
  await advanced.locator('summary').click();
  const pace = advanced.getByRole('switch', { name: 'Learn my weekly use' });
  await expect(pace).toBeChecked();
  await expect(pace).toBeEnabled();
  elsewhere(core, { 'team.pace_learn': false, 'team.style': 'save' });
  l.toCore = (f) => (f.request?.patch ? true : { Err: 'settings unreadable' });
  await pace.click();
  await expect(advanced.getByRole('button', { name: 'Try again' })).toBeVisible();
  await expect(pace).toBeDisabled();
  l.toCore = () => true;
  await style.getByRole('radio', { name: 'One plan' }).click();
  await expect(style.getByRole('radio', { name: 'Save' })).toBeChecked();
  await advanced.getByRole('button', { name: 'Try again' }).click();
  await expect(pace).toBeEnabled();
  await expect(pace).not.toBeChecked();
  await expect(style.getByRole('alert')).toContainText(CHANGED);

  // Providers: a name that cannot be added stands beside the refusal of the one before.
  await goPage(app, 'providers');
  await app.locator('#s-accounts [role="option"][data-agent="claude"]').click();
  const models = app.locator('[data-detail-section="models"][data-agent="claude"]');
  const add = async (id: string) => {
    await models.getByLabel('Model ID', { exact: true }).fill(id);
    await models.getByRole('button', { name: 'Add', exact: true }).click();
  };
  await add('first-model');
  await expect(models).toContainText('first-model');
  elsewhere(core, { 'agents.custom_models': { claude: [{ id: 'their-model' }] } });
  await add('second-model');
  await expect(models.getByRole('alert')).toHaveText(CHANGED);
  await add('bad model');
  await expect(models.getByRole('alert')).toHaveCount(2);
  await expect(models.getByRole('alert').filter({ hasText: CHANGED })).toBeVisible();
});
