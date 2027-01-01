import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { busyShell, openBoard, overlay, seed } from './fixtures/board/coord';
import { bucketOf, firstRequestOf } from '../src/board/watch';
import type { Card, Column } from '../src/board/model';

const COLS: Column[] = [
  { id: 'todo', title: 'To do', states: [], needs_decision: false },
  { id: 'working', title: 'Working', states: ['working'], needs_decision: false },
  { id: 'review', title: 'Review', states: ['review'], needs_decision: false },
  { id: 'done', title: 'Done', states: ['done'], needs_decision: false },
];

const manualCard = (column: string, extra: Partial<Card> = {}): Card => ({
  id: 'm1',
  source: 'manual',
  title: 'Task',
  note: '',
  session_id: null,
  project: '/p',
  column,
  state: null,
  stale: false,
  updated_at: 1,
  ...extra,
});

const card = (app: Page, title: string) => app.locator('.board .wcard').filter({ has: app.locator('.wtt', { hasText: new RegExp(`^${title}$`) }) });
const detail = (app: Page) => app.getByRole('complementary', { name: 'Card detail' });

test.beforeEach(async ({ app }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
});

test('bucketOf_and_firstRequestOf: planned Lead tasks sit in To do while ended working tasks stay Idle; firstRequestOf skips briefs and wake lines', () => {
  expect(bucketOf(manualCard('todo', { task: 't1' }), COLS)).toBe('next');
  expect(bucketOf(manualCard('working', { task: 't1' }), COLS)).toBe('next');
  expect(bucketOf(manualCard('working', { task: 't1', attachments: [{ session_id: 'w1', role: 'build', label: null, state: null }] }), COLS)).toBe('idle');

  const events = [
    { data: { kind: 'message', role: 'user', text: 'You are Bob, a teammate of this user in Nunchiro.\nDo your job.' } },
    { data: { kind: 'message', role: 'user', text: 'worker w1 done; report says: "ok"' } },
    { data: { kind: 'message', role: 'user', text: 'Add rate limiting to the upload endpoint\nKeep existing tests green.' } },
    { data: { kind: 'message', role: 'assistant', text: 'Added token bucket limiter and tests.' } },
  ];
  expect(firstRequestOf(events)).toBe('Add rate limiting to the upload endpoint');
});

test('non_lead_card_brief: shows first user request in Goal and last assistant reply in Now', async ({ app, core }) => {
  const dir = core.project('demo');
  const s = busyShell(core, dir, 'worker');
  seed(core, [{ id: 'm1', title: 'Upload limiter', column: 'working', attachments: [{ session_id: s.id, role: 'build' }] }]);
  await overlay(app, {
    ops: {
      chat_page: () => ({
        page: {
          events: [
            { data: { kind: 'message', role: 'user', text: 'Add rate limiting to the upload endpoint' } },
            { data: { kind: 'message', role: 'assistant', text: 'Token bucket limiter is in place.' } },
          ],
        },
      }),
    },
  });
  await openBoard(app, core);
  await card(app, 'Upload limiter').click();
  const d = detail(app);
  await expect(d.getByRole('region', { name: 'Goal' })).toContainText('Add rate limiting to the upload endpoint');
  await expect(d.locator('.wd-now')).toContainText('Token bucket limiter is in place.');
});

test('snapshot_accept_and_waiting_steps: Goal reads card.accept without task list and waiting task with work shows step bars', async ({ app, core }) => {
  const dir = core.project('demo');
  const w = core.shell(dir, 'alice');
  const now = Date.now();
  fs.writeFileSync(
    path.join(core.home, 'ledger.json'),
    JSON.stringify({
      version: 1,
      next: 4,
      tasks: [
        { id: 't1', place: dir, title: 'Base migration', created: now - 60_000, updated: now },
        {
          id: 't2',
          place: dir,
          title: 'Add indexes',
          created: now - 50_000,
          updated: now,
          after: ['t1'],
          accept: ['Zero downtime migration', 'Index used in query plan'],
          seats: [{ session: w.id, name: 'alice', role: 'builder', writes: true, at: now - 30_000 }],
        },
      ],
    }),
  );
  await openBoard(app, core);
  await expect(card(app, 'Add indexes').locator('.wsteps > i')).toHaveCount(5);
  await card(app, 'Add indexes').click();
  const goal = detail(app).getByRole('region', { name: 'Goal' });
  await expect(goal).toContainText('Zero downtime migration');
  await expect(goal).toContainText('Index used in query plan');
});

for (const joined of [false, true]) {
  test(`remote_session_same_path joined=${joined} reads no local room or tasks`, async ({ app, core }) => {
    const dir = core.project('demo');
    core.shell(dir, 'local');
    const remote = busyShell(core, dir, 'Remote run');
    const calls: string[] = [];
    await overlay(app, {
      session: s => s.id === remote.id ? { ...s, machine: 'portable', joined: joined ? dir : undefined } : s,
      forward: {
        room_read: r => (calls.push('room'), r),
        task: r => (r.operation === 'list' && calls.push('tasks'), r),
      },
    });
    await openBoard(app, core);
    calls.length = 0;
    await card(app, 'Remote run').click();
    await detail(app).getByRole('tab', { name: 'Conversation' }).click();
    await expect(detail(app).getByRole('tabpanel', { name: 'Conversation' }).locator('.wd-empty')).toBeVisible();
    expect(calls).toEqual([]);
  });
}

test('conversation_tab_on_all_projects_isolates_tagged_messages', async ({ app, core }) => {
  const dir = core.project('plain');
  core.shell(dir, 'local');
  const shared = busyShell(core, dir, 'shared');
  const now = Date.now();
  fs.writeFileSync(
    path.join(core.home, 'ledger.json'),
    JSON.stringify({
      version: 1,
      next: 5,
      tasks: [
        { id: 't1', place: dir, title: 'Task One', created: now - 20_000, updated: now, seats: [{ session: shared.id, name: 'shared', role: 'builder', writes: true, at: now }] },
        { id: 't2', place: dir, title: 'Task Two', created: now - 10_000, updated: now, seats: [{ session: shared.id, name: 'shared', role: 'builder', writes: true, at: now }] },
      ],
    }),
  );
  await overlay(app, {
    session: s => s.id === shared.id ? { ...s, machine: 'portable' } : s,
    ops: {
      room_read: () => ({
        messages: [
          { id: 'r1', ts: now - 5_000, from: 'lead-1', to: shared.id, body: 'Only for Task One', task: 't1' },
          { id: 'r2', ts: now - 4_000, from: 'lead-1', to: shared.id, body: 'Only for Task Two', task: 't2' },
        ],
        names: { 'lead-1': 'Lead' },
        delivery: {},
      }),
    },
  });
  await openBoard(app, core);
  await card(app, 'Task One').click();
  const d = detail(app);
  await d.getByRole('tab', { name: 'Conversation' }).click();
  const conv = d.getByRole('tabpanel', { name: 'Conversation' });
  await expect(conv).toContainText('Only for Task One');
  await expect(conv).not.toContainText('Only for Task Two');
  await card(app, 'Task Two').click();
  await d.getByRole('tab', { name: 'Conversation' }).click();
  await expect(conv).toContainText('Only for Task Two');
  await expect(conv).not.toContainText('Only for Task One');
});

test('clickable_pr_chip_in_any_column_opens_pr_view_and_escape_keeps_board_open', async ({ app, core }) => {
  const dir = core.project('demo');
  const w = core.shell(dir, 'alice');
  const now = Date.now();
  fs.writeFileSync(
    path.join(core.home, 'ledger.json'),
    JSON.stringify({
      version: 1,
      next: 4,
      tasks: [
        {
          id: 't1',
          place: dir,
          title: 'Needs review PR',
          created: now - 60_000,
          updated: now,
          seats: [{ session: w.id, name: 'alice', role: 'builder', writes: true, at: now }],
          links: [{ kind: 'pr', repo: 'o/r', number: 905, seen: 'open', seen_at: now }],
          ask: { id: 'a1', text: 'Ship this?', by: w.id, at: now },
        },
      ],
    }),
  );
  await overlay(app, {
    ops: {
      pr_view: () => ({
        view: {
          number: 905,
          title: 'Ship the fix',
          body: '',
          url: 'https://github.com/o/r/pull/905',
          state: 'OPEN',
          draft: false,
          author: 'alice',
          head: 'abcdef1234',
          head_ref: 'fix',
          base_ref: 'main',
          checks: 'pass',
          mergeable: 'MERGEABLE',
          review: '',
          additions: 4,
          deletions: 1,
          labels: [],
          reviewers: [],
          timeline: [],
          files: [],
          diff: '',
          diff_cut: false,
          failed: [],
        },
      }),
    },
  });
  await openBoard(app, core);
  const chip = card(app, 'Needs review PR').locator('button.wpr');
  await expect(chip).toBeVisible();
  await expect(chip).toHaveText('#905');
  await chip.click();
  const dlg = app.getByRole('dialog', { name: 'Pull request' });
  await expect(dlg).toBeVisible();
  await expect(dlg).toContainText('Ship the fix');
  await expect(detail(app)).toHaveCount(0);
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  await expect(app.locator('.board')).toBeVisible();
});
