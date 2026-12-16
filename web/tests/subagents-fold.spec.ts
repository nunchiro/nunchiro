// A session's transcript sub-agents in the sidebar (spec §1.1, §1.7): by default they have no row and are not read; the
// View menu's "Show running subagents in sidebar" reads them and lists the running ones one step in under their own
// session, which becomes a Lead with a `· N` pill. A real core, a fake Claude whose transcript the test writes, and the
// tree's own rows; showing or hiding them never sends anything to the agent.
import fs from 'node:fs';
import { append, ChatCore, expect, rec, test } from './fixtures/chat/harness';
import type { Page } from '@playwright/test';
import { openQuiet, seed } from './tree-seed';
import { patchSnapshots } from './visual/compare';

/** A launch record as a real transcript writes it, optionally dated (`msAgo` before now) and otherwise undated. */
const launch = (id: string, name: string, label: string, msAgo?: number) => ({
  ...rec.use(id, name, { description: label, prompt: 'look' }),
  ...(msAgo === undefined ? {} : { timestamp: new Date(Date.now() - msAgo).toISOString() }),
});
const sideEnd = (id: string) => ({ type: 'assistant', isSidechain: true, parentToolUseID: id, message: { stop_reason: 'end_turn', content: [] }, uuid: `side-${id}` });

/** Two children under `a` and one under `b`, in their own projects' main folders. */
function seedChildren(core: ChatCore) {
  const a = core.chat('alpha');
  openQuiet(core); // idle projects sit in the quiet line until it is opened
  const b = core.chat('beta');
  append(a.file, launch('t1', 'Task', 'Explore: find ssh -G callers', 90_000), launch('t2', 'Agent', 'Plan: page layout', 90_000), sideEnd('t2'));
  append(b.file, launch('t3', 'Task', 'Review: delivery keys', 90_000));
  return { a: { ...a, project: core.project('alpha') }, b: { ...b, project: core.project('beta') } };
}

const kidsOf = (app: Page, id: string) => app.locator(`.tree .l2[data-owner="${id}"] > button[data-kid]`);
const rowOf = (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"]`);
async function showKids(app: Page, on = true) {
  await app.getByRole('button', { name: 'View options' }).click();
  const item = app.getByRole('menu', { name: 'View options' }).getByRole('menuitemcheckbox', { name: 'Show running subagents in sidebar' });
  if ((await item.getAttribute('aria-checked')) !== String(on)) await item.click();
  else await app.keyboard.press('Escape');
}
/** The `subagents` reads the window sends, by session id. */
function reads(app: Page) {
  const asked: string[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', (f) => {
      if (typeof f.payload !== 'string' || !f.payload.includes('"subagents"')) return;
      const request = (JSON.parse(f.payload) as { request?: { op?: string; id?: string } }).request;
      if (request?.op === 'subagents' && request.id) asked.push(request.id);
    }),
  );
  return asked;
}
const ready = (app: Page) => expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();

test('default_view_hides_and_reads_nothing: with the toggle off no child has a row, the pill still counts the running ones from the snapshot, and no session is read', async ({ app, chatCore }) => {
  const { a } = seedChildren(chatCore);
  const asked = reads(app);
  await app.clock.install();
  await app.goto('/');
  await ready(app);
  await expect(rowOf(app, a.id)).toBeVisible();
  await app.clock.runFor(11_000); // two of the 5 s read periods
  await expect(app.locator('.tree .l2, .tree [data-kid]')).toHaveCount(0);
  await expect(rowOf(app, a.id).locator('.cpill')).toHaveText('· 1'); // the core's own count, sent with every snapshot: no read
  expect(asked).toEqual([]); // the scale rule: no per-session read for rows that are not shown
});

test('toggle_lists_running_children_under_their_own_session: one step in, the Lead pill counts them, an ended one stays out', async ({ app, chatCore }) => {
  const { a, b } = seedChildren(chatCore);
  await app.goto('/');
  await ready(app);
  await showKids(app);
  // alpha launched two and one ended: one running row; beta's one is beta's own.
  await expect(kidsOf(app, a.id)).toHaveCount(1);
  await expect(kidsOf(app, a.id).first()).toHaveAttribute('data-label', 'Explore: find ssh -G callers');
  await expect(kidsOf(app, b.id)).toHaveCount(1);
  await expect(kidsOf(app, b.id).first()).toHaveAttribute('data-label', 'Review: delivery keys');
  await expect(app.locator(`.tree .l2[data-owner="${b.id}"] [data-label="Plan: page layout"]`)).toHaveCount(0);
  await expect(app.locator('.tree [data-label="Plan: page layout"]')).toHaveCount(0); // ended: Lineage only
  // The session is a Lead: its face and a `· N` pill that equals its hidden rows.
  await expect(rowOf(app, a.id)).toHaveAttribute('data-lead', '');
  await expect(rowOf(app, a.id).locator('.cpill')).toHaveText('· 1');
  // The row grammar: a running child's slot is its elapsed H:MM and the work mark, one step in from its Lead.
  const kid = kidsOf(app, a.id).first();
  await expect(kid).toHaveAttribute('data-mark', 'work');
  await expect(kid.locator('.rslot-t')).toHaveText(/^\d+:\d\d$/);
  expect((await kid.boundingBox())!.x).toBeGreaterThan((await rowOf(app, a.id).boundingBox())!.x);
  // Off again: the rows go; the pill keeps the core's count, so a Lead with hidden children still says so.
  await showKids(app, false);
  await expect(app.locator('.tree .l2')).toHaveCount(0);
  await expect(rowOf(app, a.id).locator('.cpill')).toHaveText('· 1');
});

test('unknown_child_not_working: a child nobody reported a state or a launch time for gets no row and no count', async ({ app, chatCore }) => {
  // A launch record with no `timestamp` is a child the transcript does not date and never ended: truly unknown, which
  // the tree must not dress up as running.
  const c = chatCore.chat('gamma');
  openQuiet(chatCore);
  append(c.file, rec.use('t1', 'Task', { description: 'Explore: find ssh -G callers', prompt: 'look' }));
  const asked = reads(app);
  await app.goto('/');
  await ready(app);
  await showKids(app);
  await expect.poll(() => asked.includes(c.id)).toBe(true);
  await app.waitForTimeout(300); // the read's reply lands
  await expect(app.locator('.tree [data-kid]')).toHaveCount(0);
  await expect(rowOf(app, c.id).locator('.cpill')).toHaveCount(0);
});

test('idle_session_not_reread: a session at rest is read at once and on the next timed read, then left alone; one with a child still running is read on', async ({ app, chatCore }) => {
  // Idle CPU: every read makes the core parse the transcript's tail again, and an idle agent writes nothing to it.
  const a = chatCore.chat('alpha');
  openQuiet(chatCore);
  const b = chatCore.chat('beta');
  append(a.file, launch('t1', 'Task', 'Explore: find ssh -G callers', 90_000), sideEnd('t1')); // ended
  append(b.file, launch('t2', 'Task', 'Review: delivery keys', 90_000)); // still running
  const asked = reads(app);
  await app.goto('/');
  await ready(app);
  await showKids(app);
  await expect(kidsOf(app, b.id)).toHaveCount(1);
  await expect(kidsOf(app, a.id)).toHaveCount(0);
  // Five reads of beta (the first at once, then one every 5 s): alpha was in the first and the next timed one only.
  await expect.poll(() => asked.filter((id) => id === b.id).length, { timeout: 35_000 }).toBeGreaterThanOrEqual(5);
  expect(asked.filter((id) => id === a.id).length).toBe(2);
  await expect(kidsOf(app, b.id)).toHaveCount(1); // the row keeps what its last read found
});

test('subagent_rows_never_send: toggling, hover and focus write nothing to the agent or the transcript', async ({ app, chatCore }) => {
  const { a } = seedChildren(chatCore);
  await app.goto('/');
  await ready(app);
  const before = fs.readFileSync(a.file);
  await showKids(app);
  await expect(kidsOf(app, a.id)).toHaveCount(1);
  await kidsOf(app, a.id).first().hover();
  await kidsOf(app, a.id).first().focus();
  await app.locator('.grp[data-project="alpha"]').getByRole('button', { name: 'Running agents: 1. Show them in Lineage' }).hover(); // the pill's own hit target
  await showKids(app, false);
  await expect(kidsOf(app, a.id)).toHaveCount(0);
  await expect.poll(() => fs.readFileSync(a.file).equals(before), { timeout: 3000 }).toBe(true);
  // The session saw no keystroke: the fake agent echoes nothing after its banner, and its screen still ends at it.
  const screen = chatCore.screen(a.id);
  expect(screen).not.toMatch(/answered/);
  expect(screen).toContain('fake chat agent');
});

test('subagent_permission_once_on_parent: a child permission stays exactly one decision on the parent, hidden or shown', async ({ app, chatCore }) => {
  const { a } = seedChildren(chatCore);
  // The parent waits on a permission (a fake cannot raise a real one, so the snapshot carries it, as tree-rows does).
  await patchSnapshots(app, { alpha: { waiting: 'permission' } });
  await app.goto('/');
  await ready(app);
  const decisions = () => chatCore.cli('snapshot', '--json').sessions.flatMap((s: { pending: unknown[] }) => s.pending).length;
  // The waiting row is the parent's own, and the head counts one waiting.
  // Its bar says it waits; with its children shown the parent is a Lead, whose face ring says it instead.
  const row = `.tree button.row.wt2[data-menu-session="${a.id}"]`;
  const waiting = app.locator(`${row}[data-mark="need"], ${row}:has(.lface[data-ring="need"])`);
  await expect(waiting).toHaveCount(1);
  await expect(app.locator('.grp[data-project="alpha"] .row.head .hbars > .hb[data-tone="need"]')).toHaveAttribute('data-n', '1');
  await showKids(app);
  await expect(kidsOf(app, a.id)).toHaveCount(1);
  await expect(waiting).toHaveCount(1);
  await showKids(app, false);
  // Showing and hiding children created no queue item and offers no answer control of its own.
  expect(decisions()).toBe(0);
  await expect(app.locator(`.grp[data-project="alpha"] [data-answer], .grp[data-project="alpha"] .choices`)).toHaveCount(0);
});

test('subagent_tree_groups_preserved: groups, pins and folds keep their place when Level 2 rows appear', async ({ app, chatCore }) => {
  const { a, b } = seedChildren(chatCore);
  seed(chatCore, { op: 'group_create', name: 'Web', project: a.project }, { op: 'pin', project: b.project, pinned: true }, { op: 'fold', key: 'group:Web', folded: true });
  await app.goto('/');
  await ready(app);
  await app.mouse.move(900, 400);
  const at = (l: import('@playwright/test').Locator) => l.evaluate((e) => { const r = e.getBoundingClientRect(); return [r.x, r.width].map(Math.round).join(','); });
  const heads = [app.locator('.grp[data-project="beta"] .row.head'), app.locator('.pgrp[data-group="Web"] .ghead')];
  const before = await Promise.all(heads.map(at));
  await showKids(app);
  await app.mouse.move(900, 400);
  await expect(kidsOf(app, b.id)).toHaveCount(1);
  // The group stays folded over alpha's session, so its children are not drawn: folding is the group's.
  await expect(app.locator('.pgrp[data-group="Web"] .l2')).toHaveCount(0);
  expect(await Promise.all(heads.map(at))).toEqual(before);
  const order = await app.locator('.tree .grp[data-project]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.project));
  expect(order).toEqual(['beta']);
});
