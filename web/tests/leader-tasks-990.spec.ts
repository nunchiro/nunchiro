// Lead counts, permission routing and rules while inspecting a project on the Board.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { test as plain } from '@playwright/test';
import { nowState, type TaskView } from '../src/lead/tasks';
import { withoutFront } from '../src/tree/decisions';
import { status, type Session } from '../src/types';
import { type Core, expect, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam, repo, tokenClaude } from './leader-990';
import { rulesPanel } from './settings-nav';

const min = (n: number) => Date.now() - n * 60_000;
// A task closed n minutes ago, but never before today's midnight: the "closed today" fold was empty for runs between
// 00:00 and 00:55 (later n stays earlier).
const closedAt = (n: number) => Math.max(min(n), new Date().setHours(0, 0, 0, 0) + (60 - n) * 1000);
type Ids = Record<'tax' | 'disc' | 'rev' | 'search' | 'probe', string>;
const tasksOf = (project: string, s: Ids) => {
  const seat = (session: string, name: string, role = 'builder') => ({ session, name, role, writes: role === 'builder', at: min(30) });
  const base = (id: string, title: string, updated: number) => ({ id, place: project, title, created: min(60), updated });
  return [
    { ...base('t1', 'tax', min(1)), worktrees: [`${project}-tax`], seats: [seat(s.tax, 'tax')], live: [s.tax], state: 'needs' },
    { ...base('t2', 'discount', min(6)), worktrees: [`${project}-discount`], seats: [seat(s.disc, 'discount'), seat(s.rev, 'Reviewer · discount', 'reviewer')], live: [s.disc, s.rev], review: { revision: 'a', pass: true, by: s.rev, name: 'Reviewer · discount', at: min(8) }, stale: true, state: 'review' },
    { ...base('t3', 'login', min(9)), seats: [seat(s.disc, 'login')], review: { revision: 'b', pass: false, note: 'Add a test for the empty code.', by: s.rev, name: 'review-login', at: min(9) }, state: 'changes' },
    { ...base('t4', 'search', min(3)), seats: [seat(s.search, 'search')], live: [s.search], state: 'working' },
    { ...base('t5', 'docs', min(20)), review: { revision: 'c', pass: true, by: 'user', name: 'review-docs', at: min(20) }, state: 'approved' },
    { ...base('t6', 'why is checkout slow?', min(40)), seats: [seat(s.probe, 'probe')], live: [s.probe], told: [{ at: min(41), session: s.probe, name: 'probe', text: 'Look at the cart first.' }], state: 'idle' },
    { ...base('t7', 'palette', min(50)), closed: { at: closedAt(50), how: 'merged' }, state: 'merged' },
    { ...base('t8', 'old', min(55)), closed: { at: closedAt(55), how: 'done' }, state: 'done' },
  ];
};

/** A lead with five seats; the socket answers `task` with the scene's tasks and shows tax waiting, search working. */
async function taskScene(app: Page, core: Core, opts: { none?: boolean; merge?: boolean; leadPerm?: boolean; busy?: boolean }) {
  tokenClaude(core);
  const project = repo(core, 'demo-shop');
  mates(core, [{ id: 'lead-main', name: 'Lead', project, lead: true }]);
  const ids = Object.fromEntries((['tax', 'disc', 'rev', 'search', 'probe'] as const).map((k) => [k, core.shell(project, k).id])) as Ids;
  if (opts.merge) fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({
    version: 1, next: 6, tasks: [{ id: 't5', title: 'docs', place: project, created: min(20), updated: min(1) }],
  }));
  const asked: { operation?: string; op?: string; text?: string; [k: string]: unknown }[] = [];
  const place = { way: 'team', seats: 'ask' };
  let busyUntil = 0; // opts.busy: list reads before this time are refused as the core refuses one past MAX_JOBS
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request;
      if (r?.op === 'role' && opts.none) return ws.send(JSON.stringify({ id: msg.id, response: { Ok: { roles: [{ name: 'Builder', job: 'Build the task in its worktree. Then report.', kind: 'claude', writes: true }, { name: 'Reviewer', job: 'Review the change. Edit nothing.', kind: 'codex', writes: false }] } } }));
      // The Digest's own requests reach the core (m5 F3); the ledger's are the proxy's.
      if (r?.op !== 'task' || ['daily', 'digest-group', 'digest-shows'].includes(r.operation)) return server.send(m);
      if (r.operation === 'list' && Date.now() < busyUntil) return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'too many requests in flight; try again' } }));
      asked.push(r);
      if (r.operation === 'way') place.way = r.text;
      if (r.operation === 'grant') place.seats = r.text;
      const tasks = r.operation === 'list' && !opts.none ? tasksOf(r.project, ids) : [];
      ws.send(JSON.stringify({ id: msg.id, response: { Ok: { tasks, place: { ...place } } } }));
    });
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      const msg = JSON.parse(m);
      for (const s of msg.sessions ?? []) {
        if (s.id === ids.tax) {
          Object.assign(s.attention, { working: false, waiting: true });
          s.pending = [{ id: 'd-tax', session_id: s.id, scope: s.project, kind: 'question', text: 'Round to 2 decimals, or keep the full value?\nmore', choices: [], observed_at: min(1), actionable: true }];
        }
        if (s.id === ids.search || s.id === ids.disc || s.id === ids.rev) Object.assign(s.attention, { working: true });
        // Inventory N012: the lead's ordinary permission request (the core marked it safe), answered above its composer.
        if (opts.leadPerm && s.teammate === 'lead-main') {
          Object.assign(s.attention, { working: false, waiting: true });
          s.pending = [{ id: 'd-perm', session_id: s.id, scope: s.project, kind: 'permission', risky: false, text: 'Bash command\n\n  touch out', tool: 'Bash', choices: [], observed_at: min(1), actionable: true }];
        }
      }
      if (opts.merge) msg.owner_decisions = [...(msg.owner_decisions ?? []), { id: 'o-merge', session_id: '', scope: '', kind: 'owner', text: 'merge docs', choices: [], observed_at: min(1), actionable: true, owner: { type: 'merge', task: 't5', title: 'docs', place: project, revision: 'c' } }];
      ws.send(JSON.stringify(msg));
    });
  });
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  await openWindow(app, {}, core);
  const lead = await openSeat(app, core, 'Lead');
  if (opts.busy) busyUntil = Date.now() + 1000;
  const team = await openTeam(app);
  await expect(team.locator('[data-lead-strip]')).toBeVisible();
  return { project, ids, lead, asked, team };
}

test('pending merge opens the matching decision', async ({ app, core }) => {
  const { team } = await taskScene(app, core, { merge: true });
  await team.locator('.wcard', { hasText: 'docs' }).first().click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await expect(detail.locator('.wd-go')).toBeVisible();
  await expect(app.locator('.shead [data-team-chip]')).toHaveAccessibleName('6 tasks · 2 needs you');
  await detail.locator('.wd-go').click();
  const card = app.locator('.dw .mcard[data-item="o-merge"]');
  await expect(card).toBeVisible();
  await expect(card).toBeFocused();
});

test('a permission above the composer is counted in Decisions only after leaving the seat', async ({ app, core }) => {
  const { lead, ids } = await taskScene(app, core, { leadPerm: true });
  await expect(app.locator('.composer .deccard.docked')).toHaveAttribute('data-session', lead);
  const bar = app.getByRole('navigation', { name: 'Right bar' });
  await expect(app.locator('.shead [data-team-chip]')).toHaveAccessibleName('6 tasks · 1 needs you');
  await app.locator('.ovl-head .ovl-x').click();
  await app.locator(`.tab[data-tab="${ids.search}"]`).click();
  await expect(app.locator(`.tab[data-tab="${ids.search}"]`)).toHaveAttribute('aria-selected', 'true');
  await bar.getByRole('button', { name: 'Decisions' }).click();
  await expect(app.locator('.dw')).toContainText('2 waiting');
});

plain('without_front_keeps_the_state (inventory N012): the list Decisions and the Team view count drops the front session\'s ordinary request and still reads it as waiting', () => {
  const ask = { id: 'd', session_id: 'a', scope: '/p', kind: 'permission', risky: false, text: 'Bash', choices: [], observed_at: 1, actionable: true };
  const s = (id: string) => ({ id, state: 'running', pending: [{ ...ask, session_id: id }], attention: { working: false, waiting: false, stale: false, failed: false, last_activity: 0 } }) as unknown as Session;
  const [a, b] = withoutFront([s('a'), s('b')], 'a');
  expect([a.pending.length, status(a)]).toEqual([0, 'waiting']);
  expect([b.pending.length, status(b)]).toEqual([1, 'waiting']);
});

plain('team_task_state_follows_the_seats (q67 look L10-2): a task read "idle" a moment ago says "in review" while its Reviewer works', () => {
  const seat = (session: string, writes: boolean) => ({ session, name: session, role: writes ? 'builder' : 'reviewer', writes, at: 0 });
  const task = (over: Partial<TaskView> = {}): TaskView => ({ id: 't', place: '/p', title: 'farewell', created: 0, updated: 0, state: 'idle', seats: [seat('b', true), seat('r', false)], live: ['b', 'r'], ...over });
  const s = (id: string, working: boolean) => ({ id, state: 'running', pending: [], attention: { working, waiting: false, stale: false, failed: false, last_activity: 0 } }) as unknown as Session;
  const seen = (b: boolean, r: boolean) => new Map([s('b', b), s('r', r)].map((x) => [x.id, x]));
  expect(nowState(task(), seen(false, true)).state).toBe('review'); // the Reviewer works: the core's "review"
  expect(nowState(task(), seen(true, false)).state).toBe('working');
  expect(nowState(task(), seen(true, true)).state).toBe('review'); // the core's order: a review outranks work
  expect(nowState(task(), seen(false, false)).state).toBe('idle');
  expect(nowState(task({ state: 'approved' }), seen(false, false)).state).toBe('approved');
  // The core's word stays for a task that needs the person, a closed one, and a seat the core did not list as running.
  expect(nowState(task({ state: 'needs' }), seen(false, true)).state).toBe('needs');
  expect(nowState(task({ state: 'merged', closed: { at: 1, how: 'merged' } }), seen(false, true)).state).toBe('merged');
  expect(nowState(task({ live: ['b'] }), seen(false, true)).state).toBe('idle');
  // Look 1117 v11 (B N11-S2-3): a Builder blocked in `agent ask --wait` runs a command but waits: the core's "asked" stays.
  expect(nowState(task({ state: 'asked', asking: ['b'] }), seen(true, false)).state).toBe('asked');
  expect(nowState(task({ state: 'asked', asking: ['b'] }), seen(true, true)).state).toBe('review'); // another seat's work still reads
});

test('a busy project retries the rules read and saves review and permission choices', async ({ app, core }) => {
  const { ids, asked, team } = await taskScene(app, core, { none: true, busy: true });
  const card = team.locator('[data-way-card]');
  await expect(card).toBeVisible({ timeout: 4000 });
  await expect(card.locator('[data-way-line]')).toHaveText('Each change needs a review before the merge · Change');
  await expect(card.locator('.way-pill')).toHaveCount(0);
  await card.getByRole('button', { name: 'Change' }).click();
  const sec = rulesPanel(app);
  await expect(sec.getByRole('heading', { level: 2 })).toHaveText(['Lead', 'Checks', 'While it works']);
  const way = sec.getByRole('radiogroup', { name: 'Reviews' });
  await expect(way.getByRole('radio')).toHaveCount(3);
  await expect(way.getByRole('radio', { name: 'Always' })).toBeChecked();
  await expect(sec.getByRole('radiogroup', { name: 'What workers may do' }).getByRole('radio', { name: 'Manual' })).toBeChecked();
  await expect(sec).toContainText('Workers ask you before each edit and command.'); // 1099: the mockup's sentence; who grants: "Only you change these."
  await expect(sec).toContainText('Only you change these.');
  await way.getByRole('radio', { name: 'Manual' }).click();
  await sec.getByRole('radiogroup', { name: 'What workers may do' }).getByRole('radio', { name: 'Accept edits' }).click();
  await expect.poll(() => asked.filter((r) => r.operation === 'way' || r.operation === 'grant').map((r) => [r.operation, r.text])).toEqual([['way', 'solo'], ['grant', 'edits']]);
  await app.keyboard.press('Escape');
  await expect(sec).toHaveCount(0);
  // 1053: no way chip in the lead's composer row, nor in another seat's.
  await expect(app.locator('.composer, .cbox').first()).toBeVisible();
  await expect(app.locator('.composer .way-chip, .cbox .way-chip')).toHaveCount(0);
  if (await app.locator('.board').isVisible()) await app.keyboard.press('Meta+KeyW');
  await app.locator(`.tab[data-tab="${ids.search}"]`).click();
  await expect(app.locator('.way-chip')).toHaveCount(0);
});
