// Settings > Keyboard: the shortcuts of a linked Mac. The window tells its own core which shortcuts the user changed; the
// page reads the list of the other Mac and shows what differs; one press takes the whole set, with one Undo.
// The links are stood in for on the window's socket: no test connects to another Mac.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { DEFAULT_HINT_KEYS, type HintKeys } from '../src/hintLabels';
import { expect, openWindow, test, type Core } from './fixtures';
import { goPage } from './settings-nav';

const STORE = 'nunchiro.settings.v1';
type Bindings = Record<string, string[]>;
type Mac = { copy?: unknown; hints?: unknown; err?: string; state?: string; host?: string; hold?: Promise<void> };
type Req = { op: string; action?: { do?: string }; alias?: string; machine?: string; patch?: { features?: Record<string, unknown> }; inner?: unknown };

/** The linked Macs, changed by a test between two reads. Returns every request of the window. */
async function links(app: Page, macs: Record<string, Mac>, plugins: unknown[] = []) {
  const sent: Req[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((raw) => ws.send(raw));
    ws.onMessage(async (raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Req };
      const r = msg.request;
      if (r) sent.push(r);
      const reply = (response: unknown) => ws.send(JSON.stringify({ id: msg.id, response }));
      if (r?.op === 'machine_details') {
        // Like the core: a named Mac is answered alone.
        const machines = Object.entries(macs).filter(([machine]) => !r.alias || machine === r.alias).map(([machine, m]) => ({ machine, host: m.host ?? machine, user: null, port: null, keys: [], fingerprint: null, channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2 } }));
        return reply({ Ok: { type: 'machine_details', machines } });
      }
      if (r?.op === 'plugin' && r.action?.do === 'list' && plugins.length) return reply({ Ok: { type: 'plugins', plugins } });
      if (r?.op !== 'machine_settings') return server.send(raw);
      const m = macs[r.machine!]!;
      await m.hold;
      reply(m.err ? { Err: m.err } : { Ok: { type: 'quit_settings', settings: { features: { ...(m.copy === undefined ? {} : { 'window.bindings': m.copy }), ...(m.hints === undefined ? {} : { 'window.hints': m.hints }) } } } });
    });
  });
  return sent;
}
/** The window as Nunchiro.app draws it, under a window label. */
const desktop = (app: Page, label = 'main') =>
  app.addInitScript((l) => {
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: l }, currentWebview: { label: l, windowLabel: l } }, transformCallback: () => 0, unregisterCallback: () => {}, invoke: () => new Promise(() => {}) };
  }, label);
const store = (app: Page, value: unknown) => app.addInitScript(([k, v]) => localStorage.getItem(k!) === null && localStorage.setItem(k!, v!), [STORE, typeof value === 'string' ? value : JSON.stringify(value)]);
const stored = (app: Page) => app.evaluate((k) => JSON.parse(localStorage.getItem(k) ?? '{}').bindings ?? {}, STORE) as Promise<Bindings>;
/** Another window of the app saves its shortcuts: both share one store. */
const otherWindow = (app: Page, bindings: Bindings) => app.evaluate(([k, b]) => localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), bindings: b })), [STORE, bindings] as const);
const copyIn = (core: Core) => {
  const file = path.join(core.home, 'settings.json');
  return fs.existsSync(file) ? (JSON.parse(fs.readFileSync(file, 'utf8')).features?.['window.bindings'] as Bindings | undefined) : undefined;
};
const reports = (sent: Req[]) => sent.filter((r) => r.op === 'quit_settings' && r.patch?.features && 'window.bindings' in r.patch.features).map((r) => r.patch!.features!['window.bindings']);

async function keysPage(app: Page, core: Core) {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'Keyboard');
  await expect(app.locator('[data-keys-list]')).toBeVisible();
}
const card = (app: Page, mac = 'mini') => app.locator(`[data-mac="${mac}"]`);
const review = (app: Page, mac = 'mini') => card(app, mac).getByRole('button', { name: `Review, ${mac}` }).click();
const use = (app: Page, mac = 'mini') => card(app, mac).getByRole('button', { name: `Use the shortcuts of ${mac}` });
const line = (app: Page) => app.locator('.undoline');
const THREE = { 'sidebar.left.toggle': ['Meta+KeyE'], 'session.new': ['Meta+KeyY'], 'split.right': ['Alt+Meta+KeyD'] };

test('mac_keys_report: the window reports its changed shortcuts to its own core, and an empty set as empty', async ({ app, core }) => {
  await desktop(app);
  const sent = await links(app, {});
  await store(app, { bindings: { 'session.new': ['Meta+KeyY'], 'plugin.p.run': ['Meta+KeyU'] } });
  await keysPage(app, core);
  // A plugin command never leaves this Mac.
  await expect.poll(() => copyIn(core)).toEqual({ 'session.new': ['Meta+KeyY'] });
  await app.getByRole('button', { name: 'Reset all to defaults' }).click();
  await expect.poll(() => copyIn(core)).toEqual({});
  expect(reports(sent).at(-1)).toEqual({});
  // Too large for the core: the key goes, so the older list is not taken for this one.
  const many = Object.fromEntries(Array.from({ length: 200 }, (_, i) => [`unknown.command${i}`, ['Meta+KeyY']]));
  await app.evaluate(([k, b]) => localStorage.setItem(k as string, JSON.stringify({ bindings: b })), [STORE, many] as const);
  await app.reload();
  await expect.poll(() => copyIn(core)).toBeUndefined();
});

test('mac_keys_report_one_window: only the main window of the app reports', async ({ app, core }) => {
  await desktop(app, 'browser-1');
  const sent = await links(app, {});
  await store(app, { bindings: { 'session.new': ['Meta+KeyY'] } });
  await keysPage(app, core);
  await expect(app.locator('tr[data-command="session.new"] .ov')).toBeVisible();
  expect(reports(sent)).toEqual([]);
});

test('mac_keys_never_read_back: a reported copy never changes the shortcuts of its own window', async ({ app, core }) => {
  await desktop(app);
  const sent = await links(app, {});
  await store(app, { bindings: { 'session.new': ['Meta+KeyY'] } });
  await keysPage(app, core);
  await expect.poll(() => reports(sent).length).toBeGreaterThan(0);
  core.run(['serve', 'stop'], 10_000);
  const file = path.join(core.home, 'settings.json');
  const now = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({ ...now, features: { ...now.features, 'window.bindings': { 'session.new': ['Meta+KeyE'] } } }));
  await core.restart();
  // A fresh core writes a fresh window token: the window opens again with it.
  await app.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
  const before = reports(sent).length;
  await app.reload();
  await expect.poll(() => reports(sent).length).toBeGreaterThan(before);
  expect(await stored(app)).toEqual({ 'session.new': ['Meta+KeyY'] });
  await expect.poll(() => copyIn(core)).toEqual({ 'session.new': ['Meta+KeyY'] });
});

for (const [name, raw] of [['a store that is no JSON', '{'], ['shortcuts that are no map', JSON.stringify({ bindings: ['x'] })]] as const)
  test(`mac_keys_unread: settings that could not be read are not reported (${name})`, async ({ app, core }) => {
    await desktop(app);
    const sent = await links(app, {});
    await store(app, raw);
    await keysPage(app, core);
    // A change that the user makes after that is the user's own set again.
    await app.locator('tr[data-command="tab.close"] button.kedit').click();
    expect(reports(sent)).toEqual([]);
    await app.keyboard.press('Alt+Meta+KeyY');
    await app.keyboard.press('Enter');
    await expect.poll(() => reports(sent)).toEqual([{ 'tab.close': ['Alt+Meta+KeyY'] }]);
    // The way back to the defaults is the user's too, so it is told.
    await app.getByRole('button', { name: 'Reset all to defaults' }).click();
    await expect.poll(() => reports(sent)).toEqual([{ 'tab.close': ['Alt+Meta+KeyY'] }, {}]);
  });

test('mac_keys_rows: three different shortcuts show three rows, and nothing changes before the press', async ({ app, core }) => {
  const sent = await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await expect(card(app)).toContainText('3 shortcuts are different on mini');
  await expect(card(app).locator('[data-row]')).toHaveCount(0);
  await review(app);
  await expect(card(app).locator('[data-row]')).toHaveCount(3);
  await expect(card(app).locator('[data-row="sidebar.left.toggle"]')).toHaveText(/Now ⌘B or ◆ b→mini ⌘E/);
  // The arrow is quieter than the keys: the muted text colour.
  const arrow = card(app).locator('[data-row="sidebar.left.toggle"] .kmac-k > [aria-hidden]');
  expect(await arrow.evaluate((el) => getComputedStyle(el).color)).toBe(await arrow.evaluate((el) => getComputedStyle(el.parentElement!).color));
  expect(await stored(app)).toEqual({});
  // Only the read of the settings goes to the other Mac.
  expect(sent.filter((r) => r.op === 'machine_settings').map((r) => r.inner)).toEqual([{ op: 'quit_settings' }]);
  await card(app).getByRole('button', { name: 'Close, mini' }).click();
  await expect(card(app).locator('[data-row]')).toHaveCount(0);
  expect(await stored(app)).toEqual({});
});

test('mac_keys_nine: the nine tab keys are one row while they agree', async ({ app, core }) => {
  const nine = Object.fromEntries([1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => [`session.jump.${n}`, [`Alt+Meta+Digit${n}`]]));
  const macs: Record<string, Mac> = { mini: { copy: nine }, studio: { copy: { 'session.jump.1': ['prefix Digit1'] } } };
  await links(app, macs);
  await keysPage(app, core);
  await expect(card(app)).toContainText('1 shortcut is different on mini');
  await review(app);
  await expect(card(app).locator('[data-row="session.jump"]')).toContainText('⌥⌘1-9');
  // One tab alone is its own row.
  await review(app, 'studio');
  await expect(card(app, 'studio').locator('[data-row]')).toHaveCount(1);
  await expect(card(app, 'studio').locator('[data-row="session.jump.1"]')).toBeVisible();
});

test('mac_keys_apply_undo: the press takes the whole set and Undo brings the old one back', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  const own = { 'sidebar.left.toggle': ['Meta+KeyG'], 'tab.close': ['Alt+Meta+KeyW'], 'plugin.p.run': ['Meta+KeyU'], 'gone.command': ['Meta+KeyI'] };
  await store(app, { bindings: own });
  await keysPage(app, core);
  await review(app);
  // Changed only here: the row says before the press that the key goes back.
  await expect(card(app).locator('[data-row="tab.close"]')).toContainText('Changed only on this Mac. Your key goes back to the default.');
  await expect(card(app).locator('[data-row="tab.close"]')).toContainText('mini ⌘W (default)');
  await expect(card(app).locator('[data-row="sidebar.left.toggle"]')).toContainText('Changed on both Macs.');
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  // The own entries that the table does not name stay stored.
  expect(await stored(app)).toEqual({ ...THREE, 'plugin.p.run': ['Meta+KeyU'], 'gone.command': ['Meta+KeyI'] });
  await expect(card(app)).toHaveCount(0); // nothing is different any more
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(() => stored(app)).toEqual(own);
  await expect(card(app)).toContainText('4 shortcuts are different on mini');
});

const MOVED = 'The list changed. Nothing was applied. Check it again.';
test('mac_keys_moved: a list that changed before the press applies nothing and shows the new list', async ({ app, core }) => {
  const macs: Record<string, Mac> = { mini: { copy: THREE } };
  await links(app, macs);
  await keysPage(app, core);
  await review(app);
  macs.mini!.copy = { ...THREE, 'session.new': ['Shift+Meta+KeyY'] };
  await use(app).click();
  await expect(card(app).getByRole('alert')).toHaveText(MOVED);
  await expect(card(app).locator('[data-row="session.new"]')).toContainText('⇧⌘Y');
  await expect(use(app)).toBeFocused();
  expect(await stored(app)).toEqual({});
  // The new list is on the screen now, so the next press applies it.
  await use(app).click();
  await expect.poll(() => stored(app)).toEqual({ ...THREE, 'session.new': ['Shift+Meta+KeyY'] });
});

test('mac_keys_moved_machine: another Mac behind the same name applies nothing', async ({ app, core }) => {
  const macs: Record<string, Mac> = { mini: { copy: THREE } };
  await links(app, macs);
  await keysPage(app, core);
  await review(app);
  macs.mini!.host = 'other.local';
  await use(app).click();
  await expect(card(app).getByRole('alert')).toHaveText(MOVED);
  expect(await stored(app)).toEqual({});
});

test('mac_keys_moved_own: an own key that changed while the other Mac answered stays, and nothing is applied', async ({ app, core }) => {
  const macs: Record<string, Mac> = { mini: { copy: THREE } };
  const sent = await links(app, macs);
  await keysPage(app, core);
  await review(app);
  let answer = () => {};
  macs.mini!.hold = new Promise((r) => (answer = r));
  await use(app).click();
  await expect.poll(() => sent.filter((r) => r.op === 'machine_settings').length).toBe(2);
  await app.locator('tr[data-command="tab.close"] button.kedit').click();
  await app.keyboard.press('Alt+Meta+KeyW');
  await app.keyboard.press('Enter');
  await expect.poll(() => stored(app)).toEqual({ 'tab.close': ['Alt+Meta+KeyW'] });
  answer();
  await expect(card(app).getByRole('alert')).toHaveText(MOVED);
  expect(await stored(app)).toEqual({ 'tab.close': ['Alt+Meta+KeyW'] });
});

test('mac_keys_moved_window: a shortcut that another window saved while the other Mac answered stays', async ({ app, core }) => {
  const macs: Record<string, Mac> = { mini: { copy: THREE } };
  const sent = await links(app, macs);
  await keysPage(app, core);
  await review(app);
  let answer = () => {};
  macs.mini!.hold = new Promise((r) => (answer = r));
  await use(app).click();
  await expect.poll(() => sent.filter((r) => r.op === 'machine_settings').length).toBe(2);
  await otherWindow(app, { 'tab.close': ['Alt+Meta+KeyW'] });
  answer();
  await expect(card(app).getByRole('alert')).toHaveText(MOVED);
  await expect(line(app)).toHaveCount(0);
  expect(await stored(app)).toEqual({ 'tab.close': ['Alt+Meta+KeyW'] });
});

const TOO_LATE = 'Nothing was undone, because the shortcuts or hint letters changed after that.';
test('mac_keys_undo_window: Undo keeps a shortcut that another window saved after the press', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  await otherWindow(app, { ...THREE, 'tab.close': ['Alt+Meta+KeyW'] });
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect(line(app)).toHaveText(TOO_LATE);
  expect(await stored(app)).toEqual({ ...THREE, 'tab.close': ['Alt+Meta+KeyW'] });
});

/** Another window saves right after the next write of the settings by this one, before this one draws again. */
const otherWindowNext = (app: Page, bindings: Bindings) =>
  app.evaluate(([key, b]) => {
    const set = Storage.prototype.setItem;
    Storage.prototype.setItem = function (k, v) {
      set.call(this, k, v);
      if (k !== key) return;
      Storage.prototype.setItem = set;
      set.call(this, k, JSON.stringify({ ...JSON.parse(v), bindings: b }));
    };
  }, [STORE, bindings] as const);

test('mac_keys_second_write: a shortcut that another window saved directly after the press stays', async ({ app, core }) => {
  await desktop(app);
  const sent = await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await expect.poll(() => reports(sent).at(-1)).toEqual({});
  await review(app);
  const after = { ...THREE, 'tab.close': ['Alt+Meta+KeyW'] };
  await otherWindowNext(app, after);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  // The report leaves after the window has saved what it shows.
  await expect.poll(() => reports(sent).at(-1)).toEqual(THREE);
  expect(await stored(app)).toEqual(after);
});

test('mac_keys_second_write_undo: a shortcut that another window saved directly after Undo stays', async ({ app, core }) => {
  await desktop(app);
  const sent = await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  await expect.poll(() => reports(sent).at(-1)).toEqual(THREE);
  await otherWindowNext(app, { 'tab.close': ['Alt+Meta+KeyW'] });
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(() => reports(sent).at(-1)).toEqual({});
  expect(await stored(app)).toEqual({ 'tab.close': ['Alt+Meta+KeyW'] });
});

test('settings_failed_write_again: settings that the storage did not take are written at the next save', async ({ app, core }) => {
  await links(app, {});
  await keysPage(app, core);
  const page = await app.evaluate((k) => {
    const w = window as unknown as { __set: Storage['setItem'] };
    w.__set = Storage.prototype.setItem;
    Storage.prototype.setItem = () => { throw new Error('full'); };
    return JSON.parse(localStorage.getItem(k)!).settingsPage as string;
  }, STORE);
  const row = app.locator('tr[data-command="tab.close"]');
  await row.locator('button.kedit').click();
  await app.keyboard.press('Alt+Meta+KeyW');
  await app.keyboard.press('Enter');
  await expect(row).toContainText('⌥⌘W');
  expect(await stored(app)).toEqual({});
  // The same settings once more: a note that names the page that is already open.
  await app.evaluate((p) => {
    Storage.prototype.setItem = (window as unknown as { __set: Storage['setItem'] }).__set;
    window.dispatchEvent(new CustomEvent('nunchiro:settings.field', { detail: { page: p, key: 'keys' } }));
  }, page);
  await expect.poll(() => stored(app)).toEqual({ 'tab.close': ['Alt+Meta+KeyW'] });
});

/** The storage takes the settings, but not their backup: it is full. */
const noBackup = (app: Page) =>
  app.evaluate((key) => {
    const set = Storage.prototype.setItem;
    Storage.prototype.setItem = function (k, v) {
      if (k === key) throw new Error('full');
      set.call(this, k, v);
    };
  }, `${STORE}.lastgood`);

test('mac_keys_no_backup_undo: Undo brings the old shortcuts back when the backup could not be written', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  await noBackup(app);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  expect(await stored(app)).toEqual(THREE);
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect(app.locator('tr[data-command="session.new"] .ov')).toHaveCount(0);
  await expect.poll(() => stored(app)).toEqual({});
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  expect(await stored(app)).toEqual({});
});

test('mac_keys_no_backup_window: without a backup, a shortcut that another window saved directly after the press stays too', async ({ app, core }) => {
  await desktop(app);
  const sent = await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  const after = { ...THREE, 'tab.close': ['Alt+Meta+KeyW'] };
  await noBackup(app);
  await otherWindowNext(app, after);
  await use(app).click();
  await expect.poll(() => reports(sent).at(-1)).toEqual(THREE);
  expect(await stored(app)).toEqual(after);
});

test('mac_keys_failed_then_back: after a failed write, the set of the last good write is written again', async ({ app, core }) => {
  await links(app, { mini: { copy: {} } });
  await keysPage(app, core);
  const own = { 'tab.close': ['Alt+Meta+KeyW'] };
  await app.evaluate(() => {
    const w = window as unknown as { __set: Storage['setItem'] };
    w.__set = Storage.prototype.setItem;
    Storage.prototype.setItem = () => { throw new Error('full'); };
  });
  const row = app.locator('tr[data-command="tab.close"]');
  await row.locator('button.kedit').click();
  await app.keyboard.press('Alt+Meta+KeyW');
  await app.keyboard.press('Enter');
  await expect(row).toContainText('⌥⌘W');
  expect(await stored(app)).toEqual({});
  await app.evaluate(() => void (Storage.prototype.setItem = (window as unknown as { __set: Storage['setItem'] }).__set));
  // Another window stores the same set, so the press finds the store as this window shows it.
  await otherWindow(app, own);
  await review(app);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  await expect.poll(() => stored(app)).toEqual({});
});

test('mac_keys_undo_plugin: Undo does not take a key that a plugin got after the press', async ({ app, core }) => {
  const plugins: unknown[] = [{ id: 'other', on: false }];
  await links(app, { mini: { copy: THREE } }, plugins);
  await store(app, { bindings: { 'tab.close': ['Alt+Meta+KeyU'] } });
  await keysPage(app, core);
  await review(app);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  plugins.push({ id: 'p', on: true, state: 'approved', plugin: { name: 'P', command: [{ name: 'run', title: 'Run P' }], keybinding: [{ key: 'Alt+Meta+KeyU', command: 'run' }], status: [{ name: 'on', text: 'P is on' }] } });
  // The window reads the plugins again when it comes back into focus; the status item says that it has.
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(app.locator('footer.status [data-plugin-status="p.on"]')).toBeVisible();
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect(line(app)).toHaveText(TOO_LATE);
  expect(await stored(app)).toEqual(THREE);
});

test('mac_keys_undo_late: Undo after a later edit changes nothing', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  await app.locator('tr[data-command="tab.close"] button.kedit').click();
  await app.keyboard.press('Alt+Meta+KeyW');
  await app.keyboard.press('Enter');
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect(line(app)).toHaveText(TOO_LATE);
  expect(await stored(app)).toEqual({ ...THREE, 'tab.close': ['Alt+Meta+KeyW'] });
});

/** The storage takes nothing while this is on. */
const full = (app: Page, on: boolean) =>
  app.evaluate((stop) => {
    const w = window as unknown as { __set?: Storage['setItem'] };
    w.__set ??= Storage.prototype.setItem;
    Storage.prototype.setItem = stop ? () => { throw new Error('full'); } : w.__set;
  }, on);

test('mac_keys_failed_save: a failed save is said, at the press and at Undo', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  await full(app, true);
  await use(app).click();
  await expect(card(app).getByRole('alert')).toHaveText('Nothing was saved. Your shortcuts did not change.');
  await expect(line(app)).toHaveCount(0);
  await expect(app.locator('tr[data-command="session.new"] .ov')).toHaveCount(0);
  await full(app, false);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  await full(app, true);
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect(line(app)).toHaveText('Could not undo: nothing was saved.');
  await expect(app.locator('tr[data-command="session.new"] .ov')).toBeVisible();
  expect(await stored(app)).toEqual(THREE);
});

test('mac_keys_refused: a set that cannot be used shows its line and no button', async ({ app, core }) => {
  await links(app, {
    mini: { copy: { 'sidebar.left.toggle': ['Meta+KeyE'], 'session.new': ['Meta+KeyE'] } },
    studio: { copy: { 'sidebar.left.toggle': ['Control+KeyC'] } },
    laptop: { copy: { 'session.new': ['Meta+KeyY'], 'no.such': ['Meta+KeyO'] } },
    bare: { copy: { 'session.new': ['Meta+KeyY'], prefix: [] } },
  });
  await keysPage(app, core);
  await review(app);
  await expect(card(app)).toContainText('These shortcuts cannot be used here: ⌘E would run two commands. Set them by hand.');
  await expect(use(app)).toHaveCount(0);
  await review(app, 'studio');
  await expect(card(app, 'studio')).toContainText('These shortcuts cannot be used here: ⌃C is not allowed. Set them by hand.');
  await expect(use(app, 'studio')).toHaveCount(0);
  await review(app, 'laptop');
  await expect(card(app, 'laptop')).toContainText('1 shortcut is for a command that this Mac does not have.');
  await expect(use(app, 'laptop')).toBeVisible();
  await review(app, 'bare');
  await expect(card(app, 'bare')).toContainText('These shortcuts cannot be used here: the prefix would have no key. Set them by hand.');
  await expect(use(app, 'bare')).toHaveCount(0);
});

test('mac_keys_no_list: an offline Mac, a Read only link and a missing copy each show their line and no button', async ({ app, core }) => {
  const says: [string, Mac, string][] = [
    ['down', { state: 'down' }, 'down is not connected. Its shortcuts are not compared.'],
    ['gone', { err: 'offline: gone is unreachable' }, 'gone is not connected. Its shortcuts are not compared.'],
    ['read', { err: 'read_only_link: The link to read is Read only.' }, 'The link with read is Read only. Shortcuts are not compared.'],
    ['unsure', { err: 'machine-meta.v2.json cannot be read' }, 'Nunchiro cannot check the link with unsure. Shortcuts are not compared.'],
    ['planted', { copy: ['x'] }, 'These shortcuts cannot be used here: the list from planted cannot be read.'],
    ['empty', {}, 'No shortcuts from empty yet. Open Nunchiro there.'],
    ['old', { err: 'unsupported_version: old runs an older Nunchiro' }, 'old and this Mac cannot compare shortcuts yet. Update Nunchiro on old.'],
    ['same', { copy: {} }, ''],
  ];
  const sent = await links(app, Object.fromEntries(says.map(([mac, m]) => [mac, m])));
  await keysPage(app, core);
  for (const [mac, , text] of says) {
    if (text) await expect(card(app, mac)).toHaveText(text);
    await expect(card(app, mac).getByRole('button')).toHaveCount(0);
  }
  await expect(card(app, 'same')).toHaveCount(0);
  // A Mac that is not connected is not asked.
  expect(sent.some((r) => r.op === 'machine_settings' && r.machine === 'down')).toBe(false);
});

// The hint letters go with the shortcuts: the same card, list, press and Undo.
const letters = (alphabet: string, kinds: Partial<HintKeys['kinds']> = {}): HintKeys => ({ kinds: { ...DEFAULT_HINT_KEYS.kinds, ...kinds }, alphabet: [...alphabet] });
const MINE = letters('fjdkslaghru');
const THEIRS = letters('jkluiopnm', { tab: 'y' });
const storedHints = (app: Page) => app.evaluate((k) => JSON.parse(localStorage.getItem(k) ?? '{}').hintKeys, STORE) as Promise<HintKeys>;
const setHints = (app: Page, hintKeys: HintKeys) => app.evaluate(([k, h]) => localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), hintKeys: h })), [STORE, hintKeys] as const);
const hintRow = (app: Page, mac = 'mini') => card(app, mac).locator('[data-row="hintKeys"]');

test('mac_hints_report: own hint letters are reported, and the default ones take the copy away', async ({ app, core }) => {
  await desktop(app);
  await links(app, {});
  await store(app, { bindings: { 'session.new': ['Meta+KeyY'] }, hintKeys: MINE });
  await keysPage(app, core);
  const copy = () => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features as Record<string, unknown>;
  await expect.poll(() => copy()['window.hints']).toEqual(MINE);
  await setHints(app, DEFAULT_HINT_KEYS);
  await app.reload();
  await expect.poll(() => copy()['window.hints']).toBeUndefined();
  expect(copy()['window.bindings']).toEqual({ 'session.new': ['Meta+KeyY'] });
});

test('mac_hints_apply_undo: one press takes the shortcuts and the hint letters, and one Undo brings both back', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE, hints: THEIRS } });
  await store(app, { bindings: { 'tab.close': ['Alt+Meta+KeyW'] }, hintKeys: MINE });
  await keysPage(app, core);
  await expect(card(app)).toContainText('4 shortcuts are different on mini');
  await expect(card(app)).toContainText('The hint letters are different on mini');
  await review(app);
  await expect(card(app).locator('[data-row]')).toHaveCount(5);
  await expect(hintRow(app)).toHaveText(/^Hint lettersChanged on both Macs\.Now fjdkslaghru\s*Tabs t→mini jkluiopnm\s*Tabs y$/);
  expect(await storedHints(app)).toEqual(MINE);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  expect(await stored(app)).toEqual(THREE);
  expect(await storedHints(app)).toEqual(THEIRS);
  await expect(card(app)).toHaveCount(0);
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(() => stored(app)).toEqual({ 'tab.close': ['Alt+Meta+KeyW'] });
  expect(await storedHints(app)).toEqual(MINE);
  await expect(card(app)).toContainText('The hint letters are different on mini');
});

test('mac_hints_only: hint letters alone are a difference, and the press leaves the shortcuts as they are', async ({ app, core }) => {
  const own = { 'session.new': ['Meta+KeyY'], 'plugin.p.run': ['Meta+KeyU'] };
  await links(app, { mini: { copy: { 'session.new': ['Meta+KeyY'] }, hints: THEIRS } });
  await store(app, { bindings: own });
  await keysPage(app, core);
  await expect(card(app)).toHaveText('The hint letters are different on miniReview');
  await review(app);
  await expect(card(app).locator('[data-row]')).toHaveCount(1);
  // The letters here are the default, so nothing of the user goes away.
  await expect(hintRow(app)).not.toContainText('Changed');
  await use(app).click();
  await expect.poll(() => storedHints(app)).toEqual(THEIRS);
  expect(await stored(app)).toEqual(own);
});

test('mac_hints_not_offered: the default, a refused value and an older Nunchiro show no row, and the press keeps the own letters', async ({ app, core }) => {
  const bad: [string, unknown][] = [
    ['older', undefined],
    ['default', DEFAULT_HINT_KEYS],
    ['text', 'jkluiop'],
    ['one', letters('j')],
    ['twice', letters('jkljk')],
    ['kinds', letters('jkluiop', { tab: 'l', left: 'l' })],
    ['long', { ...THEIRS, alphabet: ['jk', 'l', 'u'] }],
    ['more', { ...THEIRS, kinds: { ...THEIRS.kinds, extra: 'x' } }],
  ];
  await links(app, { ...Object.fromEntries(bad.map(([mac, hints]) => [mac, { copy: {}, hints }])), mini: { copy: THREE }, good: { copy: {}, hints: THEIRS } });
  await store(app, { hintKeys: MINE });
  await keysPage(app, core);
  await expect(card(app, 'good')).toContainText('The hint letters are different on good');
  for (const [mac] of bad) await expect(card(app, mac)).toHaveCount(0);
  await expect(card(app)).toContainText('3 shortcuts are different on mini');
  await expect(card(app)).not.toContainText('hint letters');
  await review(app);
  await use(app).click();
  await expect.poll(() => stored(app)).toEqual(THREE);
  expect(await storedHints(app)).toEqual(MINE);
});

test('mac_hints_moved: hint letters that changed before the press apply nothing', async ({ app, core }) => {
  const macs: Record<string, Mac> = { mini: { copy: THREE, hints: THEIRS } };
  const sent = await links(app, macs);
  await keysPage(app, core);
  await review(app);
  macs.mini!.hints = letters('jkluiop');
  await use(app).click();
  await expect(card(app).getByRole('alert')).toHaveText(MOVED);
  await expect(hintRow(app)).toContainText('mini jkluiop');
  expect(await stored(app)).toEqual({});
  expect(await storedHints(app)).toEqual(DEFAULT_HINT_KEYS);
  // Another window saved other letters here: they stay.
  await setHints(app, MINE);
  await use(app).click();
  await expect.poll(() => sent.filter((r) => r.op === 'machine_settings').length).toBe(3);
  await app.waitForTimeout(300); // the answer changes nothing on the page, so there is nothing to wait for
  await expect(card(app).getByRole('alert')).toHaveText(MOVED);
  await expect(line(app)).toHaveCount(0);
  expect(await storedHints(app)).toEqual(MINE);
});

test('mac_hints_undo_late: Undo keeps hint letters that another window saved after the press', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE, hints: THEIRS } });
  await keysPage(app, core);
  await review(app);
  await use(app).click();
  await expect.poll(() => storedHints(app)).toEqual(THEIRS);
  await setHints(app, MINE);
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect(line(app)).toHaveText(TOO_LATE);
  expect(await storedHints(app)).toEqual(MINE);
  expect(await stored(app)).toEqual(THREE);
});

for (const [name, own, theirs, after, row] of [
  ['letters', MINE, letters(DEFAULT_HINT_KEYS.alphabet.join(''), { tab: 'y' }), letters('fjdkslaghru', { tab: 'y' }), 'Now Tabs t→mini Tabs y'],
  ['kind keys', letters(DEFAULT_HINT_KEYS.alphabet.join(''), { tab: 'y' }), letters('jkluiopnm'), letters('jkluiopnm', { tab: 'y' }), `Now ${DEFAULT_HINT_KEYS.alphabet.join('')}→mini jkluiopnm`],
] as const)
  test(`mac_hints_apart: own ${name} stay when the other Mac has the default of them`, async ({ app, core }) => {
    await links(app, { mini: { copy: {}, hints: theirs } });
    await store(app, { hintKeys: own });
    await keysPage(app, core);
    await review(app);
    // Only what the press changes is in the row, and that part is the default here.
    await expect(hintRow(app)).toHaveText(`Hint letters${row}`);
    await use(app).click();
    await expect.poll(() => storedHints(app)).toEqual(after);
    await expect(card(app)).toHaveCount(0);
    await line(app).getByRole('button', { name: /Undo/ }).click();
    await expect.poll(() => storedHints(app)).toEqual(own);
  });

test('mac_hints_few: own letters that the kind keys of the other Mac use up are said, and neither is taken', async ({ app, core }) => {
  const own = letters('jkl');
  const theirs = letters(DEFAULT_HINT_KEYS.alphabet.join(''), { project: 'j', session: 'k' });
  await links(app, { mini: { copy: THREE, hints: theirs }, studio: { copy: {}, hints: theirs } });
  await store(app, { hintKeys: own });
  await keysPage(app, core);
  for (const mac of ['mini', 'studio']) {
    await review(app, mac);
    await expect(hintRow(app, mac)).toContainText('The project and session keys leave fewer than two keys for labels: add more keys to the alphabet.');
  }
  // Without another difference there is nothing to take.
  await expect(use(app, 'studio')).toHaveCount(0);
  await use(app).click();
  await expect.poll(() => stored(app)).toEqual(THREE);
  expect(await storedHints(app)).toEqual(own);
});

test('mac_hints_without_shortcuts: hint letters are compared when the other Mac could not tell its shortcuts', async ({ app, core }) => {
  const own = { 'session.new': ['Meta+KeyY'] };
  await links(app, { mini: { hints: THEIRS }, plain: { hints: DEFAULT_HINT_KEYS } });
  await store(app, { bindings: own });
  await keysPage(app, core);
  await expect(card(app, 'plain')).toHaveText('No shortcuts from plain yet. Open Nunchiro there.');
  await expect(card(app)).toHaveText('The hint letters are different on miniReview');
  await review(app);
  await expect(card(app).locator('[data-row]')).toHaveCount(1);
  await use(app).click();
  await expect.poll(() => storedHints(app)).toEqual(THEIRS);
  expect(await stored(app)).toEqual(own);
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(() => storedHints(app)).toEqual(DEFAULT_HINT_KEYS);
  expect(await stored(app)).toEqual(own);
});

const size = (app: Page) => app.evaluate((k) => JSON.parse(localStorage.getItem(k) ?? '{}').termFontSize as number, STORE);
const setSize = (app: Page, n: number) => app.evaluate(([k, v]) => localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), termFontSize: v })), [STORE, n] as const);
for (const [name, mini] of [['shortcuts', { copy: THREE }], ['hint letters', { copy: {}, hints: THEIRS }]] as [string, Mac][])
  test(`mac_keys_other_settings: the press and Undo keep another setting that another window saved (${name})`, async ({ app, core }) => {
    const set = async () => [await stored(app), await storedHints(app)];
    await links(app, { mini });
    await keysPage(app, core);
    await review(app);
    await setSize(app, 15);
    await use(app).click();
    await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
    await app.waitForTimeout(300); // the window saves once more after it has drawn; nothing on the page says so
    expect(await set()).toEqual([mini.copy, mini.hints ?? DEFAULT_HINT_KEYS]);
    expect(await size(app)).toBe(15);
    await setSize(app, 17);
    await line(app).getByRole('button', { name: /Undo/ }).click();
    await expect.poll(set).toEqual([{}, DEFAULT_HINT_KEYS]);
    await app.waitForTimeout(300);
    expect(await size(app)).toBe(17);
  });

test('mac_keys_failed_then_other: a press after a failed one keeps what another window saved in between', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  await full(app, true);
  await use(app).click();
  await expect(card(app).getByRole('alert')).toHaveText('Nothing was saved. Your shortcuts did not change.');
  await full(app, false);
  await setSize(app, 17);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  await app.waitForTimeout(300);
  expect(await stored(app)).toEqual(THREE);
  expect(await size(app)).toBe(17);
});

test('mac_keys_undo_after_failed: Undo after a failed save of another setting keeps what another window saved', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  // The open page is a setting too.
  const page = () => app.evaluate((k) => JSON.parse(localStorage.getItem(k) ?? '{}').settingsPage as string, STORE);
  const before = await page();
  await full(app, true);
  await goPage(app, 'about');
  await expect(card(app)).toHaveCount(0);
  await full(app, false);
  expect(await page()).toBe(before);
  await setSize(app, 17);
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(() => stored(app)).toEqual({});
  await app.waitForTimeout(300);
  expect(await size(app)).toBe(17);
});

test('mac_keys_unreadable: a store that cannot be read stays as it is, at the press and at Undo', async ({ app, core }) => {
  await links(app, { mini: { copy: THREE } });
  await keysPage(app, core);
  await review(app);
  const raw = () => app.evaluate((k) => localStorage.getItem(k)!, STORE);
  const put = (text: string) => app.evaluate(([k, v]) => localStorage.setItem(k, v), [STORE, text] as const);
  const good = await raw();
  await put('{');
  await use(app).click();
  await expect(card(app).getByRole('alert')).toHaveText('Nothing was saved. Your shortcuts did not change.');
  expect(await raw()).toBe('{');
  await put(good);
  await use(app).click();
  await expect(line(app)).toContainText('This Mac uses the shortcuts of mini');
  await expect.poll(() => stored(app)).toEqual(THREE);
  await put('{');
  await line(app).getByRole('button', { name: /Undo/ }).click();
  await expect(line(app)).toHaveText('Could not undo: nothing was saved.');
  expect(await raw()).toBe('{');
});
