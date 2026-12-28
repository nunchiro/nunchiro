// The head of a folder outside any git repository leaves the sidebar when nothing is left under it; History and Settings
// keep it. A real core; its folders stand outside the checkout, which is a repository itself.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';
import { harness, head, letGo } from './tree-harness';
import { openQuiet, seed } from './tree-seed';

let ext = '';
test.beforeEach(() => void (ext = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'nun-plain-')))));
test.afterEach(() => fs.rmSync(ext, { recursive: true, force: true }));
const folder = (name: string) => (fs.mkdirSync(path.join(ext, name), { recursive: true }), path.join(ext, name));

test('plain_folder_head_leaves: only with all six facts; each one missing keeps the head', async ({ app, core }) => {
  openQuiet(core);
  const names = ['empty', 'repo', 'live', 'asks', 'broken', 'pinned', 'grouped', 'named', 'lost'];
  const at = Object.fromEntries(names.map((n) => [n, folder(n)]));
  execFileSync('git', ['-C', at.repo, 'init', '-q']);
  const ids = Object.fromEntries(names.map((n) => [n, core.shell(at[n], n).id]));
  seed(core, { op: 'pin', project: at.pinned, pinned: true }, { op: 'group_create', name: 'Work', project: at.grouped }, { op: 'project_name', project: at.named, name: 'My notes' });
  seed(core, { op: 'add', project: folder('unused'), added: true });
  for (const n of ['empty', 'repo', 'pinned', 'grouped', 'named', 'lost']) core.windowClose(ids[n]);
  fs.rmSync(at.lost, { recursive: true });
  const set = await harness(app);
  await openWindow(app, {}, core);
  set({ asks: { st: 'need' }, broken: { st: 'dead' } });
  await letGo(app);
  await expect(head(app, 'empty')).toHaveCount(0);
  for (const n of ['repo', 'live', 'asks', 'broken', 'pinned', 'grouped', 'My notes', 'lost', 'unused']) await expect(head(app, n), n).toHaveCount(1);
  // The core still files it, History has its session, and Settings lists it.
  expect(fs.readFileSync(path.join(core.home, 'tree.toml'), 'utf8')).toContain(at.empty);
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'History', exact: true }).click();
  await expect(app.locator(`[data-history="${ids.empty}"]`)).toHaveCount(1);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'projects');
  await expect(app.locator(`.settings .pj-row[data-project="${at.empty}"]`)).toHaveCount(1);
});

test('plain_folder_head_comes_back: with a new session, and with one that runs again', async ({ app, core }) => {
  openQuiet(core);
  const notes = folder('notes');
  const old = core.shell(notes, 'old').id;
  const set = await harness(app);
  await openWindow(app, {}, core);
  await expect(head(app, 'notes')).toHaveCount(1);
  core.windowClose(old);
  await letGo(app);
  await expect(head(app, 'notes')).toHaveCount(0);
  const next = core.shell(notes, 'next').id;
  await expect(head(app, 'notes')).toHaveCount(1);
  core.windowClose(next);
  await letGo(app);
  await expect(head(app, 'notes')).toHaveCount(0);
  set({ old: { st: 'work', run: true } });
  await expect(head(app, 'notes')).toHaveCount(1);
  // `git init` makes it a repository: its head stays with no live session.
  set({});
  await letGo(app);
  await expect(head(app, 'notes')).toHaveCount(0);
  execFileSync('git', ['-C', notes, 'init', '-q']);
  core.windowClose(core.shell(notes, 'third').id);
  await letGo(app);
  await expect(head(app, 'notes')).toHaveCount(1);
});

test('plain_folder_becomes_a_repository: with no session change, its head is back when the window gets the focus', async ({ app, core }) => {
  openQuiet(core);
  const notes = folder('notes');
  const old = core.shell(notes, 'old').id;
  await openWindow(app, {}, core);
  core.windowClose(old);
  await letGo(app);
  await expect(head(app, 'notes')).toHaveCount(0);
  execFileSync('git', ['-C', notes, 'init', '-q']);
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(head(app, 'notes')).toHaveCount(1);
});

test('plain_folder_pinned_elsewhere: a pin from another window brings the head back while the pointer is over the sidebar', async ({ app, core }) => {
  openQuiet(core);
  const [notes, other] = [folder('notes'), folder('other')];
  const old = core.shell(notes, 'old').id;
  core.shell(other, 'stays');
  await openWindow(app, {}, core);
  core.windowClose(old);
  await letGo(app);
  await expect(head(app, 'notes')).toHaveCount(0);
  await head(app, 'other').hover();
  seed(core, { op: 'pin', project: notes, pinned: true });
  const { tree } = core.windowAsk({ op: 'tree_get' }).Ok;
  await app.evaluate((detail) => window.dispatchEvent(new CustomEvent('nunchiro:tree.set', { detail })), tree);
  await expect(head(app, 'notes')).toHaveCount(1);
});

test('plain_folder_that_cannot_be_read_stays: no access to it keeps its head', async ({ app, core }) => {
  openQuiet(core);
  const shut = folder('shut');
  core.windowClose(core.shell(shut, 'was').id);
  fs.chmodSync(shut, 0o000);
  try {
    await openWindow(app, {}, core);
    await letGo(app);
    await expect(head(app, 'shut')).toHaveCount(1);
    await app.waitForTimeout(1500); // the folder read has answered by now
    await expect(head(app, 'shut')).toHaveCount(1);
  } finally {
    fs.chmodSync(shut, 0o700);
  }
});
