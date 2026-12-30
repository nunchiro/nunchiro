// Cost and Tokens of the Usage page: the provider tiles, the chart by keyboard, the Breakdown, and where the focus goes.
import type { Locator } from '@playwright/test';
import type { Detail, Group } from '../src/usage/UsageDetail';
import { expect, test } from './fixtures';
import { answer, openUsage, short, today, type Split } from './usage-answers';

const one = { tokens: 1000, cost_micro: 1_000_000 };
const none = { tokens: 0, cost_micro: 0 };
/** Claude each day and Codex on the last two days; Antigravity has no records. As the core sends it: 24 hours, days, or 13 weeks. */
function used(days: number, more: Partial<Detail> = {}): Detail {
  const d = answer(days, (p, back) => (p === 'claude' || (p === 'codex' && back < 2) ? one : undefined), more);
  if (days === 1) d.series = Array.from({ length: 24 }, (_, hour) => ({ ...d.series![0]!, start: d.series![0]!.start + hour * 3600, hour, span_secs: 3600, ...(hour < 23 ? { claude: none, codex: none } : {}) }));
  if (days === 90)
    d.series = Array.from({ length: 13 }, (_, i) => {
      const week = d.series!.slice(Math.max(0, i * 7 - 1), i * 7 + 6);
      const sum = (p: 'claude' | 'codex') => ({ tokens: week.reduce((n, b) => n + b[p].tokens, 0), cost_micro: week.reduce((n, b) => n + b[p].cost_micro, 0) });
      return { ...week[0]!, span_days: week.length, span_secs: week.length * 86_400, claude: sum('claude'), codex: sum('codex') };
    });
  return d;
}
/** One model or folder with what each provider used in it. */
const group = (key: string, provider: 'claude' | 'codex', s: Split, by: Partial<Record<'claude' | 'codex', Split>> = { [provider]: s }): Group => ({
  key, provider, sessions: 1, turns: 1, parts: [s.tokens, 0, 0, 0], unpriced: 0, ...s, by_provider: { claude: none, codex: none, antigravity: none, ...by },
});
const usd = (n: number, tokens = 1000) => ({ tokens, cost_micro: n * 1_000_000 });
const tile = (root: Locator, p: string) => root.locator(`[data-spot="${p}"]`);
const chart = (root: Locator) => root.locator('svg.u5-chart-svg');
const tip = (root: Locator) => root.locator('.u5-chart-tip');
const heads = (root: Locator) => root.locator('table.u5-bt thead th').allInnerTexts();

test('usage_chart_reads_each_value_by_keyboard', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  await root.locator('[data-days="7"]').click();
  await tile(root, 'codex').click();
  await expect(chart(root)).toHaveAttribute('aria-label', /^Cost per day, Codex, 7 days\. Peak \$1\.00 · .+, average \$0\.29\/d\. .*arrow keys/);
  await chart(root).focus();
  const at = async (key: string, back: number) => {
    await app.keyboard.press(key);
    await expect(tip(root)).toContainText(short(today() - back));
  };
  await at('ArrowRight', 6);
  await expect(tip(root)).toContainText('$1.00');
  await at('ArrowRight', 5);
  await at('End', 0);
  await expect(tip(root)).toContainText('$2.00');
  await at('ArrowRight', 0);
  await at('ArrowLeft', 1);
  await at('Home', 6);
  // The first Escape closes the value, the second one puts the provider back.
  await app.keyboard.press('Escape');
  await expect(tip(root)).toHaveCount(0);
  await expect(tile(root, 'codex')).toHaveAttribute('aria-pressed', 'true');
  await at('ArrowLeft', 0);
  await chart(root).blur();
  await expect(tip(root)).toHaveCount(0);
  await app.keyboard.press('Escape');
  await expect(tile(root, 'codex')).toHaveAttribute('aria-pressed', 'false');
});

test('usage_escape_and_show_all_return_the_focus_to_the_tile', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  await tile(root, 'codex').click();
  await root.locator('[data-chart="bars"]').focus();
  await app.keyboard.press('Escape');
  await expect(tile(root, 'codex')).toHaveAttribute('aria-pressed', 'false');
  await expect(tile(root, 'codex')).toBeFocused();
  await tile(root, 'claude').click();
  await root.getByRole('button', { name: 'Show all providers' }).click();
  await expect(tile(root, 'claude')).toHaveAttribute('aria-pressed', 'false');
  await expect(tile(root, 'claude')).toBeFocused();
  await expect(root.getByRole('button', { name: 'Show all providers' })).toHaveCount(0);
});

test('usage_provider_without_records_has_no_peak_and_no_rate', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  await expect(tile(root, 'antigravity')).toContainText('No records');
  await expect(tile(root, 'antigravity')).not.toContainText('%');
  await expect(root.locator('.u5-peak-lbl')).toHaveCount(1);
  await tile(root, 'antigravity').click();
  for (const mode of ['cost', 'tokens']) {
    await root.locator(`[data-mode="${mode}"]`).click();
    for (const kind of ['trend', 'bars']) {
      await root.locator(`[data-chart="${kind}"]`).click();
      await expect(chart(root)).toBeVisible();
      await expect(root.locator('.u5-peak-lbl, .u5-avg-lbl, .u5-avg-line')).toHaveCount(0);
      await expect(chart(root)).not.toHaveAttribute('aria-label', /Peak|average/);
    }
    await expect(root.locator('.u5-headline-val')).toHaveText('—');
    await expect(root.locator('.u5-headline-sub')).toHaveText('No records in this range');
    await expect(root.locator('.u5-hero-top')).not.toContainText(/cache/i);
  }
});

test('usage_empty_scope_keeps_the_tiles_the_quota_and_show_all', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const agy = { updated_at: Math.floor(Date.now() / 1000), groups: [{ name: 'Gemini Models', buckets: [{ id: 'g7', window: 'weekly' as const, left_pct: 71, resets_at: Math.floor(Date.now() / 1000) + 86_400 }] }] };
  const root = await openUsage(app, (days) => answer(days, () => undefined), [], agy);
  await expect(root.locator('[data-spot]')).toHaveCount(3);
  for (const p of ['claude', 'codex', 'antigravity']) await expect(tile(root, p)).toContainText('No records');
  await expect(chart(root)).toHaveCount(0);
  await expect(root.locator('[data-agy-quota]')).toContainText('Gemini: 7d 29% used');
  await tile(root, 'claude').click();
  await expect(root.locator('.u5-headline-sub')).toHaveText('No records in this range');
  await root.getByRole('button', { name: 'Show all providers' }).click();
  await expect(tile(root, 'claude')).toBeFocused();
  await root.locator('[data-agy-open-limits]').click();
  await expect(root.locator('[data-mode="limits"]')).toHaveAttribute('aria-selected', 'true');
});

test('usage_chart_title_names_the_unit_and_the_mix_belongs_to_tokens', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  const ink = (l: Locator) => l.evaluate((e) => getComputedStyle(e).color);
  for (const [days, unit] of [['1', 'hour'], ['7', 'day'], ['30', 'day'], ['90', 'week']]) {
    await root.locator(`[data-days="${days}"]`).click();
    await expect(root.getByRole('heading', { name: `Cost per ${unit}`, exact: true })).toBeVisible();
  }
  await expect(root.getByRole('heading', { name: 'Token mix' })).toHaveCount(0);
  await root.locator('[data-mode="tokens"]').click();
  await expect(root.getByRole('heading', { name: 'Tokens per week' })).toBeVisible();
  await expect(root.getByRole('heading', { name: 'Token mix' })).toBeVisible();
  // Small headings have the text colour of the page, not the grey of a note.
  const text = await ink(root.locator('.u5-headline-val'));
  for (const h of await root.locator('h2, h3').all()) expect(await ink(h)).toBe(text);
});

test('usage_breakdown_shows_the_provider_in_front', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const lists = {
    total: { tokens: 32_500, parts: [32_500, 0, 0, 0] as [number, number, number, number], cost_micro: 22_000_000, unpriced: 500, turns: 1 },
    models: [group('claude-opus-5-5', 'claude', usd(20, 20_000)), group('gpt-5', 'codex', usd(2, 2000)), group('mystery-1', 'codex', { tokens: 500, cost_micro: 0, unpriced: 500 })],
    folders: [group('/elsewhere/both', 'claude', usd(12, 12_000), { claude: usd(10, 10_000), codex: usd(2, 2000) }), group('/elsewhere/mystery', 'codex', { tokens: 500, cost_micro: 0, unpriced: 500 })],
  };
  const root = await openUsage(app, (days) => used(days, lists));
  const rows = root.locator('table.u5-bt tbody tr');
  await root.locator('[data-dim="model"]').click();
  await expect(rows.first()).toContainText('claude-opus-5-5');
  await expect(rows.last()).toContainText('price unknown');
  await expect(root.locator('.u5-foot-note')).toContainText('some tokens have no list price');
  await tile(root, 'codex').click();
  await expect(rows.first()).toContainText('gpt-5');
  await expect(rows.last()).toContainText('claude-opus-5-5');

  // A project shows the part of that provider beside the whole; a part without a price is not zero.
  await root.locator('[data-dim="project"]').click();
  await root.locator('[data-worktree-rollup] input').uncheck();
  expect(await heads(root)).toEqual(['Project', '', 'Codex', 'All cost', 'Tokens', 'Sessions']);
  const both = rows.filter({ hasText: 'both' });
  await expect(both.locator('td').nth(2)).toHaveText('$2.00');
  await expect(both.locator('td').nth(3)).toHaveText('$12.00');
  await expect(rows.filter({ hasText: 'mystery' }).locator('td').nth(2)).toHaveText('—');

  // The chosen column differs in weight, not only in colour.
  await root.locator('[data-dim="period"]').click();
  const weight = (l: Locator) => l.evaluate((e) => Number(getComputedStyle(e).fontWeight));
  expect(await heads(root)).toEqual(['Week', '', 'Total', 'Claude', 'Codex', 'Antigravity']);
  expect(await weight(rows.first().locator('td.spot-col'))).toBeGreaterThan(await weight(rows.first().locator('td').nth(3)));
});

test('usage_tab_rows_take_arrows_home_and_end', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  const press = async (key: string, to: string) => {
    await app.keyboard.press(key);
    await expect(root.locator(to)).toBeFocused();
    await expect(root.locator(to)).toHaveAttribute('aria-selected', 'true');
  };
  await root.locator('[data-dim="period"]').focus();
  await press('End', '[data-dim="project"]');
  await press('ArrowRight', '[data-dim="model"]');
  await press('ArrowLeft', '[data-dim="project"]');
  await press('Home', '[data-dim="model"]');
  await root.locator('[data-chart="trend"]').focus();
  await press('ArrowRight', '[data-chart="bars"]');
  await root.locator('[data-mode="cost"]').focus();
  await press('ArrowRight', '[data-mode="tokens"]');
});

for (const width of [1440, 760])
  test(`usage_captions_and_time_labels_are_whole_at_${width}`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    const home = '/elsewhere/a-project-with-a-rather-long-name-of-its-own';
    const folders = [group(`${home}/.worktrees/a-worktree-with-an-even-longer-name-for-one-ticket`, 'claude', usd(12345.67, 987_654_321)), group(home, 'codex', usd(1))];
    const mac = (days: number) => used(days, { folders });
    await app.setViewportSize({ width, height: 900 });
    const root = await openUsage(app, mac, [{ machine: 'a-mac-with-a-long-name', detail: mac }]);
    for (const roll of [true, false]) {
      await root.locator('[data-dim="project"]').click();
      await root.locator('[data-worktree-rollup] input').setChecked(roll);
      await expect(root.locator('table.u5-bt tbody')).toContainText(roll ? '1 worktree' : 'worktree of a-project-with-a-rather-long-name-of-its-own');
      const cut = await root.locator('table.u5-bt tbody td, table.u5-bt tbody .u5-name-cell > *').evaluateAll((els) =>
        els.filter((e) => e.getClientRects().length > 0 && (e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1)).map((e) => e.textContent));
      expect(cut, 'captions and amounts that are cut').toEqual([]);
      expect(await root.locator('.u5-table-scroll').evaluate((e) => e.scrollWidth <= e.clientWidth + 1), 'the table fits').toBe(true);
    }
    // The time labels never touch, and the last one always stands there.
    for (const days of ['1', '7', '30', '90'])
      for (const kind of ['trend', 'bars']) {
        await root.locator(`[data-days="${days}"]`).click();
        await root.locator(`[data-chart="${kind}"]`).click();
        const boxes = await root.locator('.u5-tick-lbl').evaluateAll((els) => els.map((e) => e.getBoundingClientRect()).map((r) => [r.left, r.right]).sort((a, b) => a[0]! - b[0]!));
        expect(boxes.length, `labels of ${days} days`).toBeGreaterThan(2);
        for (let i = 1; i < boxes.length; i++) expect(boxes[i]![0]! - boxes[i - 1]![1]!, `gap ${i} of ${days} days, ${kind}`).toBeGreaterThan(6);
      }
  });

test('usage_breakdown_without_a_model_or_project_has_one_empty_row', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  for (const dim of ['model', 'project']) {
    await root.locator(`[data-dim="${dim}"]`).click();
    const cell = root.locator('table.u5-bt tbody td');
    await expect(cell).toHaveCount(1);
    await expect(cell).toHaveText('No records in this range');
    await expect(cell).toHaveAttribute('colspan', String((await heads(root)).length));
  }
});

test('usage_toolbar_has_the_size_of_the_settings_controls', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  const height = async (l: Locator) => (await l.boundingBox())!.height;
  await expect(root.locator('[data-usage-modes]')).toHaveCSS('border-top-width', '0px');
  expect(await height(root.locator('[data-usage-modes]'))).toBe(28);
  expect(await height(root.getByRole('group', { name: 'Range' }))).toBe(28);
  expect(await height(root.getByRole('combobox', { name: 'Scope' }))).toBe(28);
  const tab = root.locator('[data-mode="limits"]');
  expect(await height(tab)).toBe(24);
  expect((await tab.boundingBox())!.width).toBeGreaterThanOrEqual(68);
  await expect(root.getByRole('button', { name: 'Refresh usage' })).toBeVisible();
});

test('usage_only_the_two_ends_of_a_breakdown_bar_are_round', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => used(days));
  const corners = (l: Locator) => l.evaluateAll((all) => all.map((e) => { const s = getComputedStyle(e); return [s.borderTopLeftRadius, s.borderTopRightRadius]; }));
  const bars = root.locator('table.u5-bt tbody tr .u5-mini-track');
  // Codex has records in the last two days only: two parts in the first week, one in the week before.
  expect(await corners(bars.nth(0).locator('.u5-mini-seg'))).toEqual([['2px', '0px'], ['0px', '2px']]);
  expect(await corners(bars.nth(1).locator('.u5-mini-seg'))).toEqual([['2px', '2px']]);
});
