// T-5 & T-6 (FINAL-SPEC §4.11, §7.5): Usage page layout geometry, semantic tables, empty state (U-14),
// stale-query / out-of-order guard (U-17), unpriced / partial cost (U-18), and responsive widths in en and ko.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, test } from './fixtures';
import { goPage } from './settings-nav';
import { record } from './usage-seed';

const H = 3_600_000;
const D = 24 * H;
const iso = (msAgo: number) => new Date(Date.now() - msAgo).toISOString().replace(/\.\d+Z$/, '.000Z');

function writeJsonl(file: string, lines: unknown[]) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, lines.map((l) => JSON.stringify(l)).join('\n') + '\n');
}

function claudeRec(msAgo: number, id: string, cwd: string, sid: string, model: string, u: [number, number, number, number]) {
  return {
    type: 'assistant',
    timestamp: iso(msAgo),
    cwd,
    sessionId: sid,
    message: {
      id,
      model,
      usage: {
        input_tokens: u[0],
        output_tokens: u[1],
        cache_creation_input_tokens: u[2],
        cache_read_input_tokens: u[3],
      },
    },
  };
}

function seedFull(core: Core, demo: string, liveSessionId: string) {
  // Seed Claude status-line limits via usage-seed.ts so both Claude and Codex render active limit bars.
  record(core, 60);
  const claudeFile = path.join(core.home, 'claude-home/projects/p/s1.jsonl');
  writeJsonl(claudeFile, [
    claudeRec(1 * H, 'm1', demo, liveSessionId, 'claude-opus-5-5', [1_200, 1_800, 500, 8_500]),
    claudeRec(2 * D + 2 * H, 'm2', demo, 'sess-claude-2', 'claude-sonnet-4-20250514', [2_000, 1_000, 200, 3_000]),
    claudeRec(10 * D, 'm3', '/elsewhere/long-workspace-folder-name', 'sess-claude-3', 'claude-opus-5-5', [1_000, 500, 0, 1_500]),
  ]);

  const day = new Date();
  const codexDir = path.join(
    core.home,
    'codex-home/sessions',
    String(day.getUTCFullYear()),
    String(day.getUTCMonth() + 1).padStart(2, '0'),
    String(day.getUTCDate()).padStart(2, '0'),
  );
  const resets = Math.floor(Date.now() / 1000) + 3 * 3600;
  writeJsonl(path.join(codexDir, 'r.jsonl'), [
    { timestamp: iso(1 * H), type: 'session_meta', payload: { id: 'cx-1', cwd: demo } },
    { timestamp: iso(1 * H), type: 'turn_context', payload: { model: 'gpt-5' } },
    {
      timestamp: iso(1 * H),
      type: 'event_msg',
      payload: {
        type: 'token_count',
        info: {
          total_token_usage: { total_tokens: 2_500 },
          last_token_usage: { input_tokens: 1_500, cached_input_tokens: 500, output_tokens: 500 },
        },
        rate_limits: {
          primary: { used_percent: 26, window_minutes: 300, resets_at: resets },
          secondary: { used_percent: 72, window_minutes: 10080, resets_at: resets + 2 * 86_400 },
        },
      },
    },
  ]);

  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  }
}

async function openUsage(app: Page, lang: 'en' | 'ko', size = { width: 1440, height: 900 }) {
  await app.setViewportSize(size);
  await app.addInitScript((l) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ language: l })), lang);
  await app.goto('/');
  await expect(app.locator('.tab[data-tab]').first()).toBeVisible();
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'usage');
  const root = app.locator('#s-usage');
  await expect(root).toBeVisible();
  return root;
}

for (const lang of ['en', 'ko'] as const) {
  test(`T-5 usage layout geometry, semantic tables, and zero clip (${lang})`, async ({ app, core }) => {
    const demo = core.project('demo-workspace');
    const started = core.cli('session', 'start', '--kind', 'claude', '--project', demo, '--label', 'live-session') as {
      session: { agent_session_id: string };
    };
    seedFull(core, demo, started.session.agent_session_id);

    const root = await openUsage(app, lang);
    await expect(root.locator('svg.u5-chart-svg')).toBeVisible();
    await expect(root.locator('table.u5-bt tbody tr')).toHaveCount(5);

    const m = await root.evaluate(() => {
      const rootEl = document.querySelector<HTMLElement>('#s-usage')!;
      const svg = rootEl.querySelector<SVGSVGElement>('svg.u5-chart-svg')!;
      const svgRect = svg.getBoundingClientRect();
      const fullText = rootEl.innerText;
      const slashDates = fullText.match(/\b\d{1,2}\/\d{1,2}\b/g) ?? [];
      return {
        scrollWidth: rootEl.scrollWidth,
        clientWidth: rootEl.clientWidth,
        svgW: svgRect.width,
        svgH: svgRect.height,
        slashDates,
      };
    });

    expect(m.scrollWidth).toBeLessThanOrEqual(m.clientWidth + 1);
    expect(m.svgW).toBeGreaterThan(200);
    expect(m.svgH).toBeGreaterThan(100);
    // Allow "2/30" active-days counter; no raw M/D dates in axis labels.
    expect(m.slashDates.filter((s) => !s.endsWith('/30'))).toEqual([]);

    // Check all 3 breakdown tabs (Model, Period, Project): no horizontal overflow in table scroll container.
    for (const dim of ['model', 'period', 'project'] as const) {
      await root.locator(`[data-dim="${dim}"]`).click();
      const panel = root.locator('.u5-table-scroll');
      await expect(panel).toBeVisible();
      const tabMetrics = await panel.evaluate((el) => ({
        scrollWidth: el.scrollWidth,
        clientWidth: el.clientWidth,
        rowCount: el.querySelectorAll('table.u5-bt tbody tr').length,
      }));
      expect(tabMetrics.rowCount, `dim ${dim} has rows`).toBeGreaterThan(0);
      expect(tabMetrics.scrollWidth, `dim ${dim} panel horizontal overflow`).toBeLessThanOrEqual(tabMetrics.clientWidth + 1);
    }

    // Limits tab renders Claude + Codex + Antigravity cards cleanly.
    await root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();
    await expect(root.locator('[data-limit="claude:own"]')).toBeVisible();
    await expect(root.locator('[data-limit="codex:own"]')).toBeVisible();
    await expect(root.locator('[data-limit="antigravity:local"]')).toBeVisible();
  });

  test(`T-6 usage responsive layout at 1100, 900, and 760px (${lang})`, async ({ app, core }) => {
    const demo = core.project('demo');
    const started = core.cli('session', 'start', '--kind', 'claude', '--project', demo, '--label', 'resp') as {
      session: { agent_session_id: string };
    };
    seedFull(core, demo, started.session.agent_session_id);

    const root = await openUsage(app, lang, { width: 1100, height: 900 });
    await expect(root.locator('svg.u5-chart-svg')).toBeVisible();

    for (const width of [1100, 900, 760]) {
      await app.setViewportSize({ width, height: 900 });
      await expect
        .poll(async () => root.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), {
          message: `horizontal overflow of #s-usage at panel width ${width} (${lang})`,
        })
        .toBe(true);

      const metrics = await root.evaluate(() => {
        const rootEl = document.querySelector<HTMLElement>('#s-usage')!;
        const rootWidth = rootEl.getBoundingClientRect().width;
        const hero = rootEl.querySelector<HTMLElement>('.u5-hero-top')!;
        const heroCols = getComputedStyle(hero).gridTemplateColumns.trim().split(/\s+/).length;
        return {
          rootWidth,
          scrollWidth: rootEl.scrollWidth,
          clientWidth: rootEl.clientWidth,
          heroCols,
        };
      });

      expect(metrics.scrollWidth).toBeLessThanOrEqual(metrics.clientWidth + 1);
      if (metrics.rootWidth < 600) {
        expect(metrics.heroCols, `.u5-hero-top single-column at ${width}px`).toBe(1);
      }
    }
  });
}

test('T-5 empty state (U-14) renders em-dash headline and explicit empty breakdown rows', async ({ app, core }) => {
  core.shell(core.project('empty-proj'), 'alpha');
  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  }
  const root = await openUsage(app, 'en');
  await expect(root.locator('.u5-headline-sub')).toContainText('No records in this range');
  await expect(root.locator('.u5-headline-val')).toHaveText('—');

  // Model and Project tabs each render one explicit full-span empty row.
  for (const dim of ['model', 'project'] as const) {
    await root.locator(`[data-dim="${dim}"]`).click();
    const emptyCell = root.locator('table.u5-bt tbody td.u5-empty');
    await expect(emptyCell).toHaveCount(1);
    await expect(emptyCell).toContainText('No records in this range');
    const colSpan = Number(await emptyCell.getAttribute('colspan'));
    const thCount = await root.locator('table.u5-bt thead th').count();
    expect(colSpan).toBe(thCount);
  }
});

test('T-5 U-17 stale-query cache miss clears previous totals and ignores slow out-of-order replies', async ({ app, core }) => {
  const demo = core.project('demo');
  core.shell(demo, 'alpha');
  const claudeFile = path.join(core.home, 'claude-home/projects/p/s1.jsonl');
  writeJsonl(claudeFile, [
    claudeRec(2 * H, 'm1', demo, 's-now', 'claude-opus-5-5', [1_000, 1_000, 0, 0]), // 2k inside 7d / 30d / 90d
    claudeRec(12 * D, 'm2', demo, 's-12d', 'claude-opus-5-5', [8_000, 2_000, 0, 0]), // +10k inside 30d / 90d (total 12k)
    claudeRec(60 * D, 'm3', demo, 's-60d', 'claude-opus-5-5', [40_000, 10_000, 0, 0]), // +50k inside 90d only (total 62k)
  ]);
  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  }

  let hold90 = true;
  let release90: (() => void) | null = null;
  let saw90Reply = false;

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const idFor90 = new Set<unknown>();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.request?.op === 'usage_detail' && frame?.request?.days === 90 && hold90) {
        idFor90.add(frame.id);
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame && idFor90.has(frame.id)) {
        idFor90.delete(frame.id);
        saw90Reply = true;
        release90 = () => ws.send(m);
        return;
      }
      ws.send(m);
    });
  });

  const root = await openUsage(app, 'en');
  await root.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(root.locator('.u5-headline-val')).toContainText('12k');
  await expect(root.locator('.u5-updated')).toContainText(/^Updated /);

  // Switch to uncached 90 days while its response is held: previous 12k totals & Updated must vanish immediately.
  await root.locator('[data-days="90"]').click();
  await expect(root.locator('.u5-headline-val')).toHaveText('—');
  await expect(root.locator('.u5-updated')).toHaveCount(0);

  // Wait until the core actually answered 90 days (still held in flight), then switch to 7 days.
  await expect.poll(() => saw90Reply).toBe(true);
  await root.locator('[data-days="7"]').click();
  await expect(root.locator('.u5-headline-val')).toContainText('2k');

  // Now release the stale 90-day reply (which carries 62k): active 7-day totals MUST NOT be overwritten.
  hold90 = false;
  release90!();
  await app.waitForTimeout(300);
  await expect(root.locator('.u5-headline-val')).toContainText('2k');
  await expect(root.locator('.u5-headline-val')).not.toContainText('62k');
});

test('T-5 U-18 unpriced usage renders em-dash and partial pricing renders >=$ with title (never $0)', async ({ app, core }) => {
  const unpricedProj = core.project('unpriced-only');
  const partialProj = core.project('partial-priced');
  core.shell(unpricedProj, 'alpha');
  core.shell(partialProj, 'beta');

  const claudeFile = path.join(core.home, 'claude-home/projects/p/u18.jsonl');
  writeJsonl(claudeFile, [
    claudeRec(1 * H, 'u1', unpricedProj, 'sess-unpriced', 'mystery-unpriced-model-v9', [10_000, 5_000, 0, 0]),
    claudeRec(1 * H, 'p1', partialProj, 'sess-partial-1', 'claude-sonnet-4-20250514', [1_000_000, 0, 0, 0]), // $3.00
    claudeRec(1 * H, 'p2', partialProj, 'sess-partial-2', 'mystery-unpriced-model-v9', [5_000, 5_000, 0, 0]),
  ]);
  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  }

  const root = await openUsage(app, 'en');
  // Cost tab hero mixes priced ($3.00) + unpriced tokens -> renders ≥$3.00 with missing-rates title.
  const headline = root.locator('.u5-headline-val');
  await expect(headline).toHaveText('≥$3.00');
  await expect(headline).toHaveAttribute('title', /.+/);

  // Project tab: unpriced-only -> "—" (never $0); partial-priced -> "≥$3.00" with title.
  await root.locator('[data-dim="project"]').click();
  const table = root.locator('table.u5-bt');
  const unpricedRow = table.getByRole('row', { name: /^unpriced-only/ });
  const unpricedCostCell = unpricedRow.locator('td').nth(1);
  await expect(unpricedCostCell).toHaveText('—');
  await expect(unpricedRow).not.toContainText('$0');

  const partialRow = table.getByRole('row', { name: /^partial-priced/ });
  const partialCostCell = partialRow.locator('td').nth(1);
  await expect(partialCostCell).toHaveText('≥$3.00');
  await expect(partialCostCell).toHaveAttribute('title', /.+/);

  // Model tab: mystery-unpriced-model-v9 -> "—" (never $0).
  await root.locator('[data-dim="model"]').click();
  const modelRow = table.getByRole('row', { name: /mystery-unpriced-model-v9/ });
  await expect(modelRow.locator('td').nth(1)).toHaveText('—');
  await expect(modelRow).not.toContainText('$0');
});
