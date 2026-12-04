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
    // Start a real Claude session before stubbing the agent binary so the Session tab renders an Open button.
    const started = core.cli('session', 'start', '--kind', 'claude', '--project', demo, '--label', 'live-session') as {
      session: { agent_session_id: string };
    };
    seedFull(core, demo, started.session.agent_session_id);

    const root = await openUsage(app, lang);
    // Wait for both Usage detail (Daily/Hours) and Limits (two accounts) to render.
    await expect(root.locator('.u4-cal tbody tr')).toHaveCount(6);
    await expect(root.locator('.u4-hours tbody tr')).toHaveCount(7);
    await expect(root.locator('.u4-lims .lim')).toHaveCount(2);

    const m = await root.evaluate(() => {
      const box = (el: Element) => el.getBoundingClientRect();
      const intersects = (a: DOMRect, b: DOMRect) =>
        a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;

      const dailyCard = document.querySelector<HTMLElement>('#s-usage .u4-daily')!;
      const hoursCard = document.querySelector<HTMLElement>('#s-usage .u4-hours-card')!;
      const cal = dailyCard.querySelector<HTMLElement>('table.u4-cal')!;
      const hours = hoursCard.querySelector<HTMLElement>('table.u4-hours')!;

      const dcCs = getComputedStyle(dailyCard);
      const dailyInnerRight = box(dailyCard).right - parseFloat(dcCs.paddingRight) - parseFloat(dcCs.borderRightWidth);
      const calRightDelta = Math.abs(box(cal).right - dailyInnerRight);

      // Row-head vertical alignment vs first cell in each row.
      const rowAlignErrors: string[] = [];
      for (const [name, table] of [
        ['cal', cal],
        ['hours', hours],
      ] as const) {
        for (const [idx, tr] of [...table.querySelectorAll('tbody tr')].entries()) {
          const th = tr.querySelector('th[scope="row"]');
          const td = tr.querySelector('td.cell');
          if (!th || !td) {
            rowAlignErrors.push(`${name}[${idx}]: missing th or td`);
            continue;
          }
          const r1 = box(th);
          const r2 = box(td);
          const delta = Math.abs(r1.top + r1.height / 2 - (r2.top + r2.height / 2));
          if (delta > 1) rowAlignErrors.push(`${name}[${idx}]: delta=${delta.toFixed(2)}`);
        }
      }

      // Header & row-head overflow + pairwise label intersection inside each table.
      const clippedLabels: string[] = [];
      const overlappedLabels: string[] = [];
      for (const [name, table] of [
        ['cal', cal],
        ['hours', hours],
      ] as const) {
        const heads = [...table.querySelectorAll<HTMLElement>('th[scope="col"], th[scope="row"]')];
        const rects: { label: string; r: DOMRect }[] = [];
        for (const h of heads) {
          if (h.scrollWidth > h.clientWidth) {
            clippedLabels.push(`${name}:${h.textContent?.trim()}(${h.scrollWidth}>${h.clientWidth})`);
          }
          rects.push({ label: h.textContent?.trim() ?? '', r: box(h) });
        }
        for (let i = 0; i < rects.length; i++) {
          for (let j = i + 1; j < rects.length; j++) {
            if (intersects(rects[i].r, rects[j].r)) {
              overlappedLabels.push(`${name}:${rects[i].label} vs ${rects[j].label}`);
            }
          }
        }
      }

      // Week row labels: 6 of 6 non-empty; no M/D date slashes anywhere in #s-usage.
      const weekLabels = [...cal.querySelectorAll('tbody th[scope="row"]')].map((e) => e.textContent?.trim() ?? '');
      const fullText = document.querySelector<HTMLElement>('#s-usage')!.innerText;
      const slashDates = fullText.match(/\d+\/\d+/g) ?? [];

      // Legend vs grid cell radius and < half short side.
      const calCell = cal.querySelector<HTMLElement>('td.cell')!;
      const legCell = dailyCard.querySelector<HTMLElement>('.hm-foot .steps .cell')!;
      const calR = parseFloat(getComputedStyle(calCell).borderTopLeftRadius);
      const legR = parseFloat(getComputedStyle(legCell).borderTopLeftRadius);
      const calShort = Math.min(box(calCell).width, box(calCell).height);
      const legShort = Math.min(box(legCell).width, box(legCell).height);

      // Empty space under last child of each of the 5 cards.
      const cardSelectors = ['.u4-summary', '.u4-mix', '.u4-lims', '.u4-daily', '.u4-hours-card'];
      const cardBottomGaps = cardSelectors.map((sel) => {
        const card = document.querySelector<HTMLElement>(`#s-usage ${sel}`)!;
        const last = card.lastElementChild as HTMLElement;
        const padBottom = parseFloat(getComputedStyle(card).paddingBottom);
        const gap = card.clientHeight - last.offsetTop - last.offsetHeight - padBottom;
        return { sel, gap: Number(gap.toFixed(2)) };
      });

      const heightDelta = Math.abs(box(dailyCard).height - box(hoursCard).height);

      // Semantic table structure + non-empty data cells.
      const calColCount = cal.querySelectorAll('th[scope="col"]').length;
      const calRowCount = cal.querySelectorAll('th[scope="row"]').length;
      const hoursColCount = hours.querySelectorAll('th[scope="col"]').length;
      const hoursRowCount = hours.querySelectorAll('th[scope="row"]').length;
      const emptyCalCells = [...cal.querySelectorAll('td.cell')].filter((c) => !c.textContent?.trim()).length;
      const emptyHoursCells = [...hours.querySelectorAll('td.cell')].filter((c) => !c.textContent?.trim()).length;

      // Limits hairline separator between accounts.
      const secondLimShadow = getComputedStyle(document.querySelectorAll<HTMLElement>('#s-usage .u4-lims .lim')[1]).boxShadow;

      return {
        calTag: cal.tagName,
        hoursTag: hours.tagName,
        calRightDelta,
        rowAlignErrors,
        clippedLabels,
        overlappedLabels,
        weekLabels,
        slashDates,
        calR,
        legR,
        calShort,
        legShort,
        cardBottomGaps,
        heightDelta,
        calColCount,
        calRowCount,
        hoursColCount,
        hoursRowCount,
        emptyCalCells,
        emptyHoursCells,
        secondLimShadow,
      };
    });

    expect(m.calTag).toBe('TABLE');
    expect(m.hoursTag).toBe('TABLE');
    expect(m.calRightDelta).toBeLessThanOrEqual(1);
    expect(m.rowAlignErrors).toEqual([]);
    expect(m.clippedLabels).toEqual([]);
    expect(m.overlappedLabels).toEqual([]);
    expect(m.weekLabels).toHaveLength(6);
    const dayFmt = lang === 'ko' ? /^\d{1,2}월 \d{1,2}일$/ : /^[A-Z][a-z]{2} \d{1,2}$/;
    expect(m.weekLabels.every((w) => dayFmt.test(w)), `week labels in ${lang}: ${m.weekLabels.join(', ')}`).toBe(true);
    expect(m.slashDates).toEqual([]);
    expect(m.legR).toBe(m.calR);
    expect(m.calR).toBeLessThan(m.calShort / 2);
    expect(m.legR).toBeLessThan(m.legShort / 2);
    for (const c of m.cardBottomGaps) {
      expect(Math.abs(c.gap), `empty bottom space in ${c.sel}`).toBeLessThanOrEqual(1);
    }
    expect(m.heightDelta).toBeLessThanOrEqual(2);
    expect(m.calColCount).toBe(7);
    expect(m.calRowCount).toBe(6);
    expect(m.hoursColCount).toBe(24);
    expect(m.hoursRowCount).toBe(7);
    expect(m.emptyCalCells).toBe(0);
    expect(m.emptyHoursCells).toBe(0);
    expect(m.secondLimShadow).not.toBe('none');

    // Check all 4 breakdown tabs: no horizontal overflow in .u4-panel, every tbody tr has box-shadow,
    // and on Session tab the Open button box sits completely inside .u4-panel.
    const tabs = root.locator('.u4-tabs [role="tab"]');
    await expect(tabs).toHaveCount(4);
    let sawOpenButton = false;
    for (let i = 0; i < 4; i++) {
      await tabs.nth(i).click();
      const panel = root.locator('.u4-panel');
      await expect(panel).toBeVisible();
      const tabMetrics = await panel.evaluate((el) => {
        const pRect = el.getBoundingClientRect();
        const rows = [...el.querySelectorAll<HTMLElement>('.u4-t tbody tr')];
        const missingShadow = rows.filter((tr) => getComputedStyle(tr).boxShadow === 'none').length;
        const openBtn = el.querySelector<HTMLElement>('.u4-t .u4-act button');
        let openInside: boolean | null = null;
        if (openBtn) {
          const b = openBtn.getBoundingClientRect();
          openInside =
            b.left >= pRect.left - 0.5 &&
            b.right <= pRect.right + 0.5 &&
            b.top >= pRect.top - 0.5 &&
            b.bottom <= pRect.bottom + 0.5;
        }
        return {
          scrollWidth: el.scrollWidth,
          clientWidth: el.clientWidth,
          rowCount: rows.length,
          missingShadow,
          openInside,
        };
      });
      expect(tabMetrics.scrollWidth, `tab ${i} panel horizontal overflow`).toBeLessThanOrEqual(tabMetrics.clientWidth);
      if (tabMetrics.rowCount > 0) {
        expect(tabMetrics.missingShadow, `tab ${i} tbody tr box-shadow`).toBe(0);
      }
      if (tabMetrics.openInside !== null) {
        sawOpenButton = true;
        expect(tabMetrics.openInside).toBe(true);
      }
    }
    expect(sawOpenButton).toBe(true);
  });

  test(`T-6 usage responsive layout at 1100, 900, and 760px (${lang})`, async ({ app, core }) => {
    const demo = core.project('demo');
    const started = core.cli('session', 'start', '--kind', 'claude', '--project', demo, '--label', 'resp') as {
      session: { agent_session_id: string };
    };
    seedFull(core, demo, started.session.agent_session_id);

    const root = await openUsage(app, lang, { width: 1100, height: 900 });
    await expect(root.locator('.u4-cal tbody tr')).toHaveCount(6);
    await expect(root.locator('.u4-hours tbody tr')).toHaveCount(7);

    for (const width of [1100, 900, 760]) {
      await app.setViewportSize({ width, height: 900 });
      await expect
        .poll(async () => root.evaluate((el) => el.scrollWidth <= el.clientWidth), {
          message: `horizontal overflow of #s-usage at panel width ${width} (${lang})`,
        })
        .toBe(true);

      const metrics = await root.evaluate(() => {
        const rootEl = document.querySelector<HTMLElement>('#s-usage')!;
        const rootWidth = rootEl.getBoundingClientRect().width;
        const badCells: string[] = [];
        for (const [name, sel] of [
          ['cal', '#s-usage .u4-cal td.cell'],
          ['hours', '#s-usage .u4-hours td.cell'],
        ] as const) {
          for (const [i, c] of [...document.querySelectorAll<HTMLElement>(sel)].entries()) {
            const r = c.getBoundingClientRect();
            const ratio = r.width / r.height;
            if (r.width < 10 || ratio < 0.5 || ratio > 2.0) {
              badCells.push(`${name}[${i}]: ${r.width.toFixed(1)}x${r.height.toFixed(1)} (ratio=${ratio.toFixed(2)})`);
            }
          }
        }
        const colsOf = (sel: string) => {
          const el = document.querySelector<HTMLElement>(sel)!;
          return getComputedStyle(el).gridTemplateColumns.trim().split(/\s+/).length;
        };
        return {
          rootWidth,
          scrollWidth: rootEl.scrollWidth,
          clientWidth: rootEl.clientWidth,
          badCells,
          r1Cols: colsOf('#s-usage .u4-r1'),
          r3Cols: colsOf('#s-usage .u4-r3'),
        };
      });

      expect(metrics.scrollWidth).toBeLessThanOrEqual(metrics.clientWidth);
      expect(metrics.badCells, `cell geometry at ${width}px (${lang})`).toEqual([]);
      if (metrics.rootWidth <= 700) {
        expect(metrics.r1Cols, `.u4-r1 single-column at ${width}px`).toBe(1);
        expect(metrics.r3Cols, `.u4-r3 single-column at ${width}px`).toBe(1);
      }
    }
  });
}

test('T-5 empty state (U-14) keeps 4 tiles with no .tiles > p and renders explicit empty breakdown rows', async ({ app, core }) => {
  core.shell(core.project('empty-proj'), 'alpha');
  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  }
  const root = await openUsage(app, 'en');
  const summary = root.getByRole('group', { name: 'Summary' });
  await expect(summary).toContainText('No records in this range');
  await expect(summary.locator('.tiles > .tile')).toHaveCount(4);
  await expect(summary.locator('.tiles > p')).toHaveCount(0);
  const vals = await summary.locator('.tiles .tile .v').allTextContents();
  expect(vals).toEqual(['—', '—', '—', '—']);

  // Model, Project, and Session tabs each render one explicit full-span empty row.
  for (const tabName of ['Project', 'Model', 'Session']) {
    await root.getByRole('tab', { name: tabName }).click();
    const emptyCell = root.locator('.u4-panel .u4-t tbody td.u4-empty');
    await expect(emptyCell).toHaveCount(1);
    await expect(emptyCell).toContainText('No records in this range');
    const colSpan = Number(await emptyCell.getAttribute('colspan'));
    const thCount = await root.locator('.u4-panel .u4-t thead th').count();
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
  const summary = root.getByRole('group', { name: 'Summary' });
  await expect(summary).toContainText('12k');
  await expect(root.locator('.u4-refresh')).toContainText(/^Updated /);

  // Switch to uncached 90 days while its response is held: previous 12k totals & Updated must vanish immediately.
  const range = root.getByRole('radiogroup', { name: 'Range' });
  await range.getByRole('radio', { name: '90 days' }).click();
  await expect(summary).not.toContainText('12k');
  await expect(summary.locator('.tiles .tile .v').first()).toHaveText('—');
  await expect(root.locator('.u4-refresh .dim')).toHaveCount(0);

  // Wait until the core actually answered 90 days (still held in flight), then switch to 7 days.
  await expect.poll(() => saw90Reply).toBe(true);
  await range.getByRole('radio', { name: '7 days' }).click();
  await expect(summary).toContainText('2k');

  // Now release the stale 90-day reply (which carries 62k): active 7-day totals MUST NOT be overwritten.
  hold90 = false;
  release90!();
  await app.waitForTimeout(300);
  await expect(summary).toContainText('2k');
  await expect(summary).not.toContainText('62k');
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
  const summary = root.getByRole('group', { name: 'Summary' });
  // Summary total mixes priced ($3.00) + unpriced tokens -> renders ≥$3.00 with missing-rates title.
  const summaryCost = summary.locator('.tiles .tile').nth(1).locator('.v');
  await expect(summaryCost).toHaveText('≥$3.00');
  await expect(summaryCost).toHaveAttribute('title', /.+/);

  // Project tab: unpriced-only -> "—" (never $0); partial-priced -> "≥$3.00" with title.
  const panel = root.getByRole('tabpanel');
  const unpricedRow = panel.getByRole('row', { name: /^unpriced-only/ });
  const unpricedCostCell = unpricedRow.locator('td').nth(3);
  await expect(unpricedCostCell).toHaveText('—');
  await expect(unpricedRow).not.toContainText('$0');

  const partialRow = panel.getByRole('row', { name: /^partial-priced/ });
  const partialCostCell = partialRow.locator('td').nth(3);
  await expect(partialCostCell).toHaveText('≥$3.00');
  await expect(partialCostCell).toHaveAttribute('title', /.+/);

  // Model tab: mystery-unpriced-model-v9 -> "—" (never $0).
  await root.getByRole('tab', { name: 'Model' }).click();
  const modelRow = panel.getByRole('row', { name: /mystery-unpriced-model-v9/ });
  await expect(modelRow.locator('td').nth(3)).toHaveText('—');
  await expect(modelRow).not.toContainText('$0');

  // Session tab: unpriced session -> "—" (never $0).
  await root.getByRole('tab', { name: 'Session' }).click();
  const sessRow = panel.locator('tbody tr', { hasText: 'unpriced-only' });
  await expect(sessRow.locator('td').nth(6)).toHaveText('—');
  await expect(sessRow).not.toContainText('$0');
});
