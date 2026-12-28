// The group Finished of the line "No session · N" at the end of a project's block, and the Tidy panel its button opens. The
// core proves the merged work itself (merged-work.ts); a folder is hidden from the tree only when the panel's Merged group lists it.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { land } from './merged-work';
import { openQuiet } from './tree-seed';
import { git, repo } from './worktree-seed';

type Listed = { path: string; branch: string };
type Frame = { id: number; request?: { op: string; operation?: string; path?: string; confirm?: unknown }; expected_tip?: string };

const create = (core: Core, p: string, branch: string) => (core.cli('worktree', 'create', '--project', p, '--branch', branch, '--no-focus').worktrees as Listed[]).find((w) => w.branch === branch)!;
const openIn = (core: Core, w: Listed) => (core.cli('worktree', 'open', '--path', w.path, '--no-focus').session as { id: string }).id;
/** A worktree whose session the user closed. */
const closed = (core: Core, p: string, branch: string) => {
  const w = create(core, p, branch);
  core.windowClose(openIn(core, w));
  return w;
};
const state = (core: Core, id: string) => (core.cli('snapshot', '--json').sessions as { id: string; state: string }[]).find((s) => s.id === id)?.state;
/** A worktree whose session failed: its agent ended with an error, then the shell it leaves ended too. */
const failed = async (core: Core, p: string) => {
  fs.writeFileSync(path.join(core.home, 'bin/claude'), "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nif [ \"$1 $2\" = 'auth status' ]; then exit 2; fi\nexit 3\n", { mode: 0o700 });
  const s = core.agent(p, 'broke-b', 'x', true);
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as { id: string; problem?: { case: string } }[]).find((x) => x.id === s.id)?.problem?.case).toBe('unexpected');
  // Sent again until it counts: a shell that has just started does not read yet.
  await expect(async () => {
    if (state(core, s.id) === 'running') core.cli('session', 'send-text', s.id, 'exit\r');
    await expect.poll(() => state(core, s.id), { timeout: 1000 }).toBe('exited');
  }).toPass({ timeout: 20_000 });
  return { path: s.cwd, branch: git(s.cwd, 'branch', '--show-current').trim() };
};
const tip = (w: Listed) => git(w.path, 'rev-parse', 'HEAD').trim();
const row = (app: Page, name: string) => app.locator('.tree .row.wt2', { hasText: name });
const line = (app: Page) => app.locator('.grp[data-project="repo"] > .guide > button.row.fin');
const finished = (app: Page) => app.locator('.grp[data-project="repo"] > .guide > .nosg').filter({ has: app.locator('[data-place-icon="done"]') });
const cleanUp = (app: Page) => finished(app).getByRole('button', { name: 'Clean up' });
/** The line opens in place; its group Finished says how many, and its button opens the panel. */
const counts = async (app: Page, n: number, timeout?: number) => {
  await expect(async () => {
    if ((await line(app).getAttribute('aria-expanded', { timeout: 1000 })) === 'false') await line(app).click();
    await expect(finished(app).locator('button.nosh')).toHaveText(`Finished${n}`, { timeout: 1000 });
  }).toPass({ timeout: timeout ?? 15_000 });
};
const tidy = async (app: Page) => {
  if ((await line(app).getAttribute('aria-expanded')) === 'false') await line(app).click();
  await cleanUp(app).click();
};
const panel = (app: Page) => app.getByRole('dialog', { name: /^Tidy/ });
const item = (app: Page, name: string) => panel(app).getByRole('listitem').filter({ hasText: name });
const removes = (frames: Frame[]) => frames.filter((f) => f.request?.op === 'worktree' && f.request.operation === 'remove');
const start = async (app: Page, core: Core, p: string) => {
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app);
};
/** Logs the window's frames; `list` may change the worktrees of a full list, `seen` a snapshot, on its way to the window. */
async function wire(app: Page, list: (all: Record<string, unknown>[]) => void = () => {}, seen: (sessions: Record<string, unknown>[]) => void = () => {}) {
  const frames: Frame[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const lists = new Set<number>();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      if (f) frames.push(f);
      if (f?.request?.op === 'worktree' && f.request.operation === 'list') lists.add(f.id);
      server.send(m);
    });
    server.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m) : null;
      if (r?.event === 'snapshot') return seen(r.sessions), ws.send(JSON.stringify(r));
      if (!r || !lists.has(r.id) || !r.response?.Ok?.worktrees) return ws.send(m);
      list(r.response.Ok.worktrees);
      ws.send(JSON.stringify(r));
    });
  });
  return frames;
}

test.beforeEach(() => test.slow());

test('the_line_counts_the_merged_group: finished folders have no rows, one line counts them and opens the panel; a removal and its zero take the line away', async ({ app, core }) => {
  const p = repo(core);
  const a = closed(core, p, 'done-a');
  const b = closed(core, p, 'done-b');
  create(core, p, 'still-open');
  land(p, a, b);
  const frames = await wire(app);
  await start(app, core, p);
  await expect(line(app)).toHaveText('No session · 2');
  await expect(row(app, 'done-')).toHaveCount(0);
  await expect(row(app, 'still-open')).toBeVisible();
  // The last line of the project's rows.
  expect(await line(app).evaluate((e) => [...e.parentElement!.querySelectorAll('.row')].at(-1) === e)).toBe(true);

  await counts(app, 2);
  await expect(cleanUp(app)).toHaveAttribute('aria-haspopup', 'dialog');
  await cleanUp(app).click();
  await expect(panel(app).getByRole('region', { name: 'Merged (2)' }).getByRole('listitem')).toHaveCount(2);
  expect(removes(frames)).toEqual([]); // the button itself removes nothing
  await panel(app).getByRole('button', { name: 'Cancel' }).click();
  await expect(cleanUp(app)).toBeFocused();

  await tidy(app);
  await item(app, 'done-b').getByRole('checkbox').uncheck();
  await panel(app).getByRole('button', { name: 'Remove 1 selected' }).click();
  await counts(app, 1, 45_000);
  expect([fs.existsSync(a.path), fs.existsSync(b.path)]).toEqual([false, true]);
  // The tip lies beside the request, and the window gives no confirm of its own.
  expect(removes(frames).map((f) => [f.request!.path, f.expected_tip, f.request!.confirm ?? null])).toEqual([[a.path, git(p, 'rev-parse', 'done-a').trim(), null]]);

  await tidy(app);
  await panel(app).getByRole('button', { name: 'Remove 1 selected' }).click();
  await expect(line(app)).toHaveCount(0, { timeout: 45_000 });
  expect(git(p, 'branch', '--list', '--format=%(refname:short)')).toContain('done-b');
});

test('no_folder_is_in_no_list: merged folders with uncommitted files or a running session keep their rows, and the line does not count them', async ({ app, core }) => {
  const p = repo(core);
  const done = closed(core, p, 'done-a');
  const dirty = closed(core, p, 'dirty-b');
  const busy = create(core, p, 'busy-c');
  const deep = create(core, p, 'deep-d');
  land(p, done, dirty, busy, deep);
  fs.writeFileSync(path.join(dirty.path, 'lost.txt'), 'x');
  openIn(core, busy);
  fs.mkdirSync(path.join(deep.path, 'src'));
  core.shell(path.join(deep.path, 'src'), 'below');
  await start(app, core, p);
  await counts(app, 1);
  for (const name of ['dirty-b', 'busy-c', 'deep-d']) await expect(row(app, name), name).toBeVisible();
  await expect(row(app, 'done-a')).toHaveCount(0);
  await tidy(app);
  await expect(panel(app).getByRole('region', { name: 'Merged (1)' }).getByRole('listitem')).toHaveText(/done-a/);
  await expect(item(app, 'dirty-b')).toContainText('1 unsaved file');
});

test('a_session_that_is_not_closed_starts_unchecked: the row says so, and the user\'s own choice stays when a session changes', async ({ app, core }) => {
  const p = repo(core);
  const ended = create(core, p, 'ended-a');
  const calm = closed(core, p, 'calm-b');
  land(p, ended, calm);
  const s = openIn(core, ended);
  core.cli('session', 'send-text', s, 'exit 0\r');
  await expect.poll(() => state(core, s)).toBe('exited');
  await start(app, core, p);
  await tidy(app);
  const box = (name: string) => item(app, name).getByRole('checkbox');
  await expect(item(app, 'ended-a')).toContainText('session not closed');
  await expect(box('ended-a')).not.toBeChecked();
  await expect(box('calm-b')).toBeChecked();
  await box('calm-b').uncheck();
  // The start value of this row changes to checked: a choice the user did not make stays the start's.
  core.windowClose(s);
  await expect(box('ended-a')).toBeChecked();
  await expect(box('calm-b')).not.toBeChecked();
});

test('a_folder_that_moved_stays: a commit made after the list keeps the folder, and its row names the reason', async ({ app, core }) => {
  const p = repo(core);
  const w = closed(core, p, 'moved-a');
  land(p, w);
  await start(app, core, p);
  await tidy(app);
  await expect(item(app, 'moved-a').getByRole('checkbox')).toBeChecked();
  git(w.path, 'commit', '-q', '--allow-empty', '-m', 'one more');
  await panel(app).getByRole('button', { name: 'Remove 1 selected' }).click();
  await expect(panel(app).getByRole('region', { name: 'Needs a decision (1)' })).toContainText('changed since the list', { timeout: 45_000 });
  await expect(item(app, 'moved-a').getByRole('checkbox')).toBeDisabled();
  expect(fs.existsSync(w.path)).toBe(true);
});

test('the_window_never_confirms_commits: work that the core cannot prove is asked for once, without a confirm, and stays', async ({ app, core }) => {
  const p = repo(core);
  const w = closed(core, p, 'claimed-a');
  git(w.path, 'commit', '-q', '--allow-empty', '-m', 'on no trunk');
  // Only the list says merged; the core has no proof of it.
  const frames = await wire(app, (all) => all.forEach((l) => l.path === w.path && Object.assign(l.facts as object, { merged: { tip: tip(w), pr: 52 } })));
  await start(app, core, p);
  await tidy(app);
  await expect(item(app, 'claimed-a')).toContainText('Merged · #52');
  await panel(app).getByRole('button', { name: 'Remove 1 selected' }).click();
  await expect(panel(app).getByRole('region', { name: 'Needs a decision (1)' })).toContainText('commits not on a branch', { timeout: 45_000 });
  expect(removes(frames).map((f) => f.request!.confirm ?? null)).toEqual([null]);
  expect(fs.existsSync(w.path)).toBe(true);
});

test('the_buttons_stay_while_the_list_scrolls: Cancel and Remove are in view at the top and at the end of a long list', async ({ app, core }) => {
  const p = repo(core);
  const w = closed(core, p, 'one-of-many');
  land(p, w);
  await wire(app, (all) => {
    const one = all.find((l) => l.path === w.path);
    if (one) all.push(...Array.from({ length: 40 }, (_, i) => ({ ...one, facts: { ...(one.facts as object), made_at: undefined }, path: `${w.path}-${i}`, branch: `more-${i}` })));
  });
  await start(app, core, p);
  await counts(app, 41);
  await tidy(app);
  const box = panel(app);
  expect(await box.evaluate((e) => e.scrollHeight > e.clientHeight)).toBe(true);
  for (const to of ['top', 'end']) {
    await box.evaluate((e, at) => e.scrollTo(0, at === 'top' ? 0 : e.scrollHeight), to);
    for (const name of ['Cancel', 'Remove 41 selected']) {
      const b = box.getByRole('button', { name });
      await expect(b, `${name} at the ${to}`).toBeInViewport({ ratio: 1 });
      // In view and not under the rows: the press lands on the button.
      expect(await b.evaluate((e) => { const r = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })).toBe(true);
    }
  }
  // At the end the last row is above the buttons, not behind them.
  const last = (await box.getByRole('listitem').last().boundingBox())!;
  expect(last.y + last.height).toBeLessThanOrEqual((await box.locator('.wtacts').boundingBox())!.y + 1);
});

test('the_button_by_keyboard: the arrows reach its group, Tab the button, Enter opens the panel, Escape comes back to it', async ({ app, core, browserName }) => {
  const p = repo(core);
  land(p, closed(core, p, 'done-a'));
  await start(app, core, p);
  await expect(line(app)).toBeVisible();
  await app.locator('.row.head > button.n', { hasText: 'repo' }).focus();
  await app.keyboard.press('End');
  await expect(line(app)).toBeFocused();
  await app.keyboard.press('ArrowRight');
  await expect(finished(app)).toBeVisible();
  await app.keyboard.press('ArrowDown');
  await app.keyboard.press(browserName === 'webkit' ? 'Alt+Tab' : 'Tab'); // WebKit's Tab skips buttons, as Safari's does
  await expect(cleanUp(app)).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(panel(app).getByRole('button', { name: 'Cancel' })).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(panel(app)).toHaveCount(0);
  await expect(cleanUp(app)).toBeFocused();
});

test('clear_finished_takes_what_starts_checked: a merged folder whose session failed keeps its folder', async ({ app, core }) => {
  const p = repo(core);
  const done = closed(core, p, 'done-a');
  const broke = await failed(core, p);
  land(p, done, broke);
  await start(app, core, p);
  await counts(app, 2);
  await app.locator('.grp[data-project="repo"] > .row.head [data-menu]').first().click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Clear finished' }).click();
  await expect.poll(() => fs.existsSync(done.path), { timeout: 45_000 }).toBe(false);
  expect(fs.existsSync(broke.path)).toBe(true);
  await counts(app, 1);
});

test('breaker_clear_finished_keeps_a_commit_on_no_branch: a folder whose own log alone has a commit is not taken as one without commits', async ({ app, core }) => {
  const p = repo(core);
  const stray = closed(core, p, 'stray-a'); // before done-a in the list, so it is handled first
  const done = closed(core, p, 'done-a');
  land(p, stray, done);
  git(stray.path, 'switch', '-q', '--detach');
  git(stray.path, 'commit', '-q', '--allow-empty', '-m', 'on no branch');
  git(stray.path, 'switch', '-q', 'stray-a');
  await start(app, core, p);
  await counts(app, 1);
  await app.locator('.grp[data-project="repo"] > .row.head [data-menu]').first().click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Clear finished' }).click();
  await expect.poll(() => fs.existsSync(done.path), { timeout: 45_000 }).toBe(false);
  expect(fs.existsSync(stray.path)).toBe(true);
});

test('a_commit_on_no_branch_is_named_before_it_is_lost: a commit made on no branch after the list keeps the folder, and the discard question names it', async ({ app, core }) => {
  const p = repo(core);
  const w = closed(core, p, 'stray-a');
  land(p, w);
  await start(app, core, p);
  await tidy(app);
  await expect(item(app, 'stray-a').getByRole('checkbox')).toBeChecked();
  git(w.path, 'switch', '-q', '--detach');
  git(w.path, 'commit', '-q', '--allow-empty', '-m', 'only in this folder');
  git(w.path, 'switch', '-q', 'stray-a');
  await panel(app).getByRole('button', { name: 'Remove 1 selected' }).click();
  await expect(panel(app).getByRole('region', { name: 'Needs a decision (1)' })).toContainText('commits not on a branch', { timeout: 45_000 });
  await item(app, 'stray-a').getByRole('button', { name: 'Resolve' }).click();
  await app.getByRole('menuitem', { name: /^Discard and remove/ }).click();
  const sheet = app.getByRole('alertdialog', { name: 'stray-a has unsaved work' });
  await expect(sheet).toContainText('Not on any branch');
  await expect(sheet).toContainText('only in this folder');
  await sheet.getByRole('button', { name: 'Cancel' }).click();
  expect(fs.existsSync(w.path)).toBe(true);
});

test('too_many_lost_commits_say_so: over 200 commits on no branch keep the folder, and the panel says why', async ({ app, core }) => {
  const p = repo(core);
  const w = closed(core, p, 'stray-a');
  land(p, w);
  await start(app, core, p);
  await tidy(app);
  await expect(item(app, 'stray-a').getByRole('checkbox')).toBeChecked();
  git(w.path, 'switch', '-q', '--detach');
  for (let n = 0; n <= 200; n++) git(w.path, 'commit', '-q', '--allow-empty', '-m', `lost ${n}`);
  git(w.path, 'switch', '-q', 'stray-a');
  await panel(app).getByRole('button', { name: 'Remove 1 selected' }).click();
  await expect(panel(app).getByRole('region', { name: 'Needs a decision (1)' })).toContainText('too many to show', { timeout: 45_000 });
  await item(app, 'stray-a').getByRole('button', { name: 'Resolve' }).click();
  await app.getByRole('menuitem', { name: /^Discard and remove/ }).click();
  await expect(app.getByRole('status').filter({ hasText: /^Could not remove stray-a: .*too many to show/ })).toBeVisible({ timeout: 45_000 });
  expect(fs.existsSync(w.path)).toBe(true);
});

test('a_squash_merged_folder_goes_with_the_others: the merged pull request is its proof, and one press removes both', async ({ app, core }) => {
  const p = repo(core);
  const plain = closed(core, p, 'done-a');
  const squash = closed(core, p, 'squash-b');
  land(p, plain);
  git(squash.path, 'commit', '-q', '--allow-empty', '-m', 'on the trunk under another commit');
  const url = 'https://github.com/acme/app/pull/12';
  const rows = JSON.stringify([{ number: 12, url, state: 'MERGED', baseRefName: 'main', headRefOid: tip(squash) }]);
  fs.writeFileSync(path.join(core.home, 'bin/gh'), `#!/bin/sh\ncase "$*" in *'--state merged'*) echo '${rows}' ;; *) echo '[]' ;; esac\n`, { mode: 0o700 });
  // Live status on, this repository shown and the window in front, as the user's own settings and pages say it.
  const live = [{ op: 'pr_live_set', on: true }, { op: 'pr_watch', url, on: true }, { op: 'pr_front', front: true }];
  const removed: Frame[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    let told = false;
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.operation === 'remove') removed.push(f);
      if (!told) live.forEach((request, i) => server.send(JSON.stringify({ id: 9_000_000 + i, request })));
      told = true;
      server.send(f?.request?.op === 'pr_front' ? JSON.stringify({ ...f, request: { ...f.request, front: true } }) : m);
    });
    server.onMessage((m) => {
      if (typeof m !== 'string' || !(JSON.parse(m).id >= 9_000_000)) ws.send(m);
    });
  });
  await start(app, core, p);
  // The first list asks GitHub; a later one has the answer.
  await expect(async () => {
    await app.reload();
    await counts(app, 2, 5000);
  }).toPass({ timeout: 45_000 });
  await tidy(app);
  await expect(item(app, 'squash-b')).toContainText('Merged · #12');
  await panel(app).getByRole('button', { name: 'Remove 2 selected' }).click();
  await expect(line(app)).toHaveCount(0, { timeout: 45_000 });
  expect([fs.existsSync(plain.path), fs.existsSync(squash.path)]).toEqual([false, false]);
  expect(git(p, 'branch', '--list', '--format=%(refname:short)')).toContain('squash-b');
  expect(removed.map((f) => f.request!.confirm ?? null)).toEqual([null, null]);
});

test('another_mac_is_another_folder: merged work here keeps no finished row of the same path on another Mac', async ({ app, core }) => {
  const p = repo(core);
  const dirty = closed(core, p, 'dirty-b');
  land(p, dirty);
  fs.writeFileSync(path.join(dirty.path, 'lost.txt'), 'x');
  let away = false; // openWindow knows only the sessions of this core
  await wire(app, undefined, (all) => {
    if (!away) return;
    const here = all.find((s) => s.cwd === dirty.path);
    if (here) all.push({ ...here, id: 'away-1', label: 'away-c', machine: 'mini' });
    // A project with closed sessions alone has no rows at all: one session runs there.
    const runs = all.find((s) => s.cwd === p);
    if (runs) all.push({ ...runs, id: 'away-2', label: 'away-live', cwd: `${dirty.path}-live`, machine: 'mini' });
  });
  await start(app, core, p);
  away = true;
  await app.reload();
  await expect(row(app, 'dirty-b')).toBeVisible(); // its uncommitted file keeps the row of this Mac
  await expect(row(app, 'away-live')).toBeVisible();
  await expect(row(app, 'away-c')).toHaveCount(0);
});

test('the_line_is_for_this_mac: a project block that only another Mac has sessions in shows no line; a shared block keeps it', async ({ app, core }) => {
  const p = repo(core);
  land(p, create(core, p, 'done-a')); // no session of this Mac was ever in it
  create(core, p, 'still-open');
  let on: 'here' | 'both' | 'away' = 'here'; // openWindow knows only the sessions of this core
  await wire(app, (all) => all.forEach((l) => l.branch === 'done-a' && delete (l.facts as { made_at?: number }).made_at), (all) => {
    const mine = all.filter((s) => s.project === p);
    if (on === 'both') all.push(...mine.map((s) => ({ ...s, id: `away-${s.id}`, label: 'away-shell', machine: 'mini' })));
    if (on === 'away') for (const s of mine) s.machine = 'mini';
  });
  await start(app, core, p);
  await counts(app, 1);
  on = 'both';
  await app.reload();
  await counts(app, 1);
  on = 'away';
  await app.reload();
  await expect(row(app, 'still-open')).toBeVisible(); // the list of folders is there
  await expect(line(app)).toHaveCount(0);
});

test('one_mark_does_not_hide_a_folder: merged work with uncommitted files leaves the tree only when all its sessions are marked done', async ({ app, core }) => {
  const p = repo(core);
  const w = create(core, p, 'dirty-b');
  const ids = [0, 1].map(() => {
    const id = openIn(core, w);
    core.windowClose(id);
    return id;
  });
  expect(new Set(ids).size).toBe(2);
  land(p, w);
  create(core, p, 'still-open');
  fs.writeFileSync(path.join(w.path, 'lost.txt'), 'x');
  await start(app, core, p);
  const marked = async (done: string[]) => {
    await app.evaluate((v) => localStorage.setItem('nunchiro.settled.v1', JSON.stringify(v)), done);
    await app.reload();
    await expect(row(app, 'still-open')).toBeVisible();
  };
  await marked(ids.slice(0, 1));
  await expect(row(app, 'dirty-b')).toBeVisible();
  await marked(ids);
  await expect(row(app, 'dirty-b')).toHaveCount(0);
});
