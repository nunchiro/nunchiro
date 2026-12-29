// Usage page redesign: 3-tab Cost | Tokens | Limits (no Alerts tab), unified Trend | Bars chart synced to 1d/7d/30d/90d,
// clickable provider spotlight, range-synced Breakdown with provider-colored stacked mini-bars, hidden absent Claude 5h
// window + extra model weekly windows, Codex reset preferences tucked inside Limits, honest Antigravity card, and zero
// horizontal overflow at desktop and mobile widths.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const H = 3_600_000;
const D = 24 * H;
const iso = (msAgo: number) => new Date(Date.now() - msAgo).toISOString().replace(/\.\d+Z$/, '.000Z');

function writeJsonl(file: string, lines: unknown[]) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, lines.map((l) => JSON.stringify(l)).join('\n') + '\n');
}

function seedUsage(core: Core, projectDir: string) {
  const nowSec = Math.floor(Date.now() / 1000);
  // Claude statusline limits with ONLY seven_day + seven_day_opus (5-hour window intentionally absent!).
  const claudeLimits = {
    own: {
      at: nowSec - 60,
      weekly: { left_pct: 38, resets_at: nowSec + 2 * 86_400 },
      extra: {
        seven_day_opus: { left_pct: 72, resets_at: nowSec + 2 * 86_400 },
      },
    },
  };
  fs.writeFileSync(path.join(core.home, 'claude-limits.json'), JSON.stringify(claudeLimits), { mode: 0o600 });

  writeJsonl(path.join(core.home, 'claude-home/projects/p/s1.jsonl'), [
    {
      type: 'assistant',
      timestamp: iso(1 * H),
      cwd: projectDir,
      sessionId: 'sess-c1',
      message: {
        id: 'mc1',
        model: 'claude-opus-5-5',
        usage: { input_tokens: 100_000, output_tokens: 40_000, cache_creation_input_tokens: 50_000, cache_read_input_tokens: 400_000 },
      },
    },
    {
      type: 'assistant',
      timestamp: iso(3 * D),
      cwd: `${projectDir}/.worktrees/wt-1`,
      sessionId: 'sess-c2',
      message: {
        id: 'mc2',
        model: 'claude-sonnet-5-5',
        usage: { input_tokens: 60_000, output_tokens: 20_000, cache_creation_input_tokens: 10_000, cache_read_input_tokens: 200_000 },
      },
    },
  ]);

  const day = new Date();
  const codexDir = path.join(
    core.home,
    'codex-home/sessions',
    String(day.getUTCFullYear()),
    String(day.getUTCMonth() + 1).padStart(2, '0'),
    String(day.getUTCDate()).padStart(2, '0'),
  );
  writeJsonl(path.join(codexDir, 'r.jsonl'), [
    { timestamp: iso(2 * H), type: 'session_meta', payload: { id: 'sess-x1', cwd: projectDir } },
    { timestamp: iso(2 * H), type: 'turn_context', payload: { model: 'gpt-5' } },
    {
      timestamp: iso(2 * H),
      type: 'event_msg',
      payload: {
        type: 'token_count',
        info: {
          total_token_usage: { total_tokens: 250_000 },
          last_token_usage: { input_tokens: 200_000, cached_input_tokens: 100_000, output_tokens: 50_000 },
        },
        rate_limits: {
          // Weekly in primary, 5h in secondary to prove duration-based classification end-to-end!
          primary: { used_percent: 74, window_minutes: 10080, resets_at: nowSec + 4 * 86_400 },
          secondary: { used_percent: 34, window_minutes: 300, resets_at: nowSec + 2 * 3600 },
        },
      },
    },
  ]);

  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  }
}

async function openUsage(app: Page) {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'usage');
  const root = app.locator('#s-usage');
  await expect(root).toBeVisible();
  await root.locator('[data-mode="cost"]').click(); // the page opens on Limits
  return root;
}

test('usage_redesign_tabs_charts_spotlight_and_breakdown', async ({ app, core }) => {
  const demo = core.project('demo');
  seedUsage(core, demo);
  core.shell(demo, 'alpha');

  const root = await openUsage(app);

  // 1. Clean 3-tab switcher: Limits | Cost | Tokens — NO Alerts tab.
  const modeTabs = root.locator('[data-usage-modes] [role="tab"]');
  await expect(modeTabs).toHaveCount(3);
  await expect(modeTabs.nth(0)).toHaveText('Limits');
  await expect(modeTabs.nth(1)).toHaveText('Cost');
  await expect(modeTabs.nth(2)).toHaveText('Tokens');
  await expect(root.getByRole('tab', { name: /Alerts/i })).toHaveCount(0);

  // Cost is chosen (the page opens on Limits), default range 30d.
  await expect(modeTabs.nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(root.locator('[data-days="30"]')).toHaveAttribute('aria-pressed', 'true');

  // 2. Unified Trend | Bars switcher (no 7x24 grid) + responsive 1:1 SVG chart.
  await expect(root.locator('table.u4-hours')).toHaveCount(0);
  await expect(root.locator('table.u4-cal')).toHaveCount(0);
  const chartTabs = root.locator('[data-chart-modes] [role="tab"]');
  await expect(chartTabs).toHaveCount(2);
  await expect(chartTabs.nth(0)).toHaveAttribute('aria-selected', 'true');
  const svg = root.locator('svg.u5-chart-svg');
  await expect(svg).toBeVisible();
  const vb = await svg.getAttribute('viewBox');
  expect(vb).toMatch(/^0 0 \d+ 216$/);

  // Switch Trend -> Bars and check bars render; switch ranges 1d / 7d / 30d / 90d.
  await chartTabs.nth(1).click();
  await expect(chartTabs.nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(svg.locator('rect.u5-bar').first()).toBeVisible();
  await chartTabs.nth(0).click();

  // Range-synced Breakdown tab labels:
  const periodTab = root.locator('[data-dim="period"]');
  // 30d default shows Period + Day/Week toggle.
  await expect(periodTab).toHaveAttribute('aria-selected', 'true');
  await expect(periodTab).toHaveText('Period');
  await expect(root.locator('table.u5-bt thead th').first()).toHaveText('Week');
  await expect(root.locator('[data-gran="day"]')).toBeVisible();
  await expect(root.locator('[data-gran="week"]')).toBeVisible();
  await root.locator('[data-gran="day"]').click();
  await expect(root.locator('table.u5-bt thead th').first()).toHaveText('Day');

  // 1d -> Hour (24 hourly buckets).
  await root.locator('[data-days="1"]').click();
  await expect(periodTab).toHaveText('Hour');
  await expect(root.locator('table.u5-bt tbody tr')).toHaveCount(24);

  // 7d -> Day (7 rows).
  await root.locator('[data-days="7"]').click();
  await expect(periodTab).toHaveText('Day');
  await expect(root.locator('table.u5-bt tbody tr')).toHaveCount(7);

  // 90d -> Week (13 rows).
  await root.locator('[data-days="90"]').click();
  await expect(periodTab).toHaveText('Week');
  await expect(root.locator('table.u5-bt tbody tr')).toHaveCount(13);

  // Back to 30d.
  await root.locator('[data-days="30"]').click();

  // 3. Clickable provider spotlight brightening + dimming peers + Breakdown highlight + Clear/Escape.
  const claudeCard = root.locator('[data-spot="claude"]');
  const codexCard = root.locator('[data-spot="codex"]');
  await claudeCard.click();
  await expect(claudeCard).toHaveAttribute('aria-pressed', 'true');
  await expect(claudeCard).toHaveCSS('outline-style', 'solid');
  await expect(codexCard).toHaveAttribute('aria-pressed', 'false');
  await expect(codexCard).toHaveCSS('outline-style', 'none');
  await expect(root.locator('[data-spot-clear]')).toBeVisible();
  await expect(root.locator('table.u5-bt thead th.spot-col')).toContainText('Claude');
  // The newest day can be empty before 01:00. Both seeded Claude days must light up.
  await expect(root.locator('table.u5-bt tr .u5-mini-seg.claude:visible')).toHaveCount(2);

  // Project Breakdown renders stacked mini-bars, the provider in front and the rest, + Roll up worktrees toggle.
  await root.locator('[data-dim="project"]').click();
  await expect(root.locator('[data-worktree-rollup]')).toBeVisible();
  await expect(root.locator('table.u5-bt tbody tr').first().locator('.u5-mini-seg')).toHaveCount(2);
  await expect(root.locator('table.u5-bt tbody tr').first().locator('.u5-mini-seg.rest')).toHaveCount(1);

  // Clear spotlight via Escape.
  await app.keyboard.press('Escape');
  await expect(claudeCard).toHaveAttribute('aria-pressed', 'false');
  await expect(root.locator('[data-spot-clear]')).toHaveCount(0);

  // Switch to Tokens tab.
  await modeTabs.nth(2).click();
  await expect(modeTabs.nth(2)).toHaveAttribute('aria-selected', 'true');
  await expect(root.locator('.u5-headline-val')).toContainText(/[0-9]/);
});

test('usage_redesign_limits_hides_absent_claude_5h_and_houses_codex_prefs', async ({ app, core }) => {
  const demo = core.project('demo');
  seedUsage(core, demo);
  core.shell(demo, 'alpha');

  const root = await openUsage(app);
  await root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();

  // Claude card: Weekly + Weekly Opus rendered, absent 5-hour window HIDDEN (zero striped off bars), Open Claude usage link shown.
  const claude = root.locator('[data-limit="claude:own"]');
  await expect(claude).toBeVisible();
  await expect(claude.locator('[data-window]')).toHaveCount(2);
  await expect(claude).toContainText('62%');
  await expect(claude).toContainText('28%');
  await expect(claude.locator('.u6-lrow.off')).toHaveCount(0);
  const extLink = claude.locator('a[href="https://claude.ai/settings/usage"]');
  await expect(extLink).toBeVisible();

  // Codex card: 5h + 7d classified by duration (not primary/secondary position!) + collapsible reset preferences.
  const codex = root.locator('[data-limit="codex:own"]');
  await expect(codex).toBeVisible();
  await expect(codex).toContainText('34%');
  await expect(codex).toContainText('74%');
  await expect(codex.locator('[data-window="h5"]')).toContainText('5-hour window');
  // No internal jargon or doc IDs leaked to user-facing copy.
  await expect(root).not.toContainText('ADR 0001');
  await expect(root).not.toContainText('zero fake bars');
  await expect(root).not.toContainText('app-server');
  const prefs = root.locator('details.u5-quiet-prefs');
  await expect(prefs).toBeVisible();
  await expect(prefs).not.toHaveAttribute('open', '');
  await prefs.locator('summary').click();
  await expect(prefs.locator('[data-setting="usage.codex_resets"]')).toBeVisible();
  await expect(prefs.locator('[data-setting="usage.codex_reset_agent"]').first()).toBeVisible();

  // Honest Antigravity local card (zero fake 5h/7d quota bars).
  const agy = root.locator('[data-limit="antigravity:local"]');
  await expect(agy).toBeVisible();
  await expect(agy.locator('[data-window]')).toHaveCount(0);
  await agy.locator('[data-agy-spotlight]').click();
  await expect(root.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]')).toHaveAttribute('aria-selected', 'true');
  await expect(root.locator('[data-spot="antigravity"]')).toHaveAttribute('aria-pressed', 'true');
});

test('usage_redesign_zero_horizontal_overflow_desktop_and_mobile', async ({ app, core }) => {
  const demo = core.project('demo');
  seedUsage(core, demo);
  core.shell(demo, 'alpha');

  for (const vp of [
    { width: 1440, height: 900 },
    { width: 390, height: 844 },
  ]) {
    await app.setViewportSize(vp);
    const root = await openUsage(app);
    await expect(root.locator('svg.u5-chart-svg')).toBeVisible();
    for (const mode of ['cost', 'tokens', 'limits'] as const) {
      await root.locator(`[data-usage-modes] [role="tab"][data-mode="${mode}"]`).click();
      const overflow = await root.evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(overflow, `overflow in ${mode} at ${vp.width}px`).toBeLessThanOrEqual(1);
    }
  }
});

test('usage_redesign_r1_fixes_yaxis_unpriced_search_deeplink_and_esc', async ({ app, core }) => {
  const demo = core.project('demo');
  seedUsage(core, demo);
  // Add an unpriced model event to verify U-18 honesty (never "$0.00" / "0%" for unpriced usage).
  writeJsonl(path.join(core.home, 'claude-home/projects/p/unpriced.jsonl'), [
    {
      type: 'assistant',
      timestamp: iso(1 * H),
      cwd: demo,
      sessionId: 'sess-u1',
      message: {
        id: 'mu1',
        model: 'claude-mystery-99',
        usage: { input_tokens: 12_000, output_tokens: 3_000 },
      },
    },
  ]);
  core.shell(demo, 'alpha');

  const root = await openUsage(app);
  await expect(root.locator('svg.u5-chart-svg')).toBeVisible();

  // 1. Y-axis ticks below $1 never render ugly "$0.3" or "$0.8" rounding.
  const yLabels = await root.locator('svg.u5-chart-svg text.u5-axis-lbl').allTextContents();
  for (const lbl of yLabels) {
    expect(lbl).not.toMatch(/^\$0\.\d$/);
  }

  // 2. Unpriced model row renders "—" for cost and "—" for share (never "$0.00" or "0%").
  await root.locator('[data-dim="model"]').click();
  const mysteryRow = root.locator('table.u5-bt tbody tr', { hasText: 'claude-mystery-99' });
  await expect(mysteryRow).toBeVisible();
  await expect(mysteryRow.locator('td').nth(3)).toHaveText('—');
  await expect(mysteryRow.locator('td').nth(2)).toHaveText('—');

  // 3. Esc in Settings search clears search without hijacking spotlight.
  await root.locator('[data-spot="claude"]').click();
  await expect(root.locator('[data-spot="claude"]')).toHaveAttribute('aria-pressed', 'true');
  const search = app.locator('.settings input.search');
  await search.focus();
  await search.fill('Codex reset');
  await app.keyboard.press('Escape');
  await expect(search).toHaveValue('');
  await expect(root.locator('[data-spot="claude"]')).toHaveAttribute('aria-pressed', 'true');

  // 4. Settings search deep-link reaches Codex reset preferences and only fires once (revisiting Usage leaves the preferences closed).
  await search.fill('Codex reset');
  const hit = app.locator('.smatches button.smatch').first();
  await expect(hit).toBeVisible();
  await hit.click();
  await expect(root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]')).toHaveAttribute('aria-selected', 'true');
  await expect(root.locator('[data-setting="usage.codex_resets"]')).toBeVisible();

  // Navigate away to Appearance and back to Usage: the deep link must NOT open the preferences again.
  await goPage(app, 'appearance');
  await goPage(app, 'usage');
  await expect(root.locator('details.u5-quiet-prefs')).toBeVisible();
  await expect(root.locator('details.u5-quiet-prefs')).not.toHaveAttribute('open', '');
});

test('usage_chart_bars_mode_renders_avg_line_and_label_after_bars', async ({ app, core }) => {
  const demo = core.project('demo');
  seedUsage(core, demo);
  core.shell(demo, 'alpha');

  const root = await openUsage(app);
  const chartTabs = root.locator('[data-chart-modes] [role="tab"]');
  await chartTabs.nth(1).click();
  await expect(chartTabs.nth(1)).toHaveAttribute('aria-selected', 'true');

  const svg = root.locator('svg.u5-chart-svg');
  await expect(svg.locator('rect.u5-bar').first()).toBeVisible();
  await expect(svg.locator('text.u5-avg-lbl')).toBeVisible();

  const order = await svg.evaluate((el) => {
    const bars = [...el.querySelectorAll('rect.u5-bar')];
    const avgLine = el.querySelector('.u5-avg-line');
    const avgLbl = el.querySelector('text.u5-avg-lbl');
    if (!bars.length || !avgLine || !avgLbl) return null;
    const after = (a: Element, b: Element) => Boolean(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
    return {
      barCount: bars.length,
      lineAfterAllBars: bars.every((b) => after(b, avgLine)),
      lblAfterAllBars: bars.every((b) => after(b, avgLbl)),
      lblBesideBars: bars.every((b) => b.getBoundingClientRect().right <= avgLbl.getBoundingClientRect().left),
    };
  });
  expect(order).not.toBeNull();
  expect(order!.lineAfterAllBars).toBe(true);
  expect(order!.lblAfterAllBars).toBe(true);
  expect(order!.lblBesideBars).toBe(true);
  // A label does not stop the pointer: the value under it still opens.
  for (const label of ['.u5-peak-lbl', '.u5-avg-lbl']) {
    await svg.locator(label).hover({ force: true }); // the chart may be what the pointer meets there
    await expect(root.locator('.u5-chart-tip')).toBeVisible();
    await app.mouse.move(0, 0);
    await expect(root.locator('.u5-chart-tip')).toHaveCount(0);
  }
});
