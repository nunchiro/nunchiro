// OD28-01h: Claude usage from Anthropic (usage/ClaudeQuota.tsx; core claude_quota.rs). Off by default; turning it on
// fetches nothing; only a Refresh press sends one `claude_usage_read`, for the bar's Claude account; a failure hides the
// model lines and says why. The window's socket is routed here: every `claude_usage_read` is answered by the test and
// never reaches the core, so no test reads a Keychain or calls Anthropic. The "answer" writes the numbers the core
// would keep (claude-limits.json), as a real read does before its Ack.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';
import { told, used } from './usage-seed';

const DAY = 86_400;
const LABEL = 'Ask Anthropic for Claude usage';
const SENTENCE = 'Reads your Claude sign-in on this Mac to ask Anthropic for your usage. Nothing is stored except the numbers.';
const pop = (app: Page) => app.getByRole('dialog', { name: 'Usage' });

/** Routes the window's socket: `claude_usage_read` gets `answer`'s reply; everything else goes to the core. */
async function route(app: Page, answer: (account: string) => string | null) {
  const asked: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op !== 'claude_usage_read') return void server.send(m);
      asked.push(f.request.account);
      const err = answer(f.request.account);
      ws.send(JSON.stringify({ id: f.id, response: err === null ? { Ok: 'ack' } : { Err: err } }));
    });
    server.onMessage((m) => ws.send(m));
  });
  return asked;
}
const features = (core: Core) => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features ?? {};

async function usageLimits(app: Page) {
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'Usage');
  await app.locator('#s-usage [data-usage-modes] [role="tab"][data-mode="limits"]').click();
  return app.locator('#s-usage');
}

test('claude_quota_off_by_default_turning_on_fetches_nothing_and_refresh_reads_once', async ({ app, core }) => {
  told(core, { weekly: used(40, 2 * DAY) });
  const asked = await route(app, () => (told(core, { weekly: used(55, 2 * DAY), extra: { seven_day_fable: used(100, 2 * DAY) } }), null));
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  const usage = await usageLimits(app);
  const card = usage.locator('[data-limit="claude:own"]');
  const settings = usage.locator('[data-limit-settings="claude"]');
  const toggle = settings.getByRole('switch', { name: LABEL });
  await expect(toggle).not.toBeChecked();
  await expect(settings).toContainText(SENTENCE);
  // Off: the page's Refresh reads the kept records only.
  await usage.getByRole('button', { name: 'Refresh usage' }).click();
  await expect(card).toContainText('40%');
  expect(asked).toEqual([]);
  // On: stored in the core's settings, and still nothing fetched until a press.
  await toggle.click();
  await expect(toggle).toBeChecked();
  await expect.poll(() => features(core)['usage.claude_quota']).toBe(true);
  expect(asked).toEqual([]);
  await usage.getByRole('button', { name: 'Refresh usage' }).click();
  await expect(card).toContainText('Weekly · Fable');
  await expect(card).toContainText('55%');
  expect(asked).toEqual(['own']);

  // The status bar's popover names the model line too, and its own Refresh asks once more.
  await app.getByRole('button', { name: 'Close Settings' }).click();
  await app.locator('footer.status button.usg').click();
  const row = pop(app).locator('[data-usage-row="claude:own"]');
  await expect(row.locator('.u-m .l')).toHaveText(['7d', 'Fable (7d)']);
  await pop(app).getByRole('button', { name: 'Refresh usage' }).click();
  await expect.poll(() => asked).toEqual(['own', 'own']);
  // Reading on the bar's timer never asks.
  await app.waitForTimeout(500);
  expect(asked).toEqual(['own', 'own']);
});

test('claude_quota_failure_hides_model_lines_and_says_why', async ({ app, core }) => {
  told(core, { weekly: used(40, 2 * DAY), extra: { seven_day_fable: used(90, 2 * DAY) } });
  const asked = await route(app, () => 'the Keychain did not allow reading Claude\'s sign-in');
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  const usage = await usageLimits(app);
  await usage.locator('[data-limit-settings="claude"]').getByRole('switch', { name: LABEL }).click();
  await expect.poll(() => features(core)['usage.claude_quota']).toBe(true);
  await app.getByRole('button', { name: 'Close Settings' }).click();
  const bar = app.locator('footer.status button.usg [data-usage="claude"]');
  await expect(bar.locator('.usg-row .usg-tag')).toHaveText(['7d', 'Fbl']);
  await app.locator('footer.status button.usg').click();
  const row = pop(app).locator('[data-usage-row="claude:own"]');
  await expect(row.locator('.u-m .l')).toHaveText(['7d', 'Fable (7d)']);
  await pop(app).getByRole('button', { name: 'Refresh usage' }).click();
  await expect(row.getByRole('status')).toHaveText("Claude usage not updated: the Keychain did not allow reading Claude's sign-in");
  await expect(row.locator('.u-m .l')).toHaveText(['7d']);
  await expect(bar.locator('.usg-row .usg-tag')).toHaveText(['7d']);
  // One ask, no retry.
  await app.waitForTimeout(500);
  expect(asked).toEqual(['own']);
});

// Fix1 (Astra R1 #5): the reload after a successful read must run even while the page's own read is still out. The
// page's read is held here (its reply, with the old 40%, arrives late), and the read's Ack is sent while it is held.
test('claude_quota_reload_after_a_read_runs_even_while_a_usage_read_is_in_flight', async ({ app, core }) => {
  told(core, { weekly: used(40, 2 * DAY) });
  let hold = false;
  let held: () => void = () => {};
  const arrived = new Promise<void>((r) => (held = r));
  const asked: string[] = [];
  const reads: Record<string, unknown>[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const holding = new Set<number>();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'account_usage' && !f.request.limits) reads.push(f.request);
      if (hold && f?.request?.op === 'account_usage' && !f.request.limits) {
        hold = false;
        holding.add(f.id);
      }
      if (f?.request?.op !== 'claude_usage_read') return void server.send(m);
      asked.push(f.request.account);
      void arrived.then(() => {
        told(core, { weekly: used(55, 2 * DAY), extra: { seven_day_fable: used(100, 2 * DAY) } });
        ws.send(JSON.stringify({ id: f.id, response: { Ok: 'ack' } }));
      });
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f && holding.delete(f.id)) {
        held();
        setTimeout(() => ws.send(m), 1500);
        return;
      }
      ws.send(m);
    });
  });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  const usage = await usageLimits(app);
  const card = usage.locator('[data-limit="claude:own"]');
  await expect(card).toContainText('40%');
  await usage.locator('[data-limit-settings="claude"]').getByRole('switch', { name: LABEL }).click();
  await expect.poll(() => features(core)['usage.claude_quota']).toBe(true);
  hold = true;
  await usage.getByRole('button', { name: 'Refresh usage' }).click();
  await expect(card).toContainText('Weekly · Fable');
  await expect(card).toContainText('55%');
  expect(asked).toEqual(['own']);
  // Fix2 (Astra R2 #1): that read after the held one reads only what the core keeps: it starts no `agy` probe and is
  // never a refresh.
  expect(reads.at(-1)).toEqual({ op: 'account_usage', cached: true });
});

// Fix2 (Astra R2 #1): a slow page read and the page's 60 s timer. A tick (or a window focus) that lands while a read is
// out is dropped, so no read queues behind it: before, every such tick sent one more read right after the slow one.
test('usage_page_ticks_during_a_slow_read_queue_no_read_behind_it', async ({ app, core }) => {
  await app.clock.install();
  told(core, { weekly: used(40, 2 * DAY) });
  const reads: Record<string, unknown>[] = [];
  let holding = false;
  let release = () => {};
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const held = new Set<number>();
    const parked: (string | Buffer)[] = [];
    release = () => parked.splice(0).forEach((m) => ws.send(m));
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'account_usage' && !f.request.limits) {
        reads.push(f.request);
        if (holding) held.add(f.id);
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f && held.delete(f.id)) return void parked.push(m);
      ws.send(m);
    });
  });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  const usage = await usageLimits(app);
  await expect(usage.locator('[data-limit="claude:own"]')).toContainText('40%');
  await app.waitForTimeout(300);
  const before = reads.length;
  holding = true;
  await app.clock.fastForward('01:01');
  await expect.poll(() => reads.length).toBe(before + 1);
  // Three more ticks and a focus while that read is held.
  for (let i = 0; i < 3; i++) await app.clock.fastForward('01:01');
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  await app.waitForTimeout(300);
  expect(reads.length).toBe(before + 1);
  holding = false;
  release();
  await app.waitForTimeout(1000);
  expect(reads.length).toBe(before + 1);
  expect(reads.every((r) => !r.refresh)).toBe(true);
});
