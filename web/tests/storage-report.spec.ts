// Settings > About > What uses the disk: a kind and its size first; a press on a kind opens its age and the state of its
// sessions. It deletes nothing. The first test measures a real core; the others answer `storage_report` here.
import type { Locator, Page } from '@playwright/test';
import { makeT, mergeAreas } from '../src/i18n';
import * as area from '../src/i18n/areas/storage-report';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

const MB = 1e6;
const part = (state: string, age: string, mb: number) => ({ state, age, bytes: mb * MB });
const kind = (name: string, parts: ReturnType<typeof part>[], complete = true) => ({ kind: name, bytes: parts.reduce((n, p) => n + p.bytes, 0), files: parts.length, complete, parts });
const FULL = {
  bytes: 15_960 * MB, files: 6, free_bytes: 19_000 * MB, complete: true, unreadable: 0,
  rows: [
    kind('logs', [part('unknown', 'day', 10), part('unknown', 'older', 350)]),
    kind('codex_sessions', [part('running', 'day', 600), part('closed', 'week', 5000), part('closed', 'older', 7000), part('unknown', 'older', 3000)]),
  ],
};
type Answer = object | string;
/** Answers each `storage_report` with the next of `answers` (a text is a refusal), each after `release` when `held`. */
async function answer(app: Page, answers: Answer[], held = false) {
  const waiting: (() => void)[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      const frame = typeof msg === 'string' ? JSON.parse(msg) : null;
      if (frame?.request?.op !== 'storage_report') return server.send(msg);
      const next = answers.shift()!;
      const go = () => ws.send(JSON.stringify({ id: frame.id, response: typeof next === 'string' ? { Err: next } : { Ok: { type: 'storage_report', report: next } } }));
      if (held) waiting.push(go);
      else go();
    });
    server.onMessage((msg) => ws.send(msg));
  });
  return () => waiting.shift()!();
}
async function openPage(app: Page) {
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'about');
  return app.locator('section[aria-labelledby="h-about-storage"]');
}
/** The cells that are shown: a narrow table hides the column of the sizes and shows each size under its state. */
const cells = (table: Locator) =>
  table.locator('tr').evaluateAll((rows) => rows.map((r) => [...r.children].filter((c) => getComputedStyle(c).display !== 'none').map((c) => (c as HTMLElement).innerText.trim().replace(/\s*\n\s*/g, ' | '))));

test('a real core is measured on request only, and the page has no button that deletes', async ({ app }) => {
  const asked: string[] = [];
  app.on('websocket', (ws) => ws.on('framesent', ({ payload }) => void (String(payload).includes('"storage_report"') && asked.push(String(payload)))));
  const box = await openPage(app);
  await expect(box.locator('.empty')).toHaveText('Press Measure to see what uses the disk.');
  expect(asked).toEqual([]);
  await box.getByRole('button', { name: 'Measure' }).click();
  await expect(box.locator('[data-row="storage"] .snm')).toHaveText(/^[\d.,]+ (kB|MB|GB) in the data folder · [\d.,]+ GB free on this disk$/);
  await expect(box.locator('.st-kind').first()).toBeVisible();
  expect(asked).toHaveLength(1);
  // Every button of the section: measure, and one for each kind.
  expect(await box.getByRole('button').count()).toBe(1 + (await box.locator('.st-kind').count()));
});

test('a press or a key opens age and session state, and an open kind stays open after a new measure', async ({ app }) => {
  const release = await answer(app, [FULL, FULL], true);
  const box = await openPage(app);
  await box.getByRole('button', { name: 'Measure' }).click();
  await expect(box.locator('[data-row="storage"] .sds')).toHaveText('Measuring… It can take up to 10 seconds.');
  await expect(box.getByRole('button', { name: 'Measure' })).toBeDisabled();
  release();
  // First the kind and its total only, the largest first.
  const kinds = box.locator('.st-kind > button');
  await expect(kinds).toHaveText(['Codex sessions15.60 GB', 'Logs360 MB']);
  await expect(box.locator('table')).toHaveCount(0);
  const [codex, logs] = [kinds.nth(0), kinds.nth(1)];
  await expect(codex).toHaveAttribute('aria-expanded', 'false');
  await codex.focus();
  await app.keyboard.press('Enter');
  await expect(codex).toHaveAttribute('aria-expanded', 'true');
  expect(await cells(box.getByRole('table', { name: 'Codex sessions' }))).toEqual([
    ['Session state', 'Size', '< 1 day', '1–7 days', '7–30 days', 'Older'],
    ['Running', '600 MB', '600 MB', '0', '0', '0'],
    ['Closed', '12.00 GB', '0', '5.00 GB', '0', '7.00 GB'],
    ['Not known', '3.00 GB', '0', '0', '0', '3.00 GB'],
  ]);
  // A kind that belongs to no session has its ages only.
  await logs.click();
  expect(await cells(box.getByRole('table', { name: 'Logs' }))).toEqual([['< 1 day', '1–7 days', '7–30 days', 'Older'], ['10 MB', '0', '0', '350 MB']]);
  await logs.focus();
  await app.keyboard.press('Space');
  await expect(logs).toHaveAttribute('aria-expanded', 'false');
  await box.getByRole('button', { name: 'Measure again' }).click();
  await expect(codex).toHaveAttribute('aria-expanded', 'true'); // while it measures
  release();
  await expect(box.getByRole('button', { name: 'Measure again' })).toBeEnabled();
  await expect(codex).toHaveAttribute('aria-expanded', 'true');
  await expect(box.locator('table')).toHaveCount(1);
});

test('a result that is not complete says why, an empty one says so, and a refusal keeps the last result', async ({ app }) => {
  const cut = { ...FULL, bytes: 15 * MB, complete: false, stopped: 'time', unreadable: 2, rows: [kind('logs', [part('unknown', 'day', 10)], false), kind('backups', [part('unknown', 'day', 5)])] };
  await answer(app, [cut, 'the data folder cannot be read: Permission denied (os error 13)', { ...FULL, bytes: 0, files: 0, rows: [] }]);
  const box = await openPage(app);
  await box.getByRole('button', { name: 'Measure' }).click();
  await expect(box.locator('.st-cut')).toHaveText('Not complete. The time limit of 10 seconds ended the look. Files and folders that could not be read: 2. A size with + is larger than shown.');
  await expect(box.locator('.st-kind > button')).toHaveText(['Logs10 MB+', 'Backups5 MB']);
  const again = box.getByRole('button', { name: 'Measure again' });
  await again.click();
  await expect(box.getByRole('alert')).toContainText('Could not measure: Nunchiro cannot read its data folder.');
  await expect(box.locator('.st-kind')).toHaveCount(2);
  await again.click();
  await expect(box.locator('.empty')).toHaveText('Nothing is stored yet.');
  await expect(box.getByRole('alert')).toHaveCount(0);
});

test('two presses in one moment start one measure', async ({ app }) => {
  const left = [FULL, FULL, FULL]; // each request takes one
  const release = await answer(app, left, true);
  const box = await openPage(app);
  // Both before the page can show the button as disabled.
  const twice = (b: HTMLElement) => (b.click(), b.click());
  await box.getByRole('button', { name: 'Measure' }).evaluate(twice);
  await expect(box.getByRole('button', { name: 'Measure' })).toBeDisabled();
  release();
  const again = box.getByRole('button', { name: 'Measure again' });
  await expect(again).toBeEnabled();
  expect(left).toHaveLength(2);
  // The next press measures again.
  await again.click();
  await expect.poll(() => left.length).toBe(1);
  release();
  await expect(again).toBeEnabled();
});

for (const [stopped, unreadable, line] of [
  ['time', 0, 'Not measured: the time limit ended the look.'],
  ['entries', 0, 'Not measured: the limit of files and folders ended the look.'],
  [undefined, 1, 'Not measured: it could not be read.'],
  ['time', 1, 'Not measured: it could not be read, or a limit ended the look.'],
] as const)
  test(`a kind without a size opens with one line: ${line}`, async ({ app }) => {
    await answer(app, [{ ...FULL, bytes: 10 * MB, files: 1, complete: false, stopped, unreadable, rows: [kind('logs', [part('unknown', 'day', 10)]), kind('worktrees', [], false)] }]);
    const box = await openPage(app);
    await box.getByRole('button', { name: 'Measure' }).click();
    await box.getByRole('button', { name: 'Worktrees 0+' }).click();
    await expect(box.locator('.st-ages')).toHaveText(line);
    await expect(box.getByRole('table')).toHaveCount(0);
  });

test('at 640 px the open table stays inside the page', async ({ app }) => {
  await app.setViewportSize({ width: 640, height: 900 });
  await answer(app, [FULL]);
  const box = await openPage(app);
  await box.getByRole('button', { name: 'Measure' }).click();
  await box.getByRole('button', { name: 'Codex sessions' }).click();
  const table = box.getByRole('table');
  await expect(table).toBeVisible();
  expect((await cells(table)).slice(0, 3)).toEqual([
    ['Session state', '< 1 day', '1–7 days', '7–30 days', 'Older'],
    ['Running | 600 MB', '600 MB', '0', '0', '0'],
    ['Closed | 12.00 GB', '0', '5.00 GB', '0', '7.00 GB'],
  ]);
  await expect(table.locator('tbody th').first()).toHaveText('Running 600 MB'); // with a space, for a screen reader
  // Nothing to scroll to: each age stands in view.
  expect(await box.locator('.st-ages').evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
  expect(await app.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
});

test('every language has each text of the section', () => {
  const tables = mergeAreas({ en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} }, { area });
  for (const [lang, table] of Object.entries(tables)) expect(Object.keys(table).sort(), lang).toEqual(Object.keys(area.en).sort());
  expect(makeT<string>('ko', 'ko', tables as never)('storage.measure')).toBe('측정');
});
