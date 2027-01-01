// The status bar's two-row usage block (chrome/UsageBlock.tsx, chrome/UsageBar.tsx): which two windows an account
// shows, the shared reset tail, Antigravity's grid and its collapsed chip, old records, and a narrow window. The core
// reads its own kept records (claude-limits.json, antigravity-limits.json); a fake `agy` answers a Refresh. The last
// test reads the same kept snapshot on the Usage page.
import type { Page } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
import path from 'node:path';
import { agyGroups } from '../src/chrome/usageWindows';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { agyKept, bucket, codexRecord, GEMINI, now, THIRD, told, used } from './usage-seed';

const HOUR = 3600;
const DAY = 86_400;
const OUT = path.join(REPO, '.scratch/shots/usage-bar');
const block = (app: Page) => app.locator('footer.status button.usg');
const pop = (app: Page) => app.getByRole('dialog', { name: 'Usage' });
const claude = (app: Page) => block(app).locator('[data-usage="claude"]');
const agy = (app: Page) => block(app).locator('[data-usage="antigravity"]');
const shot = (app: Page, name: string, project: string) => (fs.mkdirSync(OUT, { recursive: true }), app.screenshot({ path: path.join(OUT, `${name}-${project}.png`) }));

async function open(app: Page, core: Core) {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await expect(block(app)).toBeVisible();
}

test('usage_bar_claude_session_and_week: two rows, each with its own reset', async ({ app, core }) => {
  told(core, { session: used(30, 4 * HOUR), weekly: used(60, 6 * DAY) });
  await open(app, core);
  const rows = claude(app).locator('.usg-row');
  await expect(rows).toHaveText([/^5h\s*30%\s*4h$/, /^7d\s*60%\s*6d$/]);
  await expect(claude(app).locator('.usg-tail')).toHaveCount(0);
  await expect(claude(app).locator('.mini').first()).toHaveAttribute('data-kind', '5h');
  // Both rows fit inside the block, one over the other.
  const [a, b, outer] = [(await rows.nth(0).boundingBox())!, (await rows.nth(1).boundingBox())!, (await block(app).boundingBox())!];
  expect(a.y + a.height).toBeLessThanOrEqual(b.y);
  expect(a.y).toBeGreaterThanOrEqual(outer.y);
  expect(b.y + b.height).toBeLessThanOrEqual(outer.y + outer.height);
});

test('usage_bar_claude_model_window: week over Fable, one shared reset tail; the popover has every window', async ({ app, core }, info) => {
  told(core, { weekly: used(77, 18 * HOUR), extra: { seven_day_fable: used(42, 18 * HOUR) } });
  await open(app, core);
  const c = claude(app);
  await expect(c.locator('.usg-row')).toHaveText([/^7d\s*77%$/, /^Fbl\s*Fable \(7d\)\s*42%$/]);
  await expect(c.locator('.usg-tail')).toHaveText('18h');
  await expect(c.locator('.usg-left')).toHaveCount(0);
  await expect(c.locator('.mini').nth(1)).toHaveAttribute('data-kind', 'model');
  await shot(app, 'claude-model', info.project.name);
  await block(app).click();
  const row = pop(app).locator('[data-usage-row="claude:own"]');
  await expect(row.locator('.u-m')).toHaveText([/^7d\s*77%\s*18h [12]m$/, /^Fable \(7d\)\s*42%\s*18h [12]m$/]);
});

test('usage_bar_claude_all_windows: the model window takes the 5 h row, unless 5 h is near its limit and more used', async ({ app, core }) => {
  told(core, { session: used(30, 4 * HOUR), weekly: used(60, 6 * DAY), extra: { seven_day_sonnet: used(5, 6 * DAY), seven_day_opus: used(41, 6 * DAY) } });
  await open(app, core);
  await expect(claude(app).locator('.usg-row .usg-tag')).toHaveText(['7d', 'Ops']);
  await block(app).click();
  await expect(pop(app).locator('[data-usage-row="claude:own"] .u-m .l')).toHaveText(['5h', '7d', 'Opus (7d)', 'Sonnet (7d)']);
  told(core, { session: used(93, 4 * HOUR), weekly: used(60, 6 * DAY), extra: { seven_day_opus: used(41, 6 * DAY) } });
  await pop(app).getByRole('button', { name: 'Refresh usage' }).click();
  await expect(claude(app).locator('.usg-row .usg-tag')).toHaveText(['5h', '7d']);
  await expect(claude(app).locator('.usg-row').first().locator('.usg-pct')).toHaveAttribute('data-tone', 'warn');
});

test('usage_bar_claude_week_only: one row in the middle, no empty second bar', async ({ app, core }) => {
  told(core, { weekly: used(20, 2 * DAY) });
  await open(app, core);
  const c = claude(app);
  await expect(c.locator('.usg-row')).toHaveText([/^7d\s*20%\s*2d$/]);
  await expect(c.locator('.mini')).toHaveCount(1);
  const [row, outer] = [(await c.locator('.usg-row').boundingBox())!, (await block(app).boundingBox())!];
  expect(Math.abs(row.y + row.height / 2 - (outer.y + outer.height / 2))).toBeLessThanOrEqual(1);
});

test('usage_bar_agy_grid: two usable groups share the 5h and 7d rows; the popover names them in full', async ({ app, core }, info) => {
  agyKept(core, {
    [THIRD]: [bucket('5h', 45, 3 * HOUR), bucket('weekly', 86, 2 * DAY)],
    [GEMINI]: [bucket('5h', 3, 4 * HOUR), bucket('weekly', 78, 2 * DAY)],
  });
  await open(app, core);
  const lines = agy(app).locator('.usg-line');
  await expect(lines).toHaveCount(2);
  await expect(lines.nth(0).locator('.usg-cell')).toHaveText([/^G\s*Gemini Models\s*3%\s*4h$/, /^C\s*Claude and GPT models\s*45%\s*3h$/]);
  await expect(lines.nth(1).locator('.usg-cell')).toHaveText([/^G\s*Gemini Models\s*78%\s*2d$/, /^C\s*Claude and GPT models\s*86%\s*2d$/]);
  await expect(agy(app).locator('.usg-chip')).toHaveCount(0);
  await expect(agy(app).locator('.usg-sub')).toHaveCount(0);
  // The two rows line up, column by column.
  const [top, bottom] = [(await lines.nth(0).locator('.usg-cell').nth(1).boundingBox())!, (await lines.nth(1).locator('.usg-cell').nth(1).boundingBox())!];
  expect(Math.abs(top.x - bottom.x)).toBeLessThanOrEqual(0.5);
  await shot(app, 'agy-grid', info.project.name);
  await block(app).click();
  const row = pop(app).locator('[data-usage-row="antigravity"]');
  await expect(row.locator('.u-gname')).toHaveText([GEMINI, THIRD]);
  await expect(row.locator('[data-agy-group="Gemini Models"] .u-m')).toHaveText([/^5h\s*3%\s*4h [12]m$/, /^7d\s*78%\s*2d$/]);
  await expect(row.locator('.u-top .u-reset')).toHaveText(/^as of \d{1,2}:\d\d/);
  await shot(app, 'agy-grid-popover', info.project.name);
  // Compact: one row per group, its most used window.
  await pop(app).getByRole('radio', { name: 'Compact' }).check();
  await expect(agy(app).locator('.usg-row')).toHaveText([/^G\s*78%/, /^C\s*86%/]);
  await expect(row.locator('.u-m')).toHaveCount(0);
  await expect(row.locator('.u-gname b.v')).toHaveText(['78%', '86%']);
});

test('usage_bar_agy_collapsed: a used-up group with 5 h off is one chip beside the other group', async ({ app, core }, info) => {
  agyKept(core, {
    [GEMINI]: [bucket('5h', 3, 4 * HOUR), bucket('weekly', 78, 2 * DAY)],
    [THIRD]: [bucket('5h', 0, 3 * HOUR, true), bucket('weekly', 100, 2 * DAY)],
  });
  await open(app, core);
  const a = agy(app);
  await expect(a.locator('.usg-matrix')).toHaveCount(0);
  await expect(a.locator('.usg-sub')).toHaveText('Gem');
  await expect(a.locator('.usg-row')).toHaveText([/^5h\s*3%\s*4h$/, /^7d\s*78%\s*2d$/]);
  await expect(a.locator('.usg-chip')).toHaveText(/^C·G\s*Claude and GPT models\s*100%\s*2d$/);
  await shot(app, 'agy-collapsed', info.project.name);
  await block(app).click();
  const third = pop(app).locator(`[data-agy-group="${THIRD}"]`);
  await expect(third.locator('.u-m')).toHaveText([/^5h\s*—$/, /^7d\s*100%\s*2d$/]);
  expect((await new AxeBuilder({ page: app }).include('.usg-pop').analyze()).violations).toEqual([]);
});

test('usage_bar_agy_one_group: a group on its own keeps its two rows; a passed reset drops its number', async ({ app, core }) => {
  agyKept(core, {
    [GEMINI]: [bucket('5h', 3, 4 * HOUR), bucket('weekly', 100, 2 * DAY)],
    [THIRD]: [bucket('5h', 60, -HOUR), bucket('weekly', 90, -HOUR)],
  });
  await open(app, core);
  await expect(agy(app).locator('.usg-row')).toHaveText([/^5h\s*3%\s*4h$/, /^7d\s*100%\s*2d$/]);
  await expect(agy(app).locator('.usg-chip')).toHaveCount(0);
  await expect(agy(app).locator('.usg-sub')).toHaveCount(0);
});

for (const [trigger, age] of [['Refresh', 2 * HOUR], ['timer', 2 * HOUR], ['rv_clock_back', -HOUR], ['future timer', -HOUR]] as const) {
  test(`usage_bar_refresh_runs_agy: ${trigger} replaces the saved snapshot once`, async ({ app, core }) => {
    const calls = path.join(core.home, 'agy.calls');
    const reset = new Date(Date.now() + 3 * HOUR * 1000 + 120_000).toISOString().replace(/\.\d+Z$/, 'Z');
    const out = { status: 'SUCCESS', command: { name: 'usage', data: { groups: [{ name: GEMINI, buckets: [{ id: 'g5', window: '5h', remaining_fraction: 0.4, reset_time: reset }] }] } } };
    fs.writeFileSync(path.join(core.home, 'bin/agy'), `#!/bin/sh\ncase "$*" in *usage*) echo x >> '${calls}' ;; esac\necho '${JSON.stringify(out)}'\n`, { mode: 0o700 });
    agyKept(core, { [GEMINI]: [bucket('5h', 10, 4 * HOUR)] }, age);
    await app.clock.install();
    await open(app, core);
    await expect(agy(app).locator('.usg-pct')).toHaveText('10%');
    if (age > 0) await expect(agy(app)).toHaveAttribute('data-stale', 'true');
    expect(fs.existsSync(calls)).toBe(false);
    if (trigger === 'Refresh' || trigger === 'rv_clock_back') await app.locator('footer.status button.usg-ref').click();
    else await app.clock.fastForward('05:00');
    await expect(agy(app).locator('.usg-pct')).toHaveText('60%');
    await expect(agy(app)).not.toHaveAttribute('data-stale', /./);
    expect(fs.readFileSync(calls, 'utf8').trim().split('\n')).toHaveLength(1);
  });
}

test('usage_bar_failed_timer: the next tick reads the kept snapshot without asking agy again', async ({ app, core }) => {
  const calls = path.join(core.home, 'agy.calls');
  fs.writeFileSync(path.join(core.home, 'bin/agy'), `#!/bin/sh\ncase "$*" in *usage*) echo x >> '${calls}' ;; esac\nexit 1\n`, { mode: 0o700 });
  agyKept(core, { [GEMINI]: [bucket('5h', 10, 4 * HOUR)] }, 2 * HOUR);
  // Count requests as well as starts, since the core's cooldown can hide a second attempt.
  const reads: boolean[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const pending = new Map<number, boolean>();
    ws.onMessage((raw) => {
      const { id, request } = JSON.parse(String(raw));
      if (request?.op === 'account_usage' && request.limits) pending.set(id, !!request.refresh);
      server.send(raw);
    });
    server.onMessage((raw) => {
      if (typeof raw === 'string') {
        const { id } = JSON.parse(raw);
        if (pending.has(id)) reads.push(pending.get(id)!);
        pending.delete(id);
      }
      ws.send(raw);
    });
  });
  await app.clock.install();
  await open(app, core);
  await expect(agy(app).locator('.usg-pct')).toHaveText('10%');
  reads.length = 0;
  await app.clock.fastForward('05:00');
  await expect.poll(() => reads).toEqual([true]);
  await app.clock.fastForward('05:00');
  await expect.poll(() => reads).toEqual([true, false]);
  expect(fs.readFileSync(calls, 'utf8').trim().split('\n')).toHaveLength(1);
  await app.locator('footer.status button.usg-ref').click();
  await expect.poll(() => reads).toEqual([true, false, true]);
});

test('usage_bar_old_record: the bar dims and says no time; the popover says as of', async ({ app, core }, info) => {
  told(core, { session: used(30, 4 * HOUR), weekly: used(60, 6 * DAY) }, 40 * 60);
  agyKept(core, { [GEMINI]: [bucket('5h', 10, 4 * HOUR)] }, 40 * 60);
  await open(app, core);
  await expect(claude(app)).toHaveAttribute('data-stale', 'true');
  await expect(agy(app)).toHaveAttribute('data-stale', 'true');
  await expect(block(app)).not.toContainText('as of');
  expect(await claude(app).locator('.mini').first().evaluate((e) => Number(getComputedStyle(e).opacity))).toBeLessThan(1);
  await shot(app, 'stale', info.project.name);
  await block(app).click();
  await expect(pop(app).locator('[data-usage-row="claude:own"] .u-line')).toHaveText(/^as of \d{1,2}:\d\d/);
  await expect(pop(app).locator('[data-usage-row="antigravity"] .u-top .u-reset')).toHaveText(/^as of \d{1,2}:\d\d/);
});

test('usage_bar_unnamed_group: a group with no name still gets a letter', () => {
  const limits = { updated_at: 1, groups: [{ name: '', buckets: [{ id: 'a', window: '5h' as const, left_pct: 50 }] }] };
  expect(agyGroups((k) => k, limits, 0).map((g) => g.letter)).toEqual(['?']);
});

test('usage_bar_near_limit_5h: at 80 % the 5 h window is one of the two most used rows', async ({ app, core }) => {
  told(core, { session: used(85, 4 * HOUR), weekly: used(90, 6 * DAY), extra: { seven_day_fable: used(42, 6 * DAY) } });
  await open(app, core);
  await expect(claude(app).locator('.usg-row .usg-tag')).toHaveText(['5h', '7d']);
  told(core, { session: used(85, 4 * HOUR), weekly: used(60, 6 * DAY), extra: { seven_day_fable: used(92, 6 * DAY) } });
  await app.locator('footer.status button.usg-ref').click();
  await expect(claude(app).locator('.usg-row .usg-tag')).toHaveText(['5h', 'Fbl']);
});

test('usage_bar_close_resets: 59m and 1h within a minute of each other keep their own labels', async ({ app, core }) => {
  told(core, { session: { left_pct: 70, resets_at: now() + 3550 }, weekly: { left_pct: 40, resets_at: now() + 3605 } });
  await open(app, core);
  await expect(claude(app).locator('.usg-row')).toHaveText([/^5h\s*30%\s*59m$/, /^7d\s*60%\s*1h$/]);
  await expect(claude(app).locator('.usg-tail')).toHaveCount(0);
});

test('usage_bar_expired_window: a window whose reset passes leaves the bar and the popover at the next tick', async ({ app, core }) => {
  await app.clock.install();
  told(core, { session: { left_pct: 70, resets_at: now() + 90 }, weekly: used(60, 6 * DAY), extra: { seven_day_fable: { left_pct: 58, resets_at: now() + 90 } } });
  await open(app, core);
  await expect(claude(app).locator('.usg-row .usg-tag')).toHaveText(['7d', 'Fbl']);
  await app.clock.fastForward('02:00');
  await expect(claude(app).locator('.usg-row .usg-tag')).toHaveText(['7d']);
  await block(app).click();
  await expect(pop(app).locator('[data-usage-row="claude:own"] .u-m .l')).toHaveText(['7d']);
});

test('usage_bar_many_groups: the two most used groups on the bar, the rest counted, all in the popover', async ({ app, core }) => {
  agyKept(core, {
    [GEMINI]: [bucket('5h', 10, 4 * HOUR), bucket('weekly', 20, 2 * DAY)],
    [THIRD]: [bucket('5h', 15, 3 * HOUR), bucket('weekly', 30, 2 * DAY)],
    'Image Models': [bucket('5h', 0, 3 * HOUR, true), bucket('weekly', 100, 2 * DAY)],
    'Search Models': [bucket('5h', 40, 3 * HOUR), bucket('weekly', 90, 2 * DAY)],
  });
  await open(app, core);
  const a = agy(app);
  const more = a.locator('.usg-more');
  await expect(a.locator('.usg-row')).toHaveText([/^5h\s*40%/, /^7d\s*90%/]);
  await expect(a.locator('.usg-chip')).toHaveText([/^Ima\s*Image Models\s*100%/]);
  await expect(more.locator('[aria-hidden]')).toHaveText('+2');
  await expect(more).toHaveAttribute('data-tip', `${GEMINI}, ${THIRD}`);
  await block(app).click();
  await expect(pop(app).locator('[data-usage-row="antigravity"] .u-gname')).toHaveText([GEMINI, THIRD, 'Image Models', 'Search Models']);
  await pop(app).getByRole('radio', { name: 'Compact' }).check();
  await expect(a.locator('.usg-row')).toHaveText([/^I\s*100%/, /^S\s*90%/]);
  await expect(more.locator('[aria-hidden]')).toHaveText('+2');
});

test('usage_bar_nothing_used: 0 % draws no fill', async ({ app, core }) => {
  told(core, { weekly: used(0, 2 * DAY) });
  await open(app, core);
  await expect(claude(app).locator('.usg-pct')).toHaveText('0%');
  expect(await claude(app).locator('.mini b').evaluate((e) => (e as HTMLElement).style.width)).toBe('0%');
});

test('usage_bar_near_limit_no_week: the two most used of three windows, with no weekly one', async ({ app, core }) => {
  told(core, { session: used(85, 4 * HOUR), extra: { seven_day_fable: used(98, 6 * DAY), seven_day_opus: used(95, 6 * DAY) } });
  await open(app, core);
  await expect(claude(app).locator('.usg-row .usg-tag')).toHaveText(['Fbl', 'Ops']);
});

test('usage_bar_compact_off_groups: Compact counts every group it draws no row for', async ({ app, core }) => {
  const off = () => [bucket('5h', 0, 3 * HOUR, true), bucket('weekly', 0, 2 * DAY, true)];
  agyKept(core, { [GEMINI]: [bucket('5h', 10, 4 * HOUR)], 'Image Models': off(), 'Search Models': off() });
  await open(app, core);
  await block(app).click();
  await pop(app).getByRole('radio', { name: 'Compact' }).check();
  const more = agy(app).locator('.usg-more');
  await expect(agy(app).locator('.usg-row')).toHaveText([/^G\s*10%/]);
  await expect(more.locator('[aria-hidden]')).toHaveText('+2');
  await expect(more).toHaveAttribute('data-tip', 'Image Models, Search Models');
});

for (const scheme of ['light', 'dark'] as const) {
  test(`usage_bar_narrow_${scheme}: nothing is cut off in the smallest window, and it reads`, async ({ app, core }, info) => {
    await app.emulateMedia({ colorScheme: scheme });
    await app.setViewportSize({ width: 900, height: 560 }); // the app's smallest window (tauri min_inner_size)
    told(core, { session: used(100, 4 * HOUR), weekly: used(85, 6 * DAY), extra: { seven_day_fable: used(42, 6 * DAY) } });
    codexRecord(core, 13, 2);
    agyKept(core, {
      [GEMINI]: [bucket('5h', 100, 4 * HOUR), bucket('weekly', 78, 2 * DAY)],
      [THIRD]: [bucket('5h', 45, 3 * HOUR), bucket('weekly', 86, 2 * DAY)],
    });
    await open(app, core);
    await expect(agy(app).locator('.usg-cell')).toHaveCount(4);
    expect(await block(app).evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
    // Every row and chip lies inside the block, top and bottom.
    expect(
      await block(app).evaluate((e) => {
        const outer = e.getBoundingClientRect();
        return [...e.querySelectorAll('.usg-row, .usg-line, .usg-chip, .usg-rst, .usg-tail')].filter((x) => x.getBoundingClientRect().top < outer.top || x.getBoundingClientRect().bottom > outer.bottom).map((x) => x.className);
      }),
    ).toEqual([]);
    const last = (await agy(app).boundingBox())!;
    const refresh = (await app.locator('footer.status button.usg-ref').boundingBox())!;
    expect(last.x + last.width).toBeLessThanOrEqual(refresh.x);
    expect(refresh.x + refresh.width).toBeLessThanOrEqual(900);
    expect((await new AxeBuilder({ page: app }).include('footer.status').analyze()).violations).toEqual([]);
    await shot(app, `narrow-${scheme}`, info.project.name);
    await block(app).click();
    expect((await new AxeBuilder({ page: app }).include('.usg-pop').analyze()).violations).toEqual([]);
    await shot(app, `popover-${scheme}`, info.project.name);
  });
}

for (const reset of ['passed', 'missing']) {
  test(`usage_page_old_agy_snapshot: a day-old 5h number with reset ${reset} expires, the week keeps its date`, async ({ app, core }) => {
    const DAY_AGO = DAY + 60;
    const short = bucket('5h', 100, -20 * HOUR);
    agyKept(core, { [GEMINI]: [reset === 'passed' ? short : { ...short, resets_at: undefined }, bucket('weekly', 1, 6 * DAY)] }, DAY_AGO);
    await open(app, core);
    await expect(agy(app).locator('.usg-pct')).toHaveText(['1%']);
    await openSettings(app);
    await goPage(app, 'usage');
    const root = app.locator('#s-usage');
    await root.locator('[data-mode="cost"]').click(); // the page opens on Limits
    await expect(root.locator('[data-agy-quota-group="Gemini"]')).toHaveText('Gemini: 7d 1% used');
    await root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();
    const card = root.locator('[data-limit="antigravity:local"]');
    await expect(card.locator('[data-agy-bucket]')).toHaveCount(1);
    await expect(card.locator('[data-agy-bucket="weekly"]')).toBeVisible();
    await expect(card).toContainText('On pace');
    await expect(card).not.toContainText('Ahead of pace');
    await expect(card).not.toContainText('May run out');
    const day = await app.evaluate((s) => new Date(s * 1000).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }), now() - DAY_AGO);
    await expect(card.locator('[data-agy-updated]')).toContainText(day);
  });
}
