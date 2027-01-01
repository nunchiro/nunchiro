// The Limits table of the Usage page. Its answer line speaks only of numbers that are at most 10 minutes old, so each
// number needs its own time, also when it comes from a linked Mac. The core's answers are stood in for on the socket.
import type { Page } from '@playwright/test';
import type { AgyLimits } from '../src/api';
import { dedupeFleetLimits, type FleetLimitsInput } from '../src/usage/fleetMerge';
import type { AccountUsage } from '../src/usage/UsageDetail';
import { openRow } from './accounts-rows';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const MIN = 60;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const now = () => Math.floor(Date.now() / 1000);

const none = { tokens: 0, cost_micro: 0, unpriced: 0 };
const row = (more: Partial<AccountUsage>): AccountUsage => ({ agent: 'claude', id: 'own', today: 0, week: 0, partial: false, last_24h: none, last_7d: none, ...more });
/** A weekly limit two days before its reset: 71% of the week has passed. */
const weekly = (used: number, ago: number | null, at = now()): Partial<AccountUsage> => ({
  weekly: { left_pct: 100 - used, resets_at: at + 2 * DAY },
  ...(ago === null ? {} : { weekly_at: at - ago, limits_at: at - ago }),
});
const agy = (used: number, ago: number): AgyLimits => ({ updated_at: now() - ago, groups: [{ name: 'Gemini Models', buckets: [{ id: 'g7', window: 'weekly', left_pct: 100 - used, resets_at: now() + 2 * DAY }] }] });

type Answers = { rows?: AccountUsage[]; agy?: AgyLimits; peer?: AccountUsage[]; pools?: { pool: string; freshness: string; running: number }[]; hold?: boolean; onRead?: (refresh: boolean, respond: () => void) => void };
/** The core's answers about accounts, changed by a test between two reads. */
async function answers(app: Page, a: Answers) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((raw) => ws.send(raw));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request;
      const ok = (value: unknown) => ws.send(JSON.stringify({ id: msg.id, response: { Ok: value } }));
      if (r?.op === 'account_usage') {
        const respond = () => ok({ type: 'account_usage', rows: a.rows ?? [], ...(a.agy ? { agy_limits: a.agy } : {}) });
        if (!r.limits && a.onRead) return a.onRead(!!r.refresh, respond);
        return a.hold ? undefined : respond();
      }
      if (r?.op === 'library' && r.action?.do === 'simulate' && a.pools) return ok({ type: 'text', text: JSON.stringify({ pools: a.pools }) });
      if (r?.op === 'machine_status' && a.peer) return ok({ type: 'machines', machines: [{ machine: 'mini', status: 'ready', channel: { state: 'up', since_ms: 0, local_protocol: 2 }, access: 'auto', projects: {} }] });
      if (r?.op === 'remote' && r.request?.op === 'account_usage' && a.peer) return ok({ type: 'account_usage', rows: a.peer });
      server.send(raw);
    });
  });
}
async function limits(app: Page, core: Core) {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'usage');
  await app.locator('#s-usage [data-mode="limits"]').click();
}
const table = (app: Page) => app.locator('#s-usage').getByRole('table', { name: 'Limits' });
const account = (app: Page, id: string) => app.locator(`#s-usage [data-limit="${id}"]`);
const answer = (app: Page) => app.locator('#s-usage [data-limits-answer]');

test('limits_merge_times: the winning numbers of a linked Mac bring their own times', () => {
  const at = now();
  const mac = (local: boolean, r: AccountUsage): FleetLimitsInput => ({ machineId: local ? 'this-mac' : 'mini', machineName: local ? 'This Mac' : 'mini', local, freshness: 'live', cachedAt: at * 1000, fetchedAt: at * 1000, rows: [r], agyLimits: null });
  const here = row({ ...weekly(20, 2 * MIN, at), session_at: at - 3 * MIN });
  // The other Mac read a session a moment ago, but its weekly number is a week old.
  const there = row({ ...weekly(90, 7 * DAY, at), session: { left_pct: 60, resets_at: at + HOUR }, session_at: at - 30, limits_at: at - 30 });
  const [won] = dedupeFleetLimits([mac(true, here), mac(false, there)], at * 1000).accounts;
  expect(won!.row).toMatchObject({ id: 'own', weekly: { left_pct: 10 }, weekly_at: at - 7 * DAY, session: { left_pct: 60 }, session_at: at - 30 });
  // An older Nunchiro there sends one time for both: the times of this Mac do not stay beside its numbers.
  const old = row({ ...weekly(90, null, at), limits_at: at - 30 });
  const [older] = dedupeFleetLimits([mac(true, here), mac(false, old)], at * 1000).accounts;
  expect(older!.row.weekly?.left_pct).toBe(10);
  expect([older!.row.session_at, older!.row.weekly_at, older!.row.limits_at]).toEqual([undefined, undefined, at - 30]);
});

test('limits_table: one table with a row for each limit, and the answer line above it', async ({ app, core }) => {
  await answers(app, { rows: [row({ ...weekly(82, 2 * MIN), session: { left_pct: 63, resets_at: now() + 3 * HOUR }, session_at: now() - 2 * MIN }), row({ agent: 'codex', ...weekly(30, 2 * MIN) })] });
  await limits(app, core);
  await expect(table(app).getByRole('columnheader')).toHaveCount(7);
  await expect(account(app, 'claude:own').locator('[data-window]')).toHaveCount(2);
  const week = account(app, 'claude:own').locator('[data-window="week"]');
  await expect(week).toContainText('82% used');
  await expect(week).toContainText('18% left');
  await expect(week).toContainText('May run out');
  await expect(account(app, 'claude:own')).toContainText('2m ago');
  await expect(account(app, 'codex:own').locator('[data-window="week"]')).toContainText('On pace');
  await expect(answer(app).getByRole('heading')).toContainText('Claude weekly limit may run out');
  await expect(answer(app).getByRole('listitem')).toHaveCount(2);
  await expect(answer(app).getByRole('listitem').first()).toContainText('18% left');
});

test('limits_first: the page opens on Limits, and a search result still opens its own setting', async ({ app, core }) => {
  await answers(app, { rows: [row(weekly(82, 2 * MIN))] });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'usage');
  const tabs = app.locator('#s-usage [data-usage-modes] [role="tab"]');
  await expect(tabs).toHaveText(['Limits', 'Cost', 'Tokens']);
  await expect(tabs.first()).toHaveAttribute('aria-selected', 'true');
  await expect(table(app)).toBeVisible();
  // From another tab, the result of a search goes to Limits and opens the reset settings.
  await tabs.nth(1).click();
  await expect(table(app)).toHaveCount(0);
  await app.locator('.settings input.search').fill('Codex reset');
  await app.locator('.smatches button.smatch').first().click();
  await expect(tabs.first()).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('#s-usage [data-setting="usage.codex_resets"]')).toBeVisible();
});

for (const tab of ['Limits', 'Cost'])
  for (const filter of ['account', 'Mac'])
    test(`limits_search_keeps_${filter}_from_${tab}: with a linked Mac chosen, the search still opens the Claude switch of this Mac`, async ({ app, core }) => {
      await answers(app, { rows: [row(weekly(30, MIN)), row({ agent: 'codex', ...weekly(40, MIN) })], peer: [row({ agent: 'codex', ...weekly(95, MIN, now() + HOUR) })] });
      await limits(app, core);
      const page = app.locator('#s-usage');
      await expect(page.locator('[data-limit-source="mini"]')).toBeVisible();
      const select = filter === 'Mac' ? page.locator('[data-usage-machine-select]') : page.getByRole('combobox', { name: 'Account' });
      const theirs = await select.locator('option', { hasText: 'mini' }).getAttribute('value');
      await select.selectOption(theirs);
      await page.getByRole('tab', { name: tab }).click();
      await app.locator('.settings input.search').fill('Ask Anthropic for Claude usage');
      await app.locator('.smatches button.smatch', { hasText: 'Ask Anthropic for Claude usage' }).click();
      await expect(page.getByRole('tab', { name: 'Limits' })).toHaveAttribute('aria-selected', 'true');
      await expect(page.getByRole('switch', { name: 'Ask Anthropic for Claude usage' })).toBeFocused();
      await expect(select).toHaveValue(theirs!);
    });

test('limits_saved_rows: rows of yesterday during a slow first read give no answer line', async ({ app, core }) => {
  const a: Answers = { hold: true };
  await answers(app, a);
  await app.addInitScript((rows) => localStorage.setItem('nunchiro.usage.last.v1', JSON.stringify({ rows })), [row(weekly(90, DAY))]);
  await limits(app, core);
  await expect(account(app, 'claude:own').locator('[data-window="week"]')).toContainText('90% used');
  await expect(account(app, 'claude:own')).toContainText('1d ago');
  await expect(answer(app)).toHaveCount(0);
});

test('limits_refresh_during_read: a press during a full read still asks for fresh quota', async ({ app, core }) => {
  const a: Answers = { agy: agy(10, HOUR) };
  let release: (() => void) | undefined;
  a.onRead = (refresh, respond) => {
    if (!refresh) {
      release = respond;
      return;
    }
    a.agy = agy(60, 0);
    respond();
  };
  await answers(app, a);
  await limits(app, core);
  await expect.poll(() => !!release).toBe(true);
  await app.locator('#s-usage .u5-refresh button').click();
  release!();
  await expect(app.locator('#s-usage [data-agy-bucket="g7"]')).toContainText('60% used');
});

test('limits_agy_failed: an agy run that failed leaves its earlier numbers out of the answer line', async ({ app, core }) => {
  await answers(app, { rows: [row(weekly(30, MIN))], agy: agy(100, HOUR) });
  await limits(app, core);
  await expect(app.locator('#s-usage [data-agy-bucket="g7"]')).toContainText('100% used');
  await expect(answer(app).getByRole('listitem')).toHaveCount(1);
  await expect(answer(app)).toContainText('Claude');
  await expect(answer(app)).not.toContainText('Antigravity');
});

test('limits_old_weekly_of_a_linked_mac: a week-old number of the other Mac is not in the answer line', async ({ app, core }) => {
  const at = now();
  await answers(app, {
    rows: [row(weekly(20, 2 * MIN, at))],
    peer: [row({ ...weekly(90, 6 * DAY, at), session: { left_pct: 60, resets_at: at + HOUR }, session_at: at - 30, limits_at: at - 30 })],
  });
  await limits(app, core);
  await expect(account(app, 'claude:own').locator('[data-window="week"]')).toContainText('90% used');
  await expect(account(app, 'claude:own')).toContainText('6d ago');
  await expect(answer(app).getByRole('listitem')).toHaveCount(1);
  await expect(answer(app)).toContainText('60% left');
  await expect(answer(app)).not.toContainText('weekly');
});

test('limits_fresh_linked_mac: a fresh number of another Mac counts and is not called cached', async ({ app, core }) => {
  await answers(app, { rows: [row(weekly(30, 2 * HOUR))], peer: [row({ agent: 'codex', ...weekly(95, MIN) })] });
  await limits(app, core);
  const theirs = app.locator('#s-usage [data-limit-source="mini"]');
  await expect(theirs).toContainText('95% used');
  await expect(theirs).toContainText('from mini');
  await expect(theirs).not.toContainText('cached');
  await expect(answer(app).getByRole('listitem')).toHaveCount(1);
  await expect(answer(app).getByRole('heading')).toContainText('Codex weekly limit may run out');
});

test('limits_no_own_time: an extra limit, and a number whose time the core does not know, are rows but not in the answer line', async ({ app, core }) => {
  const at = now();
  await answers(app, {
    rows: [
      row({ ...weekly(30, MIN, at), extra_limits: [{ key: 'seven_day_opus', limit: { left_pct: 0, resets_at: at + 2 * DAY } }] }),
      // The time is the one of the session alone: the core has none for the weekly number.
      row({ agent: 'codex', ...weekly(100, null, at), session: { left_pct: 90, resets_at: at + 2 * HOUR }, session_at: at - MIN, limits_at: at - MIN }),
      // One time for the whole account, as an older core sends it: the number can be older than that time.
      row({ agent: 'codex', id: 'work', ...weekly(100, null, at), limits_at: at - MIN }),
    ],
  });
  await limits(app, core);
  await expect(account(app, 'claude:own').locator('[data-window="seven_day_opus"]')).toContainText('Limit reached');
  await expect(account(app, 'claude:own')).toContainText('time not known');
  await expect(account(app, 'codex:own').locator('[data-window="week"]')).toContainText('Limit reached');
  await expect(answer(app).getByRole('heading')).toHaveText('No limit reported in the last 10 minutes is projected to run out');
  await expect(answer(app).getByRole('listitem')).toHaveCount(2);
  await expect(account(app, 'codex:work')).toContainText('time not known');
  await expect(answer(app)).not.toContainText('Opus');
  await expect(answer(app)).toContainText('90% left');
});

for (const width of [1440, 390])
  test(`limits_pace_width_${width}: a long run-out time stays inside the table, also where the row is narrow`, async ({ app, core }) => {
    // The words of the time of day have different widths, so the test chooses the hour: Wednesday 9:00, out at about 15:15.
    const at = new Date(2026, 5, 3, 9).getTime() / 1000;
    await app.clock.setFixedTime(at * 1000);
    await app.setViewportSize({ width, height: 900 });
    await answers(app, { rows: [row(weekly(95, MIN, at))] });
    await limits(app, core);
    const week = account(app, 'claude:own').locator('[data-window="week"]');
    const pace = week.locator('.u6-pace');
    await expect(pace).toHaveText('May run out Wednesday afternoon');
    const wider = (e: Element) => e.scrollWidth - e.clientWidth;
    expect(await table(app).evaluate(wider), 'the table').toBeLessThanOrEqual(0);
    expect(await app.locator('#s-usage').evaluate(wider), 'the page').toBeLessThanOrEqual(0);
    const [resets, out] = [await week.locator('.u6-resets').boundingBox(), await pace.boundingBox()];
    const apart = resets!.x + resets!.width <= out!.x || resets!.y + resets!.height <= out!.y;
    expect(apart, 'the reset time ends before the pace or stands above it').toBe(true);
  });

test('limits_logo_colours: each account row has the logo in the colour of its provider', async ({ app, core }) => {
  await answers(app, { rows: [row(weekly(30, MIN)), row({ agent: 'codex', ...weekly(30, MIN) })] });
  await limits(app, core);
  const colours = (e: Element) => [getComputedStyle(e).color, getComputedStyle(e.closest('[data-p]')!).getPropertyValue('--p').trim()];
  for (const id of ['claude:own', 'codex:own']) {
    const [logo, provider] = await account(app, id).locator('.u6-who .agent-logo').evaluate(colours);
    const wanted = await app.evaluate((c) => {
      const e = document.body.appendChild(document.createElement('i'));
      e.style.color = c;
      const seen = getComputedStyle(e).color;
      e.remove();
      return seen;
    }, provider!);
    expect(logo, id).toBe(wanted);
  }
});

test('limits_bar_width: in a window of 1104 px the bar still has room', async ({ app, core }) => {
  await app.setViewportSize({ width: 1104, height: 900 });
  await answers(app, { rows: [row(weekly(30, MIN))] });
  await limits(app, core);
  const bar = await account(app, 'claude:own').locator('[data-window="week"] .u6-meter').boundingBox();
  expect(bar!.width).toBeGreaterThanOrEqual(80);
});

test('limits_age_out: a number leaves the answer line after 10 minutes', async ({ app, core }) => {
  await app.clock.install();
  await answers(app, { rows: [row(weekly(95, 8 * MIN)), row({ agent: 'codex', ...weekly(30, 0) })] });
  await limits(app, core);
  await expect(answer(app).getByRole('listitem')).toHaveCount(2);
  await app.clock.fastForward(3 * MIN * 1000);
  await expect(answer(app).getByRole('listitem')).toHaveCount(1);
  await expect(answer(app)).not.toContainText('Claude');
  await expect(account(app, 'claude:own').locator('[data-window="week"]')).toContainText('95% used');
  await app.clock.fastForward(9 * MIN * 1000);
  await expect(answer(app)).toHaveCount(0);
});

test('limits_pools: state and running count stand in the row, and a pool without a row keeps its line', async ({ app, core }) => {
  await answers(app, {
    rows: [row(weekly(30, MIN))],
    pools: [{ pool: 'claude:own', freshness: 'fresh', running: 2 }, { pool: 'openrouter:own', freshness: 'unknown', running: 1 }],
  });
  await limits(app, core);
  await expect(account(app, 'claude:own')).toContainText('Account state: Current');
  await expect(account(app, 'claude:own')).toContainText('Running 2');
  const other = app.locator('#s-usage [data-pool-line]');
  await expect(other).toHaveText('OpenRouter · Default · Unknown · Running 1');
});

for (const macs of [1, 2])
  test(`limits_link_${macs}: View usage on the Providers page focuses the row of this Mac (${macs === 1 ? 'one Mac' : 'two Macs'})`, async ({ app, core }) => {
    await answers(app, { rows: [row({ agent: 'codex', ...weekly(30, MIN) })], ...(macs === 2 ? { peer: [row({ agent: 'codex', ...weekly(60, MIN, now() + HOUR) })] } : {}) });
    core.shell(core.project('demo'), 'alpha');
    await openWindow(app);
    await openSettings(app);
    await goPage(app, 'Providers');
    await openRow(app, 'Codex');
    await app.locator('#s-accounts').getByRole('button', { name: 'View usage for Codex · Default' }).click();
    await expect(account(app, 'codex:own')).toBeFocused();
    await expect(account(app, 'codex:own').locator('[data-window="week"]')).toContainText('30% used');
  });

test('limits_settings: one card under its title holds both controls, and the closed row says the values', async ({ app, core }) => {
  await answers(app, { rows: [row(weekly(30, 2 * MIN))] });
  await limits(app, core);
  const card = app.locator('#s-usage .u6-opts');
  await expect(card.getByRole('heading', { name: 'Limit settings' })).toBeVisible();
  // The text colour of the other small headings of Settings, not the grey of the closed row's values.
  const colour = (l: ReturnType<Page['locator']>) => l.evaluate((e) => getComputedStyle(e).color);
  expect(await colour(card.getByRole('heading', { name: 'Limit settings' }))).toBe(await colour(app.locator('#s-usage [data-limits-answer] h2')));
  await expect(card.locator('.scard').first().getByRole('switch', { name: 'Ask Anthropic for Claude usage' })).toBeVisible();
  const prefs = card.locator('.scard').first().locator('details.u5-quiet-prefs');
  await expect(prefs.locator('summary')).toHaveText('Codex reset preferencesResets not shown · Agents: ask every time');
  expect((await prefs.locator('summary').boundingBox())!.height, 'a row of the card').toBeGreaterThanOrEqual(44);
  await prefs.locator('summary').click();
  await prefs.getByRole('switch', { name: 'Show Codex resets' }).click();
  await prefs.getByRole('radio', { name: /^Allow ahead/ }).click();
  await expect(prefs.locator('summary')).toHaveText('Codex reset preferencesResets shown · Agents: allow ahead · at most 2 a week');
});
