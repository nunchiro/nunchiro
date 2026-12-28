// A session in a linked git worktree stands in the block of its repository: one head for the repository, a row for the
// worktree, the tabs of the block; Settings > Projects lists the repository only. The folders lie outside the core's home,
// where the core names no repository.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { owner } from './leader-990';
import { goPage } from './settings-nav';
import { git } from './worktree-seed';

let ext = '';
test.beforeEach(() => void (ext = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'nun-repo-')))));
test.afterEach(() => fs.rmSync(ext, { recursive: true, force: true }));

/** The repository `shop` with a session in its linked worktree `cart`, and another project whose session opens first. */
function seed(core: Core) {
  const [other, shop, cart] = [core.project('other'), path.join(ext, 'shop'), path.join(ext, 'cart')];
  fs.mkdirSync(shop);
  git(shop, 'init', '-q', '-b', 'main');
  git(shop, 'commit', '-q', '--allow-empty', '-m', 'init');
  git(shop, 'worktree', 'add', '-q', '--detach', cart);
  return { other, shop, cart, first: core.shell(other, 'first').id, inCart: core.shell(cart, 'Fix the cart').id };
}
const heads = (app: Page) => app.locator('.row.head[data-project-path]').evaluateAll((h) => h.map((x) => x.getAttribute('data-project-path')));
const row = (app: Page, id: string) => app.locator(`.row.wt2[data-menu-session="${id}"]`);
const list = (app: Page) => app.locator('.settings .pj-row');
async function openProjects(app: Page) {
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'projects');
}

test('tree_repo_one_block: the worktree is a row under its repository, a click keeps the block selected with its tab, also while the repository is away', async ({ app, core }) => {
  const { other, shop, inCart } = seed(core);
  await openWindow(app, {}, core);
  expect(await heads(app)).toEqual([other, shop]);
  await expect(row(app, inCart)).toContainText('Fix the cart');
  await row(app, inCart).click();
  await expect(app.locator(`.row.head[data-project-path="${shop}"]`)).toHaveAttribute('data-selected', '');
  await expect(app.locator('.tab[data-tab]')).toHaveCount(1);
  await expect(app.locator(`.tab[data-tab="${inCart}"]`)).toHaveAttribute('aria-selected', 'true');
  fs.renameSync(shop, path.join(ext, 'away'));
  await app.reload();
  await expect(row(app, inCart)).toBeVisible();
  expect(await heads(app)).toEqual([other, shop]);
});

test('tree_repo_row_column: the row starts in the column of a worktree row that Nunchiro made', async ({ app, core }) => {
  const { shop, inCart } = seed(core);
  const made = core.cli('session', 'start', '--kind', 'shell', '--project', shop, '--worktree', '--label', 'made', '--', '/bin/cat').session.id as string;
  await openWindow(app, {}, core);
  const at = async (id: string) => [(await row(app, id).boundingBox())!.x, (await row(app, id).locator('.n').first().boundingBox())!.x];
  await expect(row(app, made)).toBeVisible();
  expect(await at(inCart)).toEqual(await at(made));
});

test('tree_repo_unread: an unread session in the worktree marks its repository', async ({ app, core }) => {
  const { inCart } = seed(core);
  await app.addInitScript((id) => localStorage.setItem('nunchiro.tree.unread.v1', JSON.stringify([id])), inCart);
  await openWindow(app, {}, core);
  await app.locator('.term').first().click();
  await app.keyboard.press('Control+Space');
  await app.keyboard.press('KeyJ');
  await expect(app.getByRole('dialog', { name: 'Projects by status' }).getByRole('option').filter({ hasText: 'shop' })).toContainText('unread');
});

test('tree_repo_remove: Remove of the repository closes its own session only; a running and an ended worktree session stay, under its plain name', async ({ app, core }) => {
  const { other, shop, cart, inCart } = seed(core);
  const own = core.shell(shop, 'main work').id;
  const ended = core.shell(cart, 'ended', '/usr/bin/true').id;
  const state = (id: string) => (core.cli('snapshot', '--json').sessions as { id: string; state: string }[]).find((s) => s.id === id)?.state;
  await expect.poll(() => state(ended)).toBe('exited');
  core.windowAsk({ op: 'tree_edit', edit: { op: 'pin', project: shop, pinned: true } });
  core.windowAsk({ op: 'tree_edit', edit: { op: 'project_name', project: shop, name: 'Store' } });
  await openWindow(app, {}, core);
  await app.locator(`.row.head[data-project-path="${shop}"] .n`).click({ button: 'right' });
  await app.locator('.cmenu [data-command="project.remove"]').click();
  const d = app.getByRole('alertdialog');
  await expect(d).not.toContainText('Fix the cart');
  await d.getByRole('button', { name: 'Stop 1 session and remove' }).click();
  await expect(d).toHaveCount(0);
  expect([state(own), state(inCart), state(ended)]).toEqual([undefined, 'running', 'exited']);
  expect(await heads(app)).toEqual([other, shop]);
  await expect(app.locator(`.row.head[data-project-path="${shop}"] .n`)).toHaveText('shop');
  await expect(row(app, inCart)).toBeVisible();
  expect(fs.readFileSync(`${core.home}/tree.toml`, 'utf8')).not.toContain(shop); // its pin and name went, as for any removed project
});

test('tree_repo_head_menu: after Remove, the head of the repository acts on its own folder, not on the worktree whose session goes on; with the folder gone those items are off', async ({ app, core }) => {
  const { shop, inCart } = seed(core);
  core.shell(shop, 'main work');
  await app.addInitScript(() => {
    const clip: string[] = ((window as unknown as { __clip: string[] }).__clip = []);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (text: string) => void clip.push(text) } });
  });
  await openWindow(app, {}, core);
  const item = (id: string) => app.locator(`.cmenu [data-command="${id}"]`);
  const menu = () => app.locator(`.row.head[data-project-path="${shop}"] .n`).click({ button: 'right' });
  const pick = async (id: string) => (await menu(), await item(id).click());
  await pick('project.remove');
  await app.getByRole('alertdialog').getByRole('button', { name: 'Stop 1 session and remove' }).click();
  await expect(app.getByRole('alertdialog')).toHaveCount(0);
  await expect(row(app, inCart)).toBeVisible();
  await pick('path.copy');
  await expect.poll(() => app.evaluate(() => (window as unknown as { __clip: string[] }).__clip)).toEqual([shop]);
  await pick('session.new');
  await expect(app.getByRole('dialog', { name: 'New tab' }).locator('.nt-in')).toHaveText('in shop');
  await app.keyboard.press('Escape');
  await pick('worktree.create');
  await expect(app.getByPlaceholder(/^shop: a name/)).toBeVisible();
  await app.keyboard.press('Escape');
  fs.renameSync(shop, path.join(ext, 'away'));
  await menu();
  for (const id of ['session.new', 'worktree.create', 'worktree.tidy']) {
    await expect(item(id)).toHaveAttribute('aria-disabled', 'true');
    await expect(item(id)).toHaveAttribute('title', 'Folder not found');
  }
  await item('session.new').click({ force: true }); // Playwright waits for an item that is off
  await expect(app.locator('.cmenu')).toHaveCount(0);
  await expect(app.getByRole('dialog', { name: 'New tab' })).toHaveCount(0);
  fs.renameSync(path.join(ext, 'away'), shop);
  await menu();
  await expect(item('session.new')).not.toHaveAttribute('aria-disabled');
});

test('tree_repo_head_tidy: Tidy of the head lists the worktrees of the repository while only a worktree session is there', async ({ app, core }) => {
  const { shop, inCart } = seed(core);
  const made = (core.cli('worktree', 'create', '--project', shop, '--branch', 'old-work', '--no-focus').worktrees as { path: string; branch: string }[]).find((x) => x.branch === 'old-work')!;
  fs.rmSync(made.path, { recursive: true });
  await openWindow(app, {}, core);
  await expect(row(app, inCart)).toBeVisible();
  await app.locator(`.row.head[data-project-path="${shop}"] .n`).click({ button: 'right' });
  await app.locator('.cmenu [data-command="worktree.tidy"]').click();
  await expect(app.getByRole('dialog', { name: /^Tidy/ })).toContainText('shop · old-work');
});

test('tree_repo_lead: agents in a worktree are no Lead for the repository: it offers none of them', async ({ app, core }) => {
  const { shop, cart, inCart } = seed(core);
  core.agent(cart, 'one', 'never');
  const two = core.agent(cart, 'two', 'never').id;
  await openWindow(app, {}, core);
  await expect(row(app, inCart)).toBeVisible(); // the worktree's one row, for its three sessions
  await expect(app.locator('[data-lead-suggest]')).toHaveCount(0);
  // The repository's Lead closed: the line that says so offers none of the worktree's agents.
  const lead = core.agent(shop, 'lead', 'never').id;
  owner(core, { op: 'task', operation: 'coordinator', project: shop, text: lead });
  core.cli('session', 'close', lead);
  const line = app.locator('[data-coordinator-gone]');
  await expect(line).toContainText('No session leads shop now.');
  await expect(line.getByRole('button')).toHaveCount(0);
  // With two of the repository's own, it offers one of those, also while a worktree session is the open one.
  const own = [core.agent(shop, 'three', 'never').id, core.agent(shop, 'four', 'never').id];
  await row(app, inCart).click();
  await app.locator(`.tab[data-tab="${two}"]`).click();
  await expect(app.locator('[data-lead-suggest]')).toHaveCount(0);
  await line.getByRole('button', { name: 'Lead from…' }).click();
  await expect.poll(() => own.includes(owner(core, { op: 'task', operation: 'list', project: shop }).Ok.place.coordinator)).toBe(true);
});

test('tree_repo_own_name: a worktree whose only own value is its name keeps its line', async ({ app, core }) => {
  const { shop, cart } = seed(core);
  core.windowAsk({ op: 'tree_edit', edit: { op: 'project_name', project: cart, name: 'Basket' } });
  await openWindow(app, {}, core);
  await openProjects(app);
  await app.locator(`.settings .pj-row[data-project="${shop}"] .pj-open`).click();
  await expect(app.locator('.settings .pj-own')).toContainText('/cart');
});

// The core takes an account label only when that account is registered: the window gets the place with one.
test('tree_repo_own_account: a worktree whose only own value is its account keeps its line', async ({ app, core }) => {
  const { shop, cart } = seed(core);
  const asked = new Set<number>();
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'task' && f.request.project === cart) asked.add(f.id);
      server.send(m);
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f && asked.has(f.id) && f.response?.Ok?.place) f.response.Ok.place.account = 'work';
      ws.send(f ? JSON.stringify(f) : m);
    });
  });
  await openWindow(app, {}, core);
  await openProjects(app);
  await app.locator(`.settings .pj-row[data-project="${shop}"] .pj-open`).click();
  await expect(app.locator('.settings .pj-own')).toContainText('/cart');
});

test('tree_repo_own_many: six worktrees with only an account keep their lines: one request at a time, and one the core refused is asked again', async ({ app, core }) => {
  const { shop, cart } = seed(core);
  const more = ['bag', 'crate', 'jar', 'tin', 'tub'].map((name) => path.join(ext, name));
  for (const p of more) {
    git(shop, 'worktree', 'add', '-q', '--detach', p);
    core.shell(p, path.basename(p));
  }
  const all = new Set([cart, ...more]);
  const asked = new Set<number>();
  let most = 0;
  let refused = false;
  // As the core (http/jobs.rs): the fifth request at once is refused. It also refuses the jar once.
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op !== 'task' || !all.has(f.request.project)) return server.send(m);
      const once = !refused && f.request.project.endsWith('/jar');
      if (once) refused = true;
      if (once || asked.size >= 4) return ws.send(JSON.stringify({ id: f.id, response: { Err: 'too many requests in flight; try again' } }));
      asked.add(f.id);
      most = Math.max(most, asked.size);
      server.send(m);
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (!f || !asked.has(f.id)) return ws.send(m);
      if (f.response?.Ok?.place) f.response.Ok.place.account = 'work';
      setTimeout(() => (asked.delete(f.id), ws.send(JSON.stringify(f))), 100);
    });
  });
  await openWindow(app, {}, core);
  await openProjects(app);
  await app.locator(`.settings .pj-row[data-project="${shop}"] .pj-open`).click();
  await expect(app.locator('.settings .pj-own')).toHaveCount(6);
  expect([refused, most]).toEqual([true, 1]);
});

test('tree_repo_settings: worktree, bot and home folders are no rows; a worktree with its own rules is one line that opens its page', async ({ app, core }) => {
  const { other, shop, cart } = seed(core);
  const bots = path.join(core.home, 'team', 'home');
  fs.mkdirSync(bots, { recursive: true });
  core.shell(bots, 'in the bots folder');
  const user = core.project('user-home');
  core.shell(user, 'in the home folder');
  core.windowAsk({ op: 'quit_settings', patch: { features: { 'worktree.scripts': { [cart]: { setup: 'make', cleanup: '', policy: 'skip', wait: true } } } } });
  // The fixture's home is no /home/<name>: the window gets that session with such a path.
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => ws.send(typeof m === 'string' ? m.replaceAll(JSON.stringify(user), '"/home/<name>"') : m));
  });
  await openWindow(app, {}, core);
  expect(await heads(app)).toContain('/home/<name>');
  await openProjects(app);
  await expect(list(app)).toHaveCount(2);
  expect(await list(app).evaluateAll((r) => r.map((x) => x.getAttribute('data-project')))).toEqual([other, shop]);
  await list(app).nth(1).locator('.pj-open').click();
  const own = app.locator('.settings .pj-own');
  await expect(own).toHaveText(new RegExp('^This worktree has its own rules: .*/cart$'));
  await own.getByRole('button').click();
  await expect(app.locator('.settings .pj-one')).toHaveAttribute('data-project', cart);
  await expect(app.locator('.settings .sbar')).toHaveAttribute('data-scope', cart);
  await expect(app.locator('.settings .sbar').getByRole('button', { name: 'Project: cart' })).toBeVisible();
});
