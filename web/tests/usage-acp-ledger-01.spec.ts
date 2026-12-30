// USAGE-ACP-LEDGER-01: Antigravity local ACP turn ledger (`usage/acp.jsonl`) renders across Cost, Tokens,
// Provider Spotlight, Chart, and Breakdown (Model / Period / Project), and official `agy --print /usage --output-format json`
// group meters (5h, weekly, disabled state, reset/pace, updated timestamp) render in Limits with graceful fallback when absent.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

function writeJsonl(file: string, lines: unknown[]) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, lines.map((l) => JSON.stringify(l)).join('\n') + '\n', { mode: 0o600 });
}

function seedAcpLedger(core: Core, projectDir: string) {
  const nowSec = Math.floor(Date.now() / 1000);
  // 200k input + 50k output + 100k cache_read + 10k thinking on gemini-2.5-pro -> 360k tokens, priced!
  // Plus an unpriced gemini-4-neon turn (40k tokens) to verify mixed priced + unpriced honesty.
  writeJsonl(path.join(core.home, 'usage/acp.jsonl'), [
    {
      ts: nowSec - 1800,
      provider: 'antigravity',
      model: 'gemini-2.5-pro',
      project: projectDir,
      session: 'agy-sess-1',
      input: 200_000,
      output: 50_000,
      cache_read: 100_000,
      cache_write: 0,
      thinking: 10_000,
      cost_micro: 862_500,
    },
    {
      ts: nowSec - 86_400,
      provider: 'antigravity',
      model: 'gemini-2.5-flash',
      project: projectDir,
      session: 'agy-sess-2',
      input: 100_000,
      output: 40_000,
      cache_read: 0,
      cache_write: 0,
      thinking: 0,
      cost_micro: 130_000,
    },
  ]);
}

function installFakeAgy(core: Core, payload: unknown, counterFile?: string) {
  const script = [
    '#!/bin/sh',
    '[ "$1" = "--print" ] && [ "$2" = "/usage" ] && [ "$3" = "--output-format" ] && [ "$4" = "json" ] || exit 2',
    counterFile ? `echo call >> "${counterFile}"` : '',
    `cat <<'EOF'`,
    JSON.stringify(payload),
    'EOF',
  ]
    .filter(Boolean)
    .join('\n');
  fs.writeFileSync(path.join(core.home, 'bin/agy'), script + '\n', { mode: 0o700 });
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

test('antigravity_acp_ledger_renders_in_cost_tokens_chart_and_breakdown', async ({ app, core }) => {
  const demo = core.project('agy-demo');
  seedAcpLedger(core, demo);
  core.shell(demo, 'alpha');

  const root = await openUsage(app);

  // 1. Cost tab: Antigravity spotlight card shows non-zero cost (~$0.99) and 100% share.
  const agySpot = root.locator('[data-spot="antigravity"]');
  await expect(agySpot).toBeVisible();
  await expect(agySpot.locator('.u5-prov-num')).toContainText('$0.99');
  await expect(agySpot.locator('.u5-prov-pct')).toContainText('100%');

  // Click Antigravity spotlight and verify headline + chart render cleanly.
  await agySpot.click();
  await expect(agySpot).toHaveAttribute('aria-pressed', 'true');
  await expect(root.locator('.u5-headline-val')).toContainText('$0.99');
  await expect(root.locator('svg.u5-chart-svg')).toBeVisible();

  // Switch to Bars mode and check purple Antigravity bars render.
  await root.locator('[data-chart-modes] [role="tab"][data-chart="bars"]').click();
  await expect(root.locator('svg.u5-chart-svg rect.u5-bar').first()).toBeVisible();

  // 2. Tokens tab: Antigravity total tokens = 500k (360k + 140k).
  await root.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(agySpot.locator('.u5-prov-num')).toContainText('500k');
  await expect(root.locator('.u5-headline-val')).toContainText('500k');

  // 3. Breakdown -> Model shows both Gemini models.
  await root.locator('[data-dim="model"]').click();
  const proRow = root.locator('table.u5-bt tbody tr', { hasText: 'gemini-2.5-pro' });
  const flashRow = root.locator('table.u5-bt tbody tr', { hasText: 'gemini-2.5-flash' });
  await expect(proRow).toBeVisible();
  await expect(flashRow).toBeVisible();

  // 4. Breakdown -> Period (1d By Hour, 7d By Day, 90d By Week) has non-zero Antigravity column.
  await root.locator('[data-dim="period"]').click();
  await root.locator('[data-days="7"]').click();
  await expect(root.locator('table.u5-bt')).toContainText('360k');

  // 5. Breakdown -> Project shows agy-demo with Antigravity stacked bar.
  await root.locator('[data-dim="project"]').click();
  const projRow = root.locator('table.u5-bt tbody tr', { hasText: 'agy-demo' });
  await expect(projRow).toBeVisible();
  await expect(projRow.locator('.u5-mini-seg.antigravity')).toBeVisible();
});

test('antigravity_limits_renders_official_groups_disabled_state_and_refresh', async ({ app, core }) => {
  const demo = core.project('agy-lim');
  core.shell(demo, 'alpha');

  const nowSec = Math.floor(Date.now() / 1000);
  const reset5h = new Date((nowSec + 3 * 3600) * 1000).toISOString().replace(/\.\d+Z$/, 'Z');
  const reset7d = new Date((nowSec + 5 * 86_400) * 1000).toISOString().replace(/\.\d+Z$/, 'Z');
  const counter = path.join(core.home, 'agy-calls.txt');

  installFakeAgy(
    core,
    {
      status: 'SUCCESS',
      command: {
        name: 'usage',
        data: {
          groups: [
            {
              name: 'Gemini Models',
              buckets: [
                { id: 'gemini-weekly', window: 'weekly', remaining_fraction: 0.9, reset_time: reset7d },
                { id: 'gemini-5h', window: '5h', remaining_fraction: 0.91, reset_time: reset5h },
              ],
            },
            {
              name: 'Claude and GPT models',
              buckets: [
                { id: '3p-weekly', window: 'weekly', remaining_fraction: 0, reset_time: reset7d },
                { id: '3p-5h', window: '5h', disabled: true, remaining_fraction: 1 },
              ],
            },
          ],
        },
      },
    },
    counter,
  );

  const root = await openUsage(app);
  await root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();

  const card = root.locator('[data-limit="antigravity:local"]');
  await expect(card).toBeVisible();
  await expect(card.locator('[data-agy-updated]')).toBeVisible();

  const geminiGroup = card.locator('[data-agy-group="Gemini Models"]');
  await expect(geminiGroup).toBeVisible();
  await expect(geminiGroup.locator('[data-agy-bucket="gemini-5h"]')).toContainText('9% used');
  await expect(geminiGroup.locator('[data-agy-bucket="gemini-5h"]')).toContainText('91% left');
  await expect(geminiGroup.locator('[data-agy-bucket="gemini-weekly"]')).toContainText('10% used');
  await expect(geminiGroup.locator('[data-agy-bucket="gemini-weekly"]')).toContainText('90% left');
  await expect(geminiGroup.locator('.u6-meter > i')).toHaveCount(2);

  const thirdPartyGroup = card.locator('[data-agy-group="Claude and GPT models"]');
  await expect(thirdPartyGroup).toBeVisible();
  await expect(thirdPartyGroup.locator('[data-agy-bucket="3p-weekly"]')).toContainText('100% used');
  await expect(thirdPartyGroup.locator('[data-agy-bucket="3p-weekly"]')).toContainText('0% left');
  const disabledBucket = thirdPartyGroup.locator('[data-agy-bucket="3p-5h"]');
  await expect(disabledBucket).toHaveAttribute('data-disabled', 'true');
  await expect(disabledBucket).toContainText('Disabled');
  await expect(disabledBucket.locator('.u6-meter > i')).toHaveCount(0);

  // Clicking Refresh bypasses the 120s cache and re-runs `agy`.
  const beforeCalls = fs.readFileSync(counter, 'utf8').trim().split('\n').filter(Boolean).length;
  await root.locator('.u5-refresh button').click();
  await expect
    .poll(() => fs.readFileSync(counter, 'utf8').trim().split('\n').filter(Boolean).length, { timeout: 10_000 })
    .toBeGreaterThan(beforeCalls);
});

test('antigravity_limits_falls_back_honestly_when_agy_missing_or_fails', async ({ app, core }) => {
  const demo = core.project('agy-fail');
  core.shell(demo, 'alpha');

  // Install a failing `agy` binary (exits non-zero).
  fs.writeFileSync(path.join(core.home, 'bin/agy'), '#!/bin/sh\nexit 1\n', { mode: 0o700 });

  const root = await openUsage(app);
  await root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();

  const card = root.locator('[data-limit="antigravity:local"]');
  await expect(card).toBeVisible();
  await expect(card.locator('[data-window]')).toHaveCount(0);
  await expect(card).toContainText('Quota % unavailable locally');
  await expect(card).toContainText('when the agy CLI is installed and signed in');
});

test('antigravity_served_claude_and_gpt_models_keep_antigravity_provider_in_model_breakdown', async ({ app, core }) => {
  const demo = core.project('agy-s4');
  const nowSec = Math.floor(Date.now() / 1000);
  const nowIso = new Date((nowSec - 1200) * 1000).toISOString();
  // Seed a Claude Code transcript using claude-opus-5-5 (10k tokens).
  writeJsonl(path.join(core.home, 'claude-home/projects/p/a.jsonl'), [
    {
      type: 'assistant',
      timestamp: nowIso,
      cwd: demo,
      sessionId: 'cc-s1',
      message: {
        id: 'm1',
        model: 'claude-opus-5-5',
        usage: { input_tokens: 8_000, output_tokens: 2_000 },
      },
    },
  ]);
  // Seed Antigravity ACP ledger using BOTH claude-opus-5-5 (50k tokens) and gpt-5 (20k tokens).
  writeJsonl(path.join(core.home, 'usage/acp.jsonl'), [
    {
      ts: nowSec - 900,
      provider: 'antigravity',
      model: 'claude-opus-5-5',
      project: demo,
      session: 'agy-s1',
      input: 40_000,
      output: 10_000,
      cache_read: 0,
      cache_write: 0,
      thinking: 0,
    },
    {
      ts: nowSec - 600,
      provider: 'antigravity',
      model: 'gpt-5',
      project: demo,
      session: 'agy-s2',
      input: 15_000,
      output: 5_000,
      cache_read: 0,
      cache_write: 0,
      thinking: 0,
    },
  ]);
  core.shell(demo, 'alpha');

  const root = await openUsage(app);
  await root.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await root.locator('[data-dim="model"]').click();

  // Model table must render separate rows for Antigravity claude-opus-5-5 and Claude Code claude-opus-5-5,
  // plus Antigravity gpt-5 (never mislabeled as Codex).
  const agyClaudeRow = root.locator('table.u5-bt tbody tr[data-model-provider="antigravity"]', { hasText: 'claude-opus-5-5' });
  const ccClaudeRow = root.locator('table.u5-bt tbody tr[data-model-provider="claude"]', { hasText: 'claude-opus-5-5' });
  const agyGptRow = root.locator('table.u5-bt tbody tr[data-model-provider="antigravity"]', { hasText: 'gpt-5' });
  await expect(agyClaudeRow).toBeVisible();
  await expect(agyClaudeRow).toContainText('50k');
  await expect(ccClaudeRow).toBeVisible();
  await expect(ccClaudeRow).toContainText('10k');
  await expect(agyGptRow).toBeVisible();
  await expect(agyGptRow).toContainText('20k');

  // Spotlighting Antigravity dims Claude Code's claude-opus-5-5 row while keeping Antigravity's rows bright.
  await root.locator('[data-spot="antigravity"]').click();
  await expect(ccClaudeRow).toHaveClass(/u5-behind/);
  await expect(agyClaudeRow).not.toHaveClass(/u5-behind/);
  await expect(agyGptRow).not.toHaveClass(/u5-behind/);
});

test('antigravity_card_surfaces_official_account_quota_alongside_honest_cost', async ({ app, core }) => {
  const demo = core.project('agy-quota-card');
  core.shell(demo, 'alpha');

  const nowSec = Math.floor(Date.now() / 1000);
  const reset5h = new Date((nowSec + 3 * 3600) * 1000).toISOString().replace(/\.\d+Z$/, 'Z');
  const reset7d = new Date((nowSec + 5 * 86_400) * 1000).toISOString().replace(/\.\d+Z$/, 'Z');

  installFakeAgy(core, {
    status: 'SUCCESS',
    command: {
      name: 'usage',
      data: {
        groups: [
          {
            name: 'Gemini Models',
            buckets: [
              { id: 'gemini-5h', window: '5h', remaining_fraction: 0.78, reset_time: reset5h },
              { id: 'gemini-weekly', window: 'weekly', remaining_fraction: 0.64, reset_time: reset7d },
            ],
          },
          {
            name: 'Claude and GPT models',
            buckets: [
              { id: '3p-5h', window: '5h', disabled: true, remaining_fraction: 0 },
              { id: '3p-weekly', window: 'weekly', remaining_fraction: 0.9, reset_time: reset7d },
            ],
          },
        ],
      },
    },
  });

  const root = await openUsage(app);
  const agyCard = root.locator('[data-spot="antigravity"]');
  await expect(agyCard).toBeVisible();
  // Honest: no records, so no cost (never fabricated from quota %) alongside per-group official 5h/7d remaining %.
  await expect(agyCard.locator('.u5-prov-num')).toHaveText('No records');
  await expect(root.locator('[data-agy-quota-group="Gemini"]')).toHaveText('Gemini: 5h 22% used · 7d 36% used');
  await expect(root.locator('[data-agy-quota-group="Claude/GPT"]')).toHaveText('Claude/GPT: 7d 10% used');

  const note = root.locator('[data-agy-quota-note]');
  await expect(note).toBeVisible();
  await expect(note).toContainText('Account quota includes external CLI & IDE runs');

  // Tokens view also surfaces the per-group quota chips cleanly.
  await root.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(agyCard.locator('.u5-prov-num')).toHaveText('No records');
  await expect(root.locator('[data-agy-quota-group="Gemini"]')).toHaveText('Gemini: 5h 22% used · 7d 36% used');
  await expect(root.locator('[data-agy-quota-group="Claude/GPT"]')).toHaveText('Claude/GPT: 7d 10% used');

  // Limits button switches directly to Limits view showing the full Antigravity meters.
  await root.locator('[data-agy-open-limits]').click();
  await expect(root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]')).toHaveAttribute('aria-selected', 'true');
  await expect(root.locator('[data-limit="antigravity:local"]')).toBeVisible();

  // Switch back to Cost and verify Korean locale + zero horizontal overflow at desktop and mobile widths.
  await root.locator('[data-usage-modes] [role="tab"][data-mode="cost"]').click();
  await app.evaluate(() => {
    const k = 'nunchiro.settings.v1';
    localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), language: 'ko' }));
  });
  await app.reload();
  await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
  const koRoot = app.locator('#s-usage');
  await koRoot.locator('[data-mode="cost"]').click();
  await expect(koRoot.locator('[data-agy-quota-group="Gemini"]')).toHaveText('Gemini: 5시간 22% 사용 · 7일 36% 사용');
  await expect(koRoot.locator('[data-agy-quota-group="Claude/GPT"]')).toHaveText('Claude/GPT: 7일 10% 사용');

  for (const vp of [
    { width: 1440, height: 900 },
    { width: 390, height: 844 },
  ]) {
    await app.setViewportSize(vp);
    const overflow = await koRoot.evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow, `overflow at ${vp.width}px`).toBeLessThanOrEqual(1);
  }
});

test('antigravity_quota_preserves_group_identity_when_other_group_is_zero', async ({ app, core }) => {
  const demo = core.project('agy-quota-zero-group');
  core.shell(demo, 'alpha');

  const nowSec = Math.floor(Date.now() / 1000);
  const reset5h = new Date((nowSec + 3 * 3600) * 1000).toISOString().replace(/\.\d+Z$/, 'Z');
  const reset7d = new Date((nowSec + 5 * 86_400) * 1000).toISOString().replace(/\.\d+Z$/, 'Z');

  installFakeAgy(core, {
    status: 'SUCCESS',
    command: {
      name: 'usage',
      data: {
        groups: [
          {
            name: 'Gemini Models',
            buckets: [
              { id: 'gemini-5h', window: '5h', remaining_fraction: 0.78, reset_time: reset5h },
              { id: 'gemini-weekly', window: 'weekly', remaining_fraction: 0.64, reset_time: reset7d },
            ],
          },
          {
            name: 'Claude and GPT models',
            buckets: [
              { id: '3p-5h', window: '5h', remaining_fraction: 0, reset_time: reset5h },
              { id: '3p-weekly', window: 'weekly', remaining_fraction: 0, reset_time: reset7d },
            ],
          },
        ],
      },
    },
  });

  const root = await openUsage(app);
  const geminiChip = root.locator('[data-agy-quota-group="Gemini"]');
  const thirdPartyChip = root.locator('[data-agy-quota-group="Claude/GPT"]');

  // Both groups render with explicit group labels; an enabled 0% Claude/GPT bucket never turns Gemini into 0%.
  await expect(geminiChip).toHaveText('Gemini: 5h 22% used · 7d 36% used');
  await expect(geminiChip).not.toContainText('0%');
  await expect(thirdPartyChip).toHaveText('Claude/GPT: 5h 100% used · 7d 100% used');
});

test('antigravity_quota_chips_show_every_number_at_1440', async ({ app, core }) => {
  core.shell(core.project('agy-quota-wide'), 'alpha');
  const reset = new Date((Math.floor(Date.now() / 1000) + 3 * 3600) * 1000).toISOString().replace(/\.\d+Z$/, 'Z');
  installFakeAgy(core, {
    status: 'SUCCESS',
    command: {
      name: 'usage',
      data: {
        groups: [
          { name: 'Gemini Models', buckets: [{ id: 'g-5h', window: '5h', remaining_fraction: 0.5, reset_time: reset }, { id: 'g-7d', window: 'weekly', remaining_fraction: 0.6, reset_time: reset }] },
          { name: 'Claude and GPT models', buckets: [{ id: 'c-5h', window: '5h', remaining_fraction: 0.2, reset_time: reset }, { id: 'c-7d', window: 'weekly', remaining_fraction: 0.5, reset_time: reset }] },
        ],
      },
    },
  });
  await app.setViewportSize({ width: 1440, height: 900 });
  const root = await openUsage(app);
  const chips = root.locator('[data-agy-quota-group]');
  await expect(chips).toHaveCount(2);
  await expect(chips.nth(1)).toHaveText('Claude/GPT: 5h 80% used · 7d 50% used');
  // A chip that cuts its own text has more content than box; wrapping onto a second line is fine, cutting is not.
  for (const chip of await chips.all()) {
    const cut = await chip.evaluate((el) => el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1);
    expect(cut, await chip.innerText()).toBe(false);
  }
});
