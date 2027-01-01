// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3): the Digest. The core builds the page
// (digest.rs, its unit tests); here the window: Home's Digest row opens the page with no bot; a kind moved to the Digest
// is a line there and no card in Decisions, until the user sets its group back to Card in Settings > General; a new
// schedule an agent proposes stays a card. The core's refusal of an agent's switch and the retry are core tests.
import { expect, openWindow, REPO, test } from './fixtures';
import { digestLine } from './digest-seed';
import { owner } from './leader-990';
import type { Page } from '@playwright/test';
import { closeSettings, openSettings } from './settings-modal';
import path from 'node:path';
import { once } from 'node:events';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import { makeT } from './i18n-tables';

const item = (id: string, text: string, own: object) => ({ id, session_id: 's', scope: 'owner', kind: 'owner', text, choices: [], sources: ['owner'], observed_at: Date.now() - 60_000, actionable: true, reconciled: false, hook_event_id: null, owner: own });

async function openActivity(app: Page) {
  await app.keyboard.press('Meta+KeyK');
  await app.locator('#palette-list [data-command="digest.open"]').click();
  await expect(app.locator('.board .road-panel[data-panel-kind="act"]')).toBeVisible();
}

test('digest_no_bot: Activity opens in the Board with no bot and shows what the core counts', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  // The page is the core's (no bot here); one line is the proxy's, as a schedule run would write it.
  await digestLine(app);
  await openWindow(app, {}, core);
  await expect(app.locator('[data-digest-tab]')).toHaveCount(0);
  await expect(app.locator('[data-digest-row]')).toHaveCount(0);
  await openActivity(app);
  await expect(app.locator('.road-panel-head b')).toHaveText('Activity');
  const page = app.locator('.dgv');
  await expect(page).toContainText('counted by Nunchiro');
  await expect(page.locator('.dg-fig', { hasText: 'went wrong' }).locator('b')).toHaveText('0');
  // The figures share one top line: a label that wraps grows downward and never lifts its own number.
  await expect(page.locator('.dg-figs')).toHaveCSS('align-items', 'flex-start');
  const tops = await page.locator('.dg-fig b').evaluateAll((bs) => bs.map((b) => Math.round(b.getBoundingClientRect().top)));
  expect(new Set(tops).size, `figure tops ${tops.join(',')}`).toBe(1);
  // Nothing on this page has an Undo, so the foot keeps its plain line.
  await expect(page.locator('.dg-foot')).toHaveText('Nothing here needs a press.');
  await expect(page.locator('.dg-h .dg-m')).toContainText('counted by Nunchiro');
  await expect(page.getByRole('radiogroup', { name: 'Since' }).getByRole('radio', { name: 'Since you left' })).toBeChecked();
  await expect(page.locator('.dg-line')).toContainText('Schedule ran: Release notes');
  // One line is "1 line", not "1 lines".
  await expect(page).toContainText(/\b1 line(?!s)/);
  await expect(page).not.toContainText('1 lines');
});

test('digest_suggestions_always_cards: a stored "digest" for suggestions still shows a card in Decisions and never in Activity; Settings has no Suggestions row while Merged and Reviews stay', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  // A stored "digest" from an earlier version loads without error, is ignored by the core, and never hides cards.
  expect(owner(core, { op: 'task', operation: 'digest-group', text: 'suggestions digest' }).Err).toBeUndefined();
  expect(owner(core, { op: 'task', operation: 'daily', text: '0' }).Ok.digest.modes.suggestions).toBe('card');
  const offer = item('i-bot', 'make the bot Notes: release notes came back 3 times', { type: 'bot', name: 'Notes', job: 'Write release notes.', why: 'release notes came back 3 times', from: 'Dalsu', place: alpha });
  const add = item('i-add', 'add a schedule: Lister · Every day 9:00 AM', { type: 'schedule', change: 'add', run: { kind: 'claude', project: alpha, label: 'Lister' }, when: { at: '09:00', daily: true }, place: alpha, line: 'Lister · Every day 9:00 AM' });
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const msg = JSON.parse(m);
      if (msg.event === 'snapshot') msg.owner_decisions = [...(msg.owner_decisions ?? []), offer, add];
      // Even if a legacy core sends modes.suggestions = 'digest' and a suggestion line, the card stays in Decisions and Activity does not duplicate it.
      if (msg.response?.Ok?.type === 'daily') {
        const d = msg.response.Ok.digest;
        d.modes.suggestions = 'digest';
        d.lines.push({ at: offer.observed_at, group: 'suggestions', text: offer.text, place: alpha, item: offer.id, kind: 'bot' });
      }
      ws.send(JSON.stringify(msg));
    });
    ws.onMessage((m) => server.send(m));
  });
  await openWindow(app, {}, core);
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw [data-schedule-card="add"]')).toBeVisible();
  await expect(app.locator('.dw [data-bot-offer="Notes"]')).toBeVisible();
  await openActivity(app);
  await expect(app.locator('.dgv .dg-line[data-group="suggestions"]')).toHaveCount(0);
  await expect(app.locator('.dgv .dg-line[data-kind="bot"]')).toHaveCount(0);
  await app.getByRole('button', { name: 'Close Board' }).click();
  await openSettings(app);
  await app.locator('.settings > nav button[data-page="alerts"]').click();
  const sec = app.locator('.settings section.dg-set');
  await expect(sec.getByRole('radiogroup', { name: 'Suggestions' })).toHaveCount(0);
  await expect(sec.locator('[data-setting="digest.suggestions"]')).toHaveCount(0);
  await sec.locator('details[data-digest-disclosure="always"] > summary').click();
  await expect(sec.locator('.dg-lock').first()).toHaveText('On · Settings › Permissions & Approvals');
  await sec.getByRole('radiogroup', { name: 'Merged' }).getByRole('radio', { name: 'Card' }).click();
  await expect.poll(() => owner(core, { op: 'task', operation: 'daily', text: '0' }).Ok.digest.modes.merged).toBe('card');
  await sec.getByRole('radiogroup', { name: 'Merged' }).getByRole('radio', { name: 'Digest' }).click();
  await expect.poll(() => owner(core, { op: 'task', operation: 'daily', text: '0' }).Ok.digest.modes.merged).toBe('digest');
  await sec.getByRole('radiogroup', { name: 'Reviews' }).getByRole('radio', { name: 'Card' }).click();
  await expect.poll(() => owner(core, { op: 'task', operation: 'daily', text: '0' }).Ok.digest.modes.reviews).toBe('card');
  await sec.getByRole('radiogroup', { name: 'Reviews' }).getByRole('radio', { name: 'Digest' }).click();
  await expect.poll(() => owner(core, { op: 'task', operation: 'daily', text: '0' }).Ok.digest.modes.reviews).toBe('digest');
  await closeSettings(app);
});

test('digest_line_actions: each moved kind keeps what its card said and did (fake data)', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  const at = Date.now() - 60_000;
  const lines = [
    { at, group: 'stalls', text: 'task t1 (Add tax) is stuck', detail: 'Builder · tax: Claude is not signed in', place: alpha, task: 't1', item: 'o-stall', kind: 'stall', wrong: true },
    { at, group: 'schedules', text: 'run the schedule again: Lister · Every day 9:00 PM', detail: 'Lister is no longer a teammate', place: alpha, item: 'o-run', kind: 'schedule', entry: 'e1', wrong: true },
    { at, group: 'notes', text: "Bom's MEMORY.md is over the 6 KB its brief quotes: let Bom tidy it?", item: 'o-tidy', kind: 'tidy' },
    { at, group: 'notes', text: 'overdue: Send Dana the invoice', item: 'o-loop', kind: 'loop_overdue' },
  ];
  const sent: { op?: string; [k: string]: unknown }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.response?.Ok?.type === 'daily') msg.response.Ok.digest.lines.push(...lines.filter((l) => !sent.some((r) => r.item === l.item || r.id === l.entry)));
      ws.send(msg ? JSON.stringify(msg) : m);
    });
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request;
      if (r?.op === 'answer' || r?.op === 'schedule_pause') return (sent.push(r), ws.send(JSON.stringify({ id: msg.id, response: { Ok: r.op === 'answer' ? { type: 'ack' } : { type: 'schedules', schedules: [] } } })));
      server.send(m);
    });
  });
  await openWindow(app, {}, core);
  await openActivity(app);
  const line = (kind: string) => app.locator(`.dgv .dg-line[data-kind="${kind}"]`);
  // What went wrong is red and only opens its task; the failed run keeps Pause and Keep it on, as its card did.
  await expect(line('stall')).toHaveAttribute('data-wrong', 'true');
  await expect(line('stall').locator('.dg-a')).toHaveText(['Open']);
  await expect(line('stall')).toContainText('Builder · tax: Claude is not signed in');
  await expect(line('schedule').locator('.dg-a')).toHaveText(['Run again', 'Pause schedule', 'Keep it on']);
  await expect(line('schedule')).toContainText('Lister is no longer a teammate');
  await expect(line('tidy').locator('.dg-a')).toHaveText(['Tidy', 'Not now']);
  await expect(line('loop_overdue').locator('.dg-a')).toHaveText(['Done, close it', 'Still open']);
  // Each press answers its item as the card's did; Pause switches the schedule off.
  await line('schedule').locator('[data-act="pause"]').click();
  await expect.poll(() => sent.find((r) => r.op === 'schedule_pause')).toMatchObject({ id: 'e1', paused: true });
  await line('loop_overdue').locator('[data-act="yes"]').click();
  await expect.poll(() => sent.find((r) => r.item === 'o-loop')).toMatchObject({ answer: { type: 'allow_once' } });
});

/** Answers the window's `daily` reads here while `set` says so; every other frame goes to the core. */
async function dailyWire(app: Page, edit: (digest: { lines: unknown[]; receipts: unknown[]; counts: { wrong: number } }) => void = () => {}) {
  let mode: 'pass' | 'hold' | 'fail' = 'pass';
  const held: (() => void)[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.response?.Ok?.type === 'daily') edit(msg.response.Ok.digest);
      ws.send(msg ? JSON.stringify(msg) : m);
    });
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.operation !== 'daily' || mode === 'pass') return server.send(m);
      if (mode === 'fail') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'the digest could not be read' } }));
      held.push(() => server.send(m));
    });
  });
  return (next: typeof mode) => {
    mode = next;
    if (next === 'pass') held.splice(0).forEach((send) => send());
  };
}

test('digest_first_load: a loading line while the first read is out, and Retry after it fails', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  const set = await dailyWire(app);
  set('fail');
  await openWindow(app, {}, core);
  await openActivity(app);
  const page = app.locator('.dgv');
  await expect(page.getByRole('alert')).toBeVisible();
  set('hold');
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByRole('status')).toHaveText('Loading…');
  await expect(page.getByRole('alert')).toHaveCount(0);
  set('pass');
  await expect(page.locator('.dg-h .dg-m')).toContainText('counted by Nunchiro');
});

test('digest_save_faults: an older loss stays visible until marked read', async ({ app, core, browserName }) => {
  core.shell(core.project('alpha'), 'a1');
  const at = Date.now() - 86_400_000;
  await dailyWire(app, (d) => {
    d.lines.push({ at, group: 'faults', wrong: true, text: 'Terminal history could not be saved (10)', fault: { place: 'history', count: 10 } });
    d.counts.wrong++;
  });
  await openWindow(app, {}, core);
  await openActivity(app);
  const line = app.locator('.dg-line[data-group="faults"]');
  await expect(line).toHaveCount(1);
  await expect(app.locator('.dg-fig', { hasText: 'went wrong' }).locator('b')).toHaveText('1');
  await expect(line.locator('.dg-t')).toContainText('Terminal history could not be saved (10)');
  await expect(line.locator('.dg-at')).toHaveText(new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false }));
  for (const width of [1440, 640]) {
    await app.setViewportSize({ width, height: 768 });
    await line.scrollIntoViewIfNeeded();
    await app.screenshot({ path: path.join(REPO, '.scratch/shots', `save-fault-${browserName}-${width}.png`) });
    expect(await line.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  }
  await app.locator('.dgv [data-act="mark-read"]').click();
  await expect(line).toHaveCount(0);
  await openWindow(app, {}, core);
  await openActivity(app);
  await expect(app.locator('.dg-fig', { hasText: 'went wrong' }).locator('b')).toHaveText('0');
  await expect(line).toHaveCount(0);
});

test('digest_crash: the interrupted test core shows one warning after restart', async ({ app, core }) => {
  const stopped = once(core.proc, 'exit');
  core.proc.kill('SIGKILL');
  await stopped;
  fs.rmSync(path.join(core.home, 'window.json'), { force: true });
  core.proc = spawn(path.join(REPO, 'target/debug/nunchiro'), ['serve'], { env: core.env, stdio: 'ignore' });
  await core.ready();
  await app.addInitScript((boot) => Object.assign(window.__NUNCHIRO__ ?? {}, boot), core.boot());
  await openWindow(app, {}, core);
  await openActivity(app);
  const warning = app.locator('.dg-line[data-group="faults"]');
  await expect(warning).toHaveCount(1);
  await expect(warning).toContainText('The core stopped unexpectedly (1)');
  await app.locator('.dgv [data-act="mark-read"]').click();
  await expect(warning).toHaveCount(0);
  await openWindow(app, {}, core);
  await openActivity(app);
  await expect(warning).toHaveCount(0);
});

test('digest_fault_words: every language names the place and gives the count', () => {
  for (const lang of ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt'] as const) {
    const t = makeT(lang, lang);
    for (const place of ['history', 'sessions', 'tasks', 'room', 'notes', 'schedules', 'team', 'settings', 'receipts', 'libraries', 'core', 'app', 'window'] as const) {
      const text = t(`digest.fault.${place}`, { n: 10 });
      expect(text, lang).toContain('10');
      expect(text, lang).not.toContain('digest.fault');
      if (lang !== 'en') expect(text, lang).not.toBe(makeT('en', 'en')(`digest.fault.${place}`, { n: 10 }));
    }
  }
});

test('digest_narrow_korean: in a narrow Activity panel a three-button receipt leaves the text its own column', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  await dailyWire(app, (d) => {
    d.receipts = [{ id: 'r1', at: Date.now() - 60_000, group: 'schedules', kind: 'schedule_failed', text: '일정을 다시 실행하지 못했습니다: 매일 아침 릴리스 노트 정리', detail: '담당 팀원을 찾을 수 없어 실행하지 않았습니다', place: alpha, task: 't1', entry: 'e1', wrong: true }];
  });
  await app.setViewportSize({ width: 640, height: 768 });
  await openWindow(app, {}, core);
  await app.evaluate(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ ...JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}'), language: 'ko' })));
  await app.reload();
  await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
  await openActivity(app);
  const line = app.locator('.dg-receipt');
  await expect(line.locator('.dg-a')).toHaveCount(3);
  const [page, text, acts] = await Promise.all(['.dgv', '.dg-receipt .dg-t', '.dg-receipt .dg-acts'].map(async (s) => (await app.locator(s).boundingBox())!));
  test.info().annotations.push({ type: 'widths', description: `page ${page.width} text ${text.width} acts ${acts.width}` });
  await app.screenshot({ path: test.info().outputPath('digest-1024-ko.png') });
  expect(acts.y, `text ${Math.round(text.width)}px of ${Math.round(page.width)}px`).toBeGreaterThanOrEqual(text.y + text.height - 1);
  expect(text.width).toBeGreaterThan(page.width * 0.7);
});
