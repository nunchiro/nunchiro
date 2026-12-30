// The PR & Merge Queue view (pr/PrQueueView.tsx): opened from the title bar and the palette, never a Settings page. The
// real core answers everything but the PR ops, which the window socket answers here.
import type { Page } from '@playwright/test';
import type { PrItem } from '../src/api';
import { matches, queueRows, type Seen } from '../src/pr/queue';
import { expect, openChat, test } from './fixtures/chat/harness';
import { item as shimItem } from './pr-shim';

const url = (n: number) => `https://github.com/nunchiro/nunchiro/pull/${n}`;
const item = (n: number, o: Partial<PrItem>) => shimItem(n, { repo: 'nunchiro/nunchiro', url: url(n), author: 'amy', ...o });
const owner = (id: string, running = true) => ({ id, name: id, project: 'alpha', running });

test('queue_rows: one row per PR, best first, merged last; a closed or foreign link is not a row', () => {
  const seen: Seen[] = [
    { url: url(9), state: 'merged', owner: owner('old', false) },
    { url: url(9), state: 'merged', owner: owner('new') },
    { url: url(8), state: 'closed', owner: owner('gone') },
    { url: 'https://evil.example/pull/1', state: 'open', owner: owner('x') },
    { url: 'https://github.com/../nunchiro/pull/1', state: 'open', owner: owner('x') },
    { url: 'https://github.com/nunchiro/./pull/1', state: 'open', owner: owner('x') },
    { url: url(3), state: 'open', owner: owner('lead') },
    { url: url(7), state: 'open', owner: owner('lead') },
  ];
  const listed: PrItem[] = [item(1, { draft: true }), item(2, { checks: 'fail', review: 'APPROVED' }), item(3, { checks: 'pass', review: 'APPROVED' })];
  const rows = queueRows(listed, seen, new Map([[url(7), 'checks_pass']]));
  expect(rows.map((r) => [r.number, r.state])).toEqual([
    [3, 'approved'],
    [7, 'checks_pass'],
    [2, 'checks_fail'], // approved, yet its checks fail: not ready
    [1, 'draft'],
    [9, 'merged'],
  ]);
  expect(rows.find((r) => r.number === 9)!.owners.map((o) => o.id)).toEqual(['new', 'old']);
  expect(matches(rows[0], 'pr 3 lead')).toBe(true);
  expect(matches(rows[0], '#9')).toBe(false);
});

type Req = { op: string; [k: string]: unknown };
interface Stub {
  on?: boolean;
  chip?: { url: string; state: string } | null;
  prs?: PrItem[];
  listError?: string;
}

async function stub(page: Page, opts: Stub = {}) {
  const sent: Req[] = [];
  let on = opts.on ?? false;
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { id: number; request?: Req }) : null;
      const r = frame?.request;
      if (!frame || !r) return server.send(m);
      sent.push(r);
      const live = () => ({ type: 'pr_live', on, offered: true, watched: false, live: null, hint: null });
      const own =
        r.op === 'pr_chip'
          ? { type: 'pr_chip', chip: opts.chip ? { ...opts.chip, at: null } : null }
          : r.op === 'pr_live'
            ? live()
            : r.op === 'pr_live_set'
              ? ((on = true), live())
              : r.op === 'pr_list'
                ? { type: 'pr_list', prs: opts.prs ?? [], hint: null }
                : r.op === 'pr_branch'
                  ? { type: 'pr_branch', pr: null }
                  : null;
      if (r.op === 'pr_list' && opts.listError) return ws.send(JSON.stringify({ id: frame.id, response: { Err: opts.listError } }));
      if (own) return ws.send(JSON.stringify({ id: frame.id, response: { Ok: own } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await page.addInitScript(() => {
    const opened: string[] = [];
    Object.assign(window, { __opened: opened, open: (u: string) => (opened.push(u), null) });
  });
  return { count: (op: string) => sent.filter((r) => r.op === op).length };
}

const view = (page: Page) => page.getByRole('dialog', { name: 'Pull requests & merge queue' });
const rows = (page: Page) => view(page).getByRole('listitem');
const openFromTitle = (page: Page) => page.locator('header.title').getByRole('button', { name: 'Pull requests & merge queue' }).click();

test('live_off_is_said_and_turn_on_reads_the_list: the chats PRs show meanwhile; Esc closes and focus goes back', async ({ page, chatCore }) => {
  const s = chatCore.chat('alpha');
  const core = await stub(page, { chip: { url: url(12), state: 'open' }, prs: [item(12, { title: 'Add the queue', checks: 'pass' })] });
  await openChat(page, s.id);
  // By keyboard: WebKit gives a clicked button no focus, so only this way is there a place to give it back to.
  await page.locator('header.title').getByRole('button', { name: 'Pull requests & merge queue' }).focus();
  await page.keyboard.press('Enter');
  await expect(view(page)).toContainText('Live PR status is off. This list shows only what your sessions last saw.');
  await expect(view(page).locator('[data-config="live"] dd')).toHaveText('Off');
  // Only the setting that acts: two others were stored and shown, and nothing read them.
  await expect(view(page).locator('[data-config]')).toHaveCount(1);
  await expect(view(page)).not.toContainText(/Auto-enqueue guard|Keep stale worktrees|Nothing acts on them/);
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page)).toContainText('nunchiro/nunchiro#12');
  await expect(view(page).getByRole('searchbox')).toBeFocused();
  expect(core.count('pr_list')).toBe(0); // no gh while off

  await view(page).getByRole('button', { name: 'Turn on' }).click();
  await expect(rows(page)).toContainText('Add the queue');
  await expect(rows(page)).toContainText('Checks pass');
  await expect(view(page).locator('[data-config="live"] dd')).toHaveText('On');
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await expect(page.locator('header.title').getByRole('button', { name: 'Pull requests & merge queue' })).toBeFocused();
});

test('filter_open_and_jump: search and state narrow the list; Go to session and Open on GitHub act', async ({ page, chatCore }) => {
  const a = chatCore.chat('alpha');
  chatCore.chat('beta');
  await stub(page, { on: true, chip: { url: url(5), state: 'merged' }, prs: [item(3, { checks: 'fail' }), item(4, { draft: true })] });
  await openChat(page, a.id);
  await openFromTitle(page);
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).first()).toContainText('Checks fail');
  await view(page).getByRole('combobox', { name: 'State' }).selectOption('draft');
  await expect(rows(page)).toHaveCount(1);
  await expect(rows(page)).toContainText('PR 4');
  await view(page).getByRole('combobox', { name: 'State' }).selectOption('');
  await view(page).getByRole('searchbox').fill('no such thing');
  await expect(view(page)).toContainText('No pull request matches.');
  await view(page).getByRole('searchbox').fill('#5');
  await expect(rows(page)).toContainText('Merged');
  await view(page).getByRole('button', { name: 'Open nunchiro/nunchiro#5 on GitHub' }).click();
  expect(await page.evaluate(() => (window as unknown as { __opened: string[] }).__opened)).toEqual([url(5)]);
  await view(page)
    .getByRole('button', { name: /^Go to .+, the session of nunchiro\/nunchiro#5$/ })
    .click();
  await expect(view(page)).toHaveCount(0);
  await expect(page.locator('.chat[data-session]').filter({ visible: true })).toBeVisible();
});

test('empty_queue_and_palette: the palette opens the view; with no PR it says how one gets there; no Settings page', async ({ page, chatCore }) => {
  const s = chatCore.chat('alpha');
  await stub(page, { on: true });
  await openChat(page, s.id);
  await page.getByRole('button', { name: 'Open command palette' }).click();
  await page.getByRole('combobox').first().fill('merge queue');
  await page.getByRole('option', { name: /Pull requests & merge queue/ }).click();
  await expect(view(page)).toContainText('No pull requests yet. A pull request shows here after a session creates one.');
  await view(page).getByRole('button', { name: 'Git settings' }).click();
  await expect(view(page)).toHaveCount(0);
  await expect(page.locator('.settings .phd h1')).toHaveText('Git & worktrees');
});

test('list_error_is_not_an_empty_queue: a refused PR list shows the error without the "no pull requests" line', async ({ page, chatCore }) => {
  const s = chatCore.chat('alpha');
  await stub(page, { on: true, listError: 'gh is not signed in' });
  await openChat(page, s.id);
  await openFromTitle(page);
  await expect(view(page)).toContainText('gh is not signed in');
  await expect(view(page)).not.toContainText('No pull requests yet.');
});
