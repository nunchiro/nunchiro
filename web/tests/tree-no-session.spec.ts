// The line "No session · N" at the end of a project's rows: every worktree folder of this Mac that shows no session, in
// groups that open in place. The real core reads the folders; the time a folder was made is moved back on its way to the window.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { tokenOf, worker } from './leader-990';
import { land } from './merged-work';
import { openQuiet } from './tree-seed';
import { git, repo } from './worktree-seed';

type Listed = { path: string; branch: string; facts?: Record<string, unknown> };
const listed = (core: Core) => core.cli('worktree', 'list').worktrees as Listed[];
const create = (core: Core, p: string, branch: string) => (core.cli('worktree', 'create', '--project', p, '--branch', branch, '--no-focus').worktrees as Listed[]).find((w) => w.branch === branch)!;
const openIn = (core: Core, w: Listed) => (core.cli('worktree', 'open', '--path', w.path, '--no-focus').session as { id: string }).id;
const commit = (w: Listed, words = 'work') => git(w.path, 'commit', '-q', '--allow-empty', '-m', words);
const write = (w: Listed, ...names: string[]) => names.forEach((n) => fs.writeFileSync(path.join(w.path, n), 'x'));

const block = (app: Page) => app.locator('.grp[data-project="repo"] > .guide');
const row = (app: Page, name: string) => block(app).locator('.row.wt2', { hasText: name });
const line = (app: Page) => block(app).locator('button.row.fin:not(.nosh)'); // a group's title has the line's look
const group = (app: Page, name: string) => block(app).locator('.nosg').filter({ has: app.getByRole('button', { name: new RegExp(`^${name}`) }) });
const title = (app: Page, name: string) => group(app, name).locator('button.nosh');
/** What a row shows: its hidden tooltip is text of the row too. */
const shows = (rows: Locator, ...words: RegExp[]) => expect(rows).toHaveText(words, { useInnerText: true });
const inGroup = (app: Page, name: string) => group(app, name).locator('.row.wt2');
const start = async (app: Page, core: Core, p: string) => {
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app);
};
/** Logs the window's requests; every folder of a full list is two days old, but for the names in `fresh`, then `change`. */
async function wire(app: Page, fresh: string[] = [], change: (all: Listed[]) => void = () => {}) {
  const sent: { op: string; operation?: string }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request) sent.push(f.request);
      server.send(m);
    });
    server.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m) : null;
      const all = r?.response?.Ok?.worktrees as Listed[] | undefined;
      if (!all) return ws.send(m);
      for (const l of all) if (l.facts?.made_at && !fresh.includes(l.branch)) l.facts.made_at = Date.now() - 2 * 24 * 60 * 60_000;
      change(all);
      ws.send(JSON.stringify(r));
    });
  });
  return sent;
}

test.beforeEach(() => test.slow());

test('every_folder_is_a_row_or_in_one_group: the line counts them, closed at the start; each group has its number and its rows say why', async ({ app, core }) => {
  const p = repo(core);
  const [done, dirty, one, pushed, , , busy] = ['done-a', 'dirty-b', 'one-c', 'pushed-d', 'same-e', 'fresh-f', 'busy-g'].map((b) => create(core, p, b));
  land(p, done);
  commit(dirty);
  write(dirty, 'a.txt', 'b.txt');
  commit(one);
  commit(pushed);
  commit(pushed);
  git(p, 'update-ref', 'refs/remotes/origin/pushed-d', 'pushed-d');
  git(p, 'branch', '-q', '-u', 'origin/pushed-d', 'pushed-d');
  openIn(core, busy);
  await wire(app, ['fresh-f']);
  await start(app, core, p);
  await expect(line(app)).toHaveText('No session · 5');
  await expect(line(app)).toHaveAttribute('aria-expanded', 'false');
  await expect(block(app).locator('.nosg')).toHaveCount(0);
  for (const name of ['fresh-f', 'busy-g']) await expect(row(app, name), name).toBeVisible();
  for (const name of ['done-a', 'dirty-b', 'one-c', 'pushed-d', 'same-e']) await expect(row(app, name), name).toHaveCount(0);

  await line(app).click();
  await expect(block(app).locator('button.nosh')).toHaveText(['Finished1', 'Not committed1', 'Not merged2', 'No changes1']);
  for (const [name, icon] of [['Finished', 'done'], ['Not committed', 'commit'], ['Not merged', 'branch'], ['No changes', 'idle']]) {
    await expect(title(app, name)).toHaveAttribute('aria-expanded', 'false');
    await expect(title(app, name).locator(`[data-place-icon="${icon}"]`)).toBeVisible();
    await title(app, name).click();
  }
  await shows(inGroup(app, 'Finished'), /^done-a/);
  await shows(inGroup(app, 'Not committed'), /^dirty-b\s*2 files$/);
  await shows(inGroup(app, 'Not merged'), /^one-c\s*1 commit$/, /^pushed-d\s*2 commits$/);
  await expect(inGroup(app, 'Not merged').first()).toHaveAttribute('aria-label', /GitHub did not confirm the merge/);
  await expect(inGroup(app, 'Not committed')).not.toHaveAttribute('aria-label', /GitHub/);
  await shows(inGroup(app, 'No changes'), /^same-e$/);
  // Nothing is lost and nothing is there twice.
  const names = await block(app).locator('[data-wt]').evaluateAll((all) => all.map((e) => e.getAttribute('data-wt')).sort());
  expect(names).toEqual(listed(core).map((w) => w.path).sort());
  await line(app).click();
  await expect(block(app).locator('.nosg')).toHaveCount(0);
});

test('closed_work_is_not_hidden: a folder whose sessions are all closed stays in the tree, with its commits or files named', async ({ app, core }) => {
  const p = repo(core);
  const [ahead, dirty] = ['ahead-a', 'dirty-b'].map((b) => create(core, p, b));
  for (const w of [ahead, dirty]) core.windowClose(openIn(core, w));
  commit(ahead);
  write(dirty, 'lost.txt');
  await wire(app);
  await start(app, core, p);
  await expect(line(app)).toHaveText('No session · 2');
  await line(app).click();
  await title(app, 'Not merged').click();
  await shows(inGroup(app, 'Not merged'), /^ahead-a\s*1 commit$/);
  await title(app, 'Not committed').click();
  await shows(inGroup(app, 'Not committed'), /^dirty-b\s*1 file$/);
});

test('clean_up_is_for_finished_only: the button opens Tidy and removes nothing by itself', async ({ app, core }) => {
  const p = repo(core);
  const [done, dirty] = ['done-a', 'dirty-b'].map((b) => create(core, p, b));
  land(p, done);
  write(dirty, 'a.txt');
  const sent = await wire(app);
  await start(app, core, p);
  await line(app).click();
  await expect(block(app).getByRole('button', { name: 'Clean up' })).toHaveCount(1);
  await group(app, 'Finished').getByRole('button', { name: 'Clean up' }).click();
  await expect(app.getByRole('dialog', { name: /^Tidy/ }).getByRole('region', { name: 'Merged (1)' })).toBeVisible();
  await expect(title(app, 'Finished')).toHaveAttribute('aria-expanded', 'false'); // the button is not the group's title
  expect(sent.filter((r) => r.op === 'worktree' && r.operation !== 'list')).toEqual([]);
  await app.keyboard.press('Escape');
  await expect(group(app, 'Finished').getByRole('button', { name: 'Clean up' })).toBeFocused();
});

test('a_long_group_shows_three: one more line shows all of them', async ({ app, core }) => {
  const p = repo(core);
  const w = create(core, p, 'many');
  write(w, 'a.txt');
  await wire(app, [], (all) => {
    const l = all.find((x) => x.path === w.path);
    if (l) all.push(...Array.from({ length: 59 }, (_, i) => ({ ...l, path: `${w.path}-${i}`, branch: `more-${i}` })));
  });
  await start(app, core, p);
  await expect(line(app)).toHaveText('No session · 60');
  await line(app).click();
  await title(app, 'Not committed').click();
  await expect(inGroup(app, 'Not committed')).toHaveCount(3);
  await group(app, 'Not committed').getByRole('button', { name: 'Show all 60' }).click();
  await expect(inGroup(app, 'Not committed')).toHaveCount(60);
  await expect(group(app, 'Not committed').getByRole('button', { name: /^Show all/ })).toHaveCount(0);
});

test('a_folder_that_cannot_be_read_says_so: it keeps a row, also when its session is closed', async ({ app, core }) => {
  const p = repo(core);
  const [bare, ended, same] = ['bare-a', 'ended-b', 'same-c'].map((b) => create(core, p, b));
  core.windowClose(openIn(core, ended));
  await wire(app, [], (all) => all.forEach((l) => l.path !== same.path && delete l.facts));
  await start(app, core, p);
  await expect(line(app)).toHaveText('No session · 1');
  for (const w of [bare, ended]) await expect(row(app, w.branch)).toHaveAttribute('aria-label', /cannot be read/);
});

test('a_leads_worker_leaves_no_gap: a folder that cannot be read has no row while the worker runs, and one row when it ended', async ({ app, core }) => {
  const p = repo(core);
  const w = create(core, p, 'worker-a');
  const { id: lead } = core.shell(p, 'the-lead', '/bin/sh', '-c', 'printf "TOKEN=%s.\\n" "$NUNCHIRO_TOKEN"; exec cat');
  const { id } = await worker(core, await tokenOf(core, lead), w.path, 'worker-a');
  const state = (s: string) => (core.cli('snapshot', '--json').sessions as { id: string; state: string; parent?: string }[]).find((x) => x.id === s);
  expect(state(id)?.parent).toBe(lead);
  await wire(app, [], (all) => all.forEach((l) => delete l.facts));
  await start(app, core, p);
  await expect(row(app, 'the-lead')).toBeVisible();
  await expect(row(app, 'worker-a')).toHaveCount(0);
  core.windowClose(id);
  await app.reload();
  await expect(row(app, 'worker-a')).toHaveCount(1);
  await expect(row(app, 'worker-a')).toHaveAttribute('aria-label', /cannot be read/);
  await expect(line(app)).toHaveCount(0);
  expect(state(lead)?.state).toBe('running');
});

test('new_work_keeps_its_row: a folder made today without a session stays a row, also when its work is merged', async ({ app, core }) => {
  const p = repo(core);
  const [fresh, old] = ['fresh-a', 'old-b'].map((b) => create(core, p, b));
  land(p, fresh, old);
  await wire(app, ['fresh-a']);
  await start(app, core, p);
  await expect(row(app, 'fresh-a')).toBeVisible();
  await expect(row(app, 'old-b')).toHaveCount(0);
  await expect(line(app)).toHaveText('No session · 1');
});

for (const [name, absent] of [['no_count', ['ahead']], ['an_older_core', ['ahead', 'made_at']]] as const)
  test(`${name}_hides_no_folder: closed work stands in the line without a number, and a folder with a row keeps it`, async ({ app, core }) => {
    const p = repo(core);
    const [done, dirty, , work, files] = ['done-a', 'dirty-b', 'same-c', 'closed-d', 'closed-e'].map((b) => create(core, p, b));
    land(p, done);
    for (const w of [work, files]) core.windowClose(openIn(core, w));
    commit(work);
    for (const w of [dirty, files]) write(w, 'a.txt');
    await wire(app, [], (all) => all.forEach((l) => absent.forEach((k) => delete l.facts?.[k])));
    await start(app, core, p);
    await expect(line(app)).toHaveText('No session · 3');
    for (const b of ['dirty-b', 'same-c']) await expect(row(app, b)).toBeVisible();
    await line(app).click();
    await title(app, 'Not merged').click();
    await shows(inGroup(app, 'Not merged'), /^closed-d$/);
    await expect(inGroup(app, 'Not merged')).not.toHaveAttribute('aria-label', /GitHub|commit/);
    await title(app, 'Not committed').click();
    await shows(inGroup(app, 'Not committed'), /^closed-e\s*1 file$/);
  });

test('the_line_by_keyboard: the arrows walk the line, its groups and their rows, and open and close them', async ({ app, core }) => {
  const p = repo(core);
  write(create(core, p, 'dirty-a'), 'a.txt');
  await wire(app);
  await start(app, core, p);
  await expect(line(app)).toBeVisible();
  await app.locator('.row.head > button.n', { hasText: 'repo' }).focus();
  await app.keyboard.press('End');
  await expect(line(app)).toBeFocused();
  await app.keyboard.press('ArrowRight');
  await expect(line(app)).toHaveAttribute('aria-expanded', 'true');
  await app.keyboard.press('ArrowDown');
  await expect(title(app, 'Not committed')).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(title(app, 'Not committed')).toHaveAttribute('aria-expanded', 'true');
  await app.keyboard.press('ArrowRight');
  await expect(inGroup(app, 'Not committed')).toBeFocused();
  await app.keyboard.press('ArrowLeft');
  await expect(title(app, 'Not committed')).toBeFocused();
  await app.keyboard.press('ArrowLeft');
  await expect(title(app, 'Not committed')).toHaveAttribute('aria-expanded', 'false');
  await app.keyboard.press('ArrowLeft');
  await expect(line(app)).toBeFocused();
});
