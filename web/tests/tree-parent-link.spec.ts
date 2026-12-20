// V2.5-30 (ticket 160, needs 145), then two levels (docs/design/tree-and-permissions.md): workers, to any depth, belong to
// the top-level session that started them. That Lead carries a `· N` pill; the View menu's "Show running subagents in
// sidebar" lists them under it. The links come from a real core: each child is started with its parent session's token.
import fs from 'node:fs';
import path from 'node:path';
import { Core, expect, nunchiro, test } from './fixtures';
import { openQuiet } from './tree-seed';
import { sessionKids, type Linked } from '../src/tree/state';
import type { Page } from '@playwright/test';

/** A shell session that prints its token, started by `token`'s session (or the owner); returns its id and token. */
async function start(core: Core, project: string, label: string, token?: string) {
  const env = token ? { ...core.env, NUNCHIRO_TOKEN: token } : core.env;
  const args = ['session', 'start', '--kind', 'shell', '--project', project, '--label', label, '--', '/bin/sh', '-c', 'printf "TOKEN:%s\\n" "$NUNCHIRO_TOKEN"; exec cat'];
  const id = (JSON.parse(nunchiro(env, args)).session as { id: string }).id;
  let own = '';
  await expect.poll(() => (own = /TOKEN:(\S+)/.exec(core.read(id))?.[1] ?? '')).not.toBe('');
  return { id, token: own };
}

/** A Lead row's count pill (its running children). */
const count = (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"] .cpill`);
const kidRows = (app: Page, id: string) => app.locator(`.tree .l2[data-owner="${id}"] button.row.wt2`);
const rowOf = (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"]`);
async function showKids(app: Page, on: boolean) {
  await app.getByRole('button', { name: 'View options' }).click();
  const item = app.getByRole('menu', { name: 'View options' }).getByRole('menuitemcheckbox', { name: 'Show running subagents in sidebar' });
  if ((await item.getAttribute('aria-checked')) !== String(on)) await item.click();
  else await app.keyboard.press('Escape');
}

test('tree_nests_workers_under_coordinator: two levels; the coordinator counts both, the toggle lists both under it', async ({ app, core }) => {
  // Each in its own folder, as workers in their own worktrees are.
  openQuiet(core);
  const coordinator = await start(core, core.project('orch'), 'coordinator');
  const worker = await start(core, core.project('w1'), 'worker', coordinator.token);
  const sub = await start(core, core.project('w2'), 'sub-worker', worker.token);
  await app.goto('/');
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  // By default the children have no rows; the coordinator is a Lead whose pill counts every running descendant.
  await expect(rowOf(app, coordinator.id)).toHaveAttribute('data-lead', '');
  await expect(count(app, coordinator.id)).toHaveText('· 2');
  for (const id of [worker.id, sub.id]) await expect(rowOf(app, id)).toHaveCount(0);
  await showKids(app, true);
  const rows = kidRows(app, coordinator.id);
  await expect(rows).toHaveCount(2);
  expect(await rows.evaluateAll((es) => es.map((e) => (e as HTMLElement).dataset.menuSession).sort())).toEqual([worker.id, sub.id].sort());
  // Level 2 is one step in, for any depth: never a third level.
  const [lead, w, s2] = [(await rowOf(app, coordinator.id).boundingBox())!, (await rows.nth(0).boundingBox())!, (await rows.nth(1).boundingBox())!];
  expect(w.x).toBeGreaterThan(lead.x);
  expect(s2.x).toBe(w.x);
  await showKids(app, false);
  await expect(kidRows(app, coordinator.id)).toHaveCount(0);
});

test('closed coordinator: its workers are ordinary sessions again, each a tab of its own project, and nest under nothing', async ({ app, core }) => {
  openQuiet(core);
  const coordinator = await start(core, core.project('orch'), 'coordinator');
  const worker = await start(core, core.project('w1'), 'worker', coordinator.token);
  core.cli('session', 'close', coordinator.id);
  await app.goto('/');
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await expect(app.locator('.grp[data-project="w1"]')).toBeVisible();
  await expect(count(app, coordinator.id)).toHaveCount(0);
  await expect(rowOf(app, worker.id)).toHaveCount(0);
  await app.locator('.grp[data-project="w1"] .row.head .n b').click();
  await expect(app.locator(`.tab[data-tab="${worker.id}"]`)).toBeVisible();
});

// A fake Claude that fails once `<folder>/end` exists.
const ENDING = `#!/bin/sh
if [ "$1" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi
if [ "$1 $2" = "auth status" ]; then exit 2; fi # the core's status check runs outside the folder: without this it waits for \`end\` for ever
printf 'fake worker\\r\\n'
while [ ! -f end ]; do sleep 0.05; done
exit 3
`;

// Ticket 286 r5, then two levels: a worker whose agent failed stays with its Lead (the red pill and Level 2) while it counts
// on the red bar, and never comes back as a Level 1 row. Only a failed worker keeps its shell (a clean end closes it:
// agent_exit_shell.rs), so the fake agent fails.
test('failed_worker_stays_with_its_lead: a failed worker keeps its place on the Lead\'s pill and Level 2, and gets no row of its own', async ({ app, core }) => {
  openQuiet(core);
  fs.writeFileSync(path.join(core.home, 'bin/claude'), ENDING, { mode: 0o700 });
  const coordinator = await start(core, core.project('orch'), 'coordinator');
  const folder = core.project('w1');
  const worker = (JSON.parse(nunchiro({ ...core.env, NUNCHIRO_TOKEN: coordinator.token }, ['session', 'start', '--kind', 'claude', '--project', folder, '--label', 'worker'])).session as { id: string }).id;
  await app.goto('/');
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await showKids(app, true);
  await expect(kidRows(app, coordinator.id)).toHaveCount(1);
  await expect(count(app, coordinator.id)).toHaveText('· 1');
  fs.writeFileSync(path.join(folder, 'end'), '');
  await expect(kidRows(app, coordinator.id)).toHaveAttribute('data-mark', 'fail', { timeout: 15_000 });
  await expect(count(app, coordinator.id)).toHaveAttribute('data-tone', 'fail');
  await showKids(app, false);
  await expect(rowOf(app, worker)).toHaveCount(0);
  const now = (core.cli('snapshot', '--json').sessions as { id: string; state: string; agent_ended?: boolean }[]).find((x) => x.id === worker);
  expect(now).toMatchObject({ state: 'running', agent_ended: true });
});

let n = 0;
const s = (id: string, parent?: string): Linked =>
  ({ id, parent, kind: 'shell', project: '/p', cwd: '/p', label: id, state: 'running', agent_version: null, untested: false, pid: ++n, attention: { working: false, waiting: false, stale: false, failed: false, last_activity: 0 }, pending: [] }) as Linked;
const ids = (m: Map<string, Linked[]>) => Object.fromEntries([...m].map(([k, v]) => [k, v.map((x) => x.id)]));

test('tree_parent_cycle_and_orphan: a cycle is cut, a dangling parent leaves the row at top level', () => {
  // a <-> b is a cycle; c hangs off a; d's parent is gone; e is its own parent; f -> g -> h is a plain chain.
  const tree = sessionKids([s('a', 'b'), s('b', 'a'), s('c', 'a'), s('d', 'gone'), s('e', 'e'), s('f'), s('g', 'f'), s('h', 'g')]);
  expect(ids(tree)).toEqual({ a: ['c'], f: ['g'], g: ['h'] });
  // A closed coordinator (kept in the list for undo) is a dangling parent too; a closed worker nests nowhere.
  const closed = (x: Linked): Linked => ({ ...x, state: 'closed' });
  expect(ids(sessionKids([closed(s('k')), s('l', 'k'), s('m'), closed(s('o', 'm'))]))).toEqual({});
  expect(sessionKids([])).toEqual(new Map());
});
