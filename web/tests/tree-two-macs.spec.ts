// One project on two Macs in the running window: the owner's folder link joins its two blocks, for drawing only. A real core;
// the socket names the other Mac on the sessions of `there` and answers the machine list with the link.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { ownerOk } from './acp-fakes';
import { goPage } from './settings-nav';
import { startOf } from './start-op';
import { harness, head, letGo, link, row, viewMenu } from './tree-harness';
import { openQuiet, seed } from './tree-seed';

type Req = { op: string; operation?: string; project?: string; session?: { project?: string }; request?: Req };
/** Every request the window sends from now on. */
function sent(app: Page) {
  const out: Req[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', (f) => {
      const r = typeof f.payload === 'string' ? JSON.parse(f.payload).request : null;
      if (r) out.push(r);
    }),
  );
  return out;
}
/** Two folders of one name, a session in each; `there` runs on the other Mac. `linked`: this core holds the owner's link. */
async function twoMacs(app: Page, core: Core, o: { linked?: boolean; state?: string; local?: boolean; same?: boolean } = {}) {
  openQuiet(core);
  core.shell(core.project('docs'), 'front'); // its tabs are in front: openWindow counts the tabs of one folder, not of a joined block
  const [here, there] = [core.project('shop'), core.project('book/shop')];
  const ids = { mine: o.local === false ? '' : core.wtShell(here, 'mine').id, far: core.wtShell(there, 'far').id, main: core.shell(there, 'far-main').id };
  const same = o.same ? core.wtShell(here, 'far-same').id : ''; // on the other Mac, at the path that this Mac's own folder has
  if (o.local === false) seed(core, { op: 'add', project: here, added: true });
  const machines = [{ machine: 'macbook', access: 'full', channel: { state: o.state ?? 'up' }, projects: o.linked === false ? {} : { [here]: there } }];
  const set = await harness(app, { machines, listed: [] });
  set({ mine: { st: 'idle' }, far: { st: 'work', machine: 'macbook' }, 'far-main': { st: 'idle', machine: 'macbook' }, 'far-same': { st: 'idle', machine: 'macbook' } }); // from the first snapshot
  await openWindow(app, {}, core);
  await link(app);
  await letGo(app);
  return { here, there, ids: { ...ids, same } };
}
const heads = (app: Page) => app.locator('.tree .grp[data-project="shop"] > .row.head');
const pathOf = (app: Page) => heads(app).evaluateAll((els) => els.map((e) => e.getAttribute('data-project-path')));
const pill = (app: Page) => heads(app).locator('[data-machine-pill="macbook"]');

test('two_macs_linked_is_one_block: the rows of both Macs stand under this Mac\'s head, each once and with no pill', async ({ app, core }) => {
  const { here, ids } = await twoMacs(app, core);
  await expect(heads(app)).toHaveCount(1);
  expect(await pathOf(app)).toEqual([here]);
  for (const id of [ids.mine, ids.far]) await expect(app.locator('.tree .grp[data-project="shop"]').locator(`button.row.wt2[data-menu-session="${id}"]`)).toHaveCount(1);
  await expect(app.locator('.tree [data-machine-pill]')).toHaveCount(0);
});

test('two_macs_not_linked_is_two_blocks: a window whose core has no link shows both heads, the other Mac\'s with its pill', async ({ app, core }) => {
  const { here, there } = await twoMacs(app, core, { linked: false });
  await expect(heads(app)).toHaveCount(2);
  expect((await pathOf(app)).sort()).toEqual([here, there].sort());
  await expect(pill(app)).toHaveCount(1);
  await expect(app.locator(`.row.head[data-project-path="${there}"] [data-machine-pill="macbook"]`)).toBeVisible();
});

test('two_macs_equal_path_is_not_a_link: with the folder here linked to another one there, the same path there has its own head with the pill', async ({ app, core }) => {
  const { here, ids } = await twoMacs(app, core, { same: true });
  await expect(heads(app)).toHaveCount(2);
  expect(await pathOf(app)).toEqual([here, here]);
  await expect(pill(app)).toHaveCount(1);
  const apart = app.locator('.tree .grp[data-project="shop"]').filter({ has: app.locator('.row.head [data-machine-pill="macbook"]') });
  await expect(apart.locator('button.row.wt2')).toHaveCount(1);
  await expect(apart.locator(`button.row.wt2[data-menu-session="${ids.same}"]`)).toHaveCount(1);
  for (const id of [ids.mine, ids.far]) await expect(row(app, id)).toHaveCount(1);
});

test('two_macs_bare_twin: an unlinked head of the other Mac keeps its pill when the folder here has no session', async ({ app, core }) => {
  await twoMacs(app, core, { linked: false, local: false });
  await expect(heads(app)).toHaveCount(2);
  await expect(pill(app)).toHaveCount(1);
});

test('two_macs_local_menu: a session of the other Mac takes nothing from the menu of the project here', async ({ app, core }) => {
  await twoMacs(app, core);
  await head(app, 'shop').locator('.n').click({ button: 'right' });
  await expect(app.getByRole('menu', { name: 'Actions' }).locator('[data-command="lead.add"]')).toHaveCount(1);
});

test('two_macs_offline: the block stays one, and the other Mac\'s row says that it is offline', async ({ app, core }) => {
  const { ids } = await twoMacs(app, core, { state: 'down' });
  await expect(heads(app)).toHaveCount(1);
  await expect(row(app, ids.far).locator('[data-machine-pill="macbook"][data-offline]')).toBeVisible();
  await expect(row(app, ids.mine).locator('[data-machine-pill]')).toHaveCount(0);
});

test('two_macs_machine_views: the filter shows one Mac\'s rows of the block, and Group by Machine draws the block once in each band', async ({ app, core }) => {
  const { ids } = await twoMacs(app, core);
  await app.locator('.mfilter').click();
  await app.getByRole('menuitemradio', { name: /macbook/ }).click();
  await letGo(app);
  await expect(heads(app)).toHaveCount(1);
  await expect(row(app, ids.far)).toBeVisible();
  await expect(row(app, ids.mine)).toHaveCount(0);
  await app.locator('.mfilter').click();
  await app.getByRole('menuitemradio', { name: /All machines/ }).click();
  await (await viewMenu(app)).getByRole('menuitemradio', { name: 'Machine' }).click();
  await letGo(app);
  for (const [band, has, not] of [['This Mac', ids.mine, ids.far], ['macbook', ids.far, ids.mine]]) {
    const at = app.getByRole('group', { name: band, exact: true });
    await expect(at.locator('.grp[data-project="shop"] > .row.head')).toHaveCount(1);
    await expect(at.locator(`button.row.wt2[data-menu-session="${has}"]`)).toHaveCount(1);
    await expect(at.locator(`button.row.wt2[data-menu-session="${not}"]`)).toHaveCount(0);
  }
});

test('two_macs_menu_acts_on_its_own_head: of two heads with one path, only this Mac\'s offers its editor, icon and locations, and they open its own', async ({ app, core }) => {
  const { here } = await twoMacs(app, core, { same: true });
  await expect(heads(app)).toHaveCount(2);
  const [mine, apart] = [heads(app).filter({ hasNot: app.locator('[data-machine-pill]') }), heads(app).filter({ has: app.locator('[data-machine-pill="macbook"]') })];
  const menu = app.getByRole('menu', { name: 'Actions' });
  const tools = menu.locator('[data-command="project.editor"], [data-command="project.icon"], [data-command="project.location"]');
  // The other Mac's folder has no such place here: an item would open the folder of this Mac that has the same path.
  await apart.locator('.n').click({ button: 'right' });
  await expect(menu.locator('[data-command="project.rename"]')).toBeVisible();
  await expect(tools).toHaveCount(0);
  await app.keyboard.press('Escape');
  await mine.locator('.n').click({ button: 'right' });
  await expect(tools).toHaveCount(3);
  await menu.locator('[data-command="project.location"]').click();
  await expect(mine.locator('.ploc')).toHaveAttribute('aria-expanded', 'true');
  await expect(app.locator(`[data-loc-popover="${here}"]`)).toHaveCount(1);
});

for (const local of [true, false])
  test(`two_macs_plus_starts_here: + on the joined head starts on this Mac (${local ? 'sessions of both Macs' : 'sessions of the other Mac only'})`, async ({ app, core }) => {
    const log = sent(app);
    const { here } = await twoMacs(app, core, { local });
    await expect(heads(app)).toHaveCount(1);
    await head(app, 'shop').hover();
    await head(app, 'shop').locator('.padd:not(.wtadd)').click();
    await app.getByRole('dialog', { name: 'New tab', exact: true }).getByRole('option', { name: 'New terminal', exact: true }).click();
    await expect.poll(() => log.flatMap((r) => startOf(r)?.session?.project ?? [])).toEqual([here]);
    expect(log.filter((r) => r.op === 'remote' && startOf(r.request))).toEqual([]);
  });

test('two_macs_dots_start_there: the ⋯ of the joined head starts on the other Mac in the folder that the link names', async ({ app, core }) => {
  const log = sent(app);
  const { there } = await twoMacs(app, core);
  await head(app, 'shop').hover();
  await head(app, 'shop').locator('.ploc').click();
  await app.locator('.locpop').getByRole('button', { name: /New session on/ }).click();
  await app.locator('.locpop [data-start-target="macbook"]').click();
  await app.getByRole('dialog', { name: 'New tab', exact: true }).getByRole('option', { name: 'New terminal', exact: true }).click();
  const starts = () => log.filter((r) => r.op === 'remote').flatMap((r) => startOf(r.request)?.session?.project ?? []);
  await expect.poll(starts).toEqual([there]);
  expect(log.filter((r) => startOf(r))).toEqual([]);
});

test('two_macs_menu_takes_this_folder: New worktree of a block with the other Mac\'s sessions only is made here', async ({ app, core }) => {
  const log = sent(app);
  const { here } = await twoMacs(app, core, { local: false });
  await head(app, 'shop').locator('.n').click({ button: 'right' });
  const menu = app.getByRole('menu', { name: 'Actions' });
  await expect(menu.locator('[data-command="project.remove"]:not([aria-disabled="true"]):not([disabled])')).toHaveCount(0);
  log.length = 0;
  await menu.locator('[data-command="worktree.create"]').click();
  await expect.poll(() => log.filter((r) => r.project).length).toBeGreaterThan(0);
  expect([...new Set(log.filter((r) => r.project).map((r) => r.project))]).toEqual([here]);
  expect(log.filter((r) => r.op === 'remote' && r.request?.op !== 'diff_list')).toEqual([]); // the session in front is read there
});

test('joined_page_writes_only_this_mac: one row in Settings, its page says where the other folder\'s rules are, and a change goes to this Mac\'s path only', async ({ app, core }) => {
  const log = sent(app);
  const { here, there } = await twoMacs(app, core);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'projects');
  const rows = app.locator('.settings .pj-row').filter({ has: app.locator('.pj-name', { hasText: /^shop$/ }) });
  await expect(rows).toHaveCount(1);
  await expect(rows.locator('[data-machine-badge]')).toHaveCount(0);
  await rows.locator('.pj-open').click();
  const page = app.locator('.settings .pj-one');
  await expect(page).toContainText('Rules and accounts for this folder are set on macbook.');
  await expect(page).toContainText(path.basename(path.dirname(there)));
  log.length = 0;
  const name = page.getByRole('textbox', { name: 'Name' });
  await name.fill('Our shop');
  await name.press('Enter');
  await expect.poll(() => fs.readFileSync(path.join(core.home, 'tree.toml'), 'utf8')).toContain('Our shop');
  await page.getByRole('combobox', { name: 'Runs on' }).selectOption('this');
  await expect.poll(() => log.some((r) => r.operation === 'runs-on')).toBe(true);
  expect(log.filter((r) => r.op === 'remote' || r.op === 'machine_policy')).toEqual([]);
  expect(log.filter((r) => r.operation === 'runs-on').map((r) => r.project)).toEqual([here]);
  expect(fs.readFileSync(path.join(core.home, 'tree.toml'), 'utf8')).not.toContain(there);
});

for (const quick of [true, false])
  test(`two_macs_start_reads_this_mac: ${quick ? 'the + of the joined head' : 'New tab'} takes no account and no model from the other Mac's session`, async ({ app, core }) => {
    fs.writeFileSync(path.join(core.home, 'bin', 'claude'), '#!/bin/sh\ncase "$1" in --version) echo "2.1.311 (Claude Code)"; exit 0;; auth) echo \'{"loggedIn": true}\'; exit 0;; esac\nexec /bin/cat\n', { mode: 0o700 });
    const id = '0123456789abcdef0123456789abcdef';
    fs.mkdirSync(path.join(core.home, 'accounts/claude', id), { recursive: true, mode: 0o700 });
    fs.writeFileSync(path.join(core.home, 'accounts.toml'), `version = 1\n\n[[accounts]]\nagent = "claude"\nid = "${id}"\nlabel = "Work"\n`);
    if (quick) ownerOk(core, { op: 'quit_settings', patch: { features: { 'onboarding.default_agent': 'claude' } } });
    const log = sent(app);
    openQuiet(core);
    core.shell(core.project('docs'), 'front');
    const shop = core.project('shop'); // the same path on both Macs, and linked
    const far = core.shell(shop, 'far').id;
    seed(core, { op: 'add', project: shop, added: true });
    const set = await harness(app, { machines: [{ machine: 'macbook', access: 'full', projects: { [shop]: shop } }], listed: [] });
    set({ far: { st: 'idle', kind: 'claude', machine: 'macbook', account: 'Work', model: 'opus' } });
    await openWindow(app, {}, core);
    await link(app);
    await letGo(app);
    await expect(heads(app)).toHaveCount(1);
    if (!quick) await app.locator(`.tree [data-menu-session="${far}"]`).first().click(); // the other Mac's session is in front
    if (quick) {
      await head(app, 'shop').hover();
      await head(app, 'shop').getByRole('button', { name: 'New Claude session in shop' }).click();
    } else {
      await app.keyboard.press('Meta+KeyK');
      await app.getByRole('dialog', { name: 'Command palette' }).locator('[data-command="session.new"]').click();
      const names = app.getByRole('dialog', { name: 'New tab', exact: true }).locator('.nt-name', { hasText: /^Claude/ });
      await expect(names).toHaveText(['Claude · Default', 'Claude · Work'], { timeout: 15_000 });
      await names.first().click();
    }
    const starts = () => log.flatMap((r) => (startOf(r)?.session as { account?: string; model?: string | null }) ?? []);
    await expect.poll(() => starts().length).toBe(1);
    expect([starts()[0].account ?? null, starts()[0].model ?? null]).toEqual([null, null]);
  });

test('two_macs_settings_remove: Remove of a joined project is off in Settings too, with the reason', async ({ app, core }) => {
  await twoMacs(app, core);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'projects');
  await app.locator('.settings .pj-row').filter({ has: app.locator('.pj-name', { hasText: /^shop$/ }) }).locator('.pj-open').click();
  const remove = app.locator('.settings .pj-one [data-row="projects.remove"]');
  await expect(remove.locator('.pj-x')).toBeDisabled();
  await expect(remove).toContainText('It has sessions on another machine');
});

test('two_macs_remove_rechecks: a session of the other Mac that comes while Remove reads the project stops it before any close', async ({ app, core }) => {
  const log = sent(app);
  const got: string[] = [];
  app.on('websocket', (ws) => ws.on('framereceived', (f) => void got.push(String(f.payload))));
  openQuiet(core);
  core.shell(core.project('docs'), 'front');
  const [here, there] = [core.project('shop'), core.project('book/shop')];
  core.shell(here, 'mine');
  let [holding, held] = [false, false];
  let go = () => {};
  const gate = new Promise<void>((done) => (go = done));
  const hold = (r: { op: string; operation?: string }) => (holding && r.op === 'task' && r.operation === 'list' ? ((held = true), gate) : undefined);
  const set = await harness(app, { machines: [{ machine: 'macbook', access: 'full', projects: { [here]: there } }], listed: [], hold });
  set({ mine: { st: 'idle' }, late: { st: 'idle', machine: 'macbook' } });
  await openWindow(app, {}, core);
  await link(app);
  await letGo(app);
  await head(app, 'shop').locator('.n').click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).locator('[data-command="project.remove"]').click();
  const dialog = app.getByRole('alertdialog');
  await expect(dialog.locator('.btn.x')).toBeVisible();
  holding = true;
  await dialog.locator('.btn.x').click();
  await expect.poll(() => held).toBe(true);
  const late = core.shell(there, 'late').id;
  await expect.poll(() => got.some((f) => f.includes(late))).toBe(true); // the sidebar holds its rows still behind the dialog
  await app.waitForTimeout(300);
  go();
  await expect(dialog).toContainText('It has sessions on another machine');
  await expect(dialog.locator('.btn.x')).toHaveCount(0);
  expect(log.filter((r) => r.op === 'close')).toEqual([]);
  await expect(heads(app)).toHaveCount(1);
});
