// Quick Look (Space on a file in Files): a floating preview that moves no column, steps with Up and Down, closes on Space or
// Esc, promotes on Enter, resizes from 8 edges and corners, has a Default / Large preset and a size lock, and keeps its size
// as a share of the window. Real core; the Files tree on the right bar, as files.spec.ts opens it.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { row, setup, view } from './fixtures/files/harness';
import { clampPx, MIN_H, MIN_W, parsePref, presetOf, sizePx } from '../src/files/quickLookSize';

const KEY = 'nunchiro.quicklook.size';
const ql = (page: Page) => page.getByRole('dialog', { name: /^Quick Look / });
const paths = (page: Page) => page.locator('.frow:not([data-dir])').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.path!));
const size = async (page: Page) => {
  const b = (await ql(page).boundingBox())!;
  return { w: Math.round(b.width), h: Math.round(b.height) };
};
/** Focus the first row, then walk down to `p` with the arrow keys: the tree's own roving focus. */
async function focusRow(page: Page, p: string) {
  const all = await page.locator('.frow').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.path!));
  await page.locator('.frow').first().focus();
  for (const next of all.slice(1, all.indexOf(p) + 1)) {
    await page.keyboard.press('ArrowDown');
    await expect(row(page, next)).toBeFocused();
  }
  await expect(row(page, p)).toBeFocused();
}
async function drag(page: Page, edge: string, dx: number, dy: number) {
  const b = (await page.locator(`.ql .qrz[data-edge="${edge}"]`).boundingBox())!;
  const x = b.x + b.width / 2;
  const y = b.y + b.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx / 2, y + dy / 2);
  await page.mouse.move(x + dx, y + dy);
  await page.mouse.up();
}
const near = (a: number, b: number) => expect(Math.abs(a - b)).toBeLessThanOrEqual(2);

test('quick_look_space_opens_over_the_tree_and_space_or_esc_closes_with_focus_back', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  const tabs = await app.locator('.tab').count();
  await app.keyboard.press('Space');
  const d = ql(app);
  await expect(d).toBeVisible();
  await expect(d).toHaveAttribute('aria-modal', 'true');
  await expect(d).toHaveAccessibleName('Quick Look hello.ts');
  await expect(d.locator('.cm-content')).toContainText('export function hello(name: string): string {');
  // It floats: no file tab opened, the tree did not move.
  expect(await app.locator('.tab').count()).toBe(tabs);
  await expect(view(app, 'hello.ts')).toHaveCount(1);
  await expect(d.locator('.fv-bar').getByRole('button', { name: 'Edit' })).toHaveCount(0);
  await app.keyboard.press('Space');
  await expect(d).toHaveCount(0);
  await expect(row(app, 'hello.ts')).toBeFocused();

  await app.keyboard.press('Space');
  await expect(d).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(d).toHaveCount(0);
  await expect(row(app, 'hello.ts')).toBeFocused();

  // A click in the card moves the focus into it; Esc there still closes and puts the focus back on the row.
  await app.keyboard.press('Space');
  await d.locator('.qb').click({ position: { x: 20, y: 20 } });
  await app.keyboard.press('Escape');
  await expect(d).toHaveCount(0);
  await expect(row(app, 'hello.ts')).toBeFocused();
});

test('quick_look_arrows_step_to_the_next_file_live_and_enter_promotes_to_the_tab', async ({ app, core }) => {
  await setup(app, core);
  const list = await paths(app);
  const i = list.indexOf('hello.ts');
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const d = ql(app);
  await expect(d).toHaveAttribute('data-path', 'hello.ts');
  await expect(d.getByText(`${i + 1} of ${list.length}`)).toBeVisible();
  await app.keyboard.press('ArrowDown');
  await expect(d).toHaveAttribute('data-path', list[i + 1]);
  await expect(row(app, list[i + 1])).toBeFocused();
  await app.keyboard.press('ArrowUp');
  await app.keyboard.press('ArrowUp');
  await expect(d).toHaveAttribute('data-path', list[i - 1]);
  // Enter: the card closes and the file opens in the tab, as a click on the row does.
  await app.keyboard.press('Enter');
  await expect(d).toHaveCount(0);
  await expect(view(app, list[i - 1])).toBeVisible();
});

test('quick_look_open_in_tab_button_promotes_and_close_button_closes', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const d = ql(app);
  await d.getByRole('button', { name: 'Close' }).click();
  await expect(d).toHaveCount(0);
  await expect(row(app, 'hello.ts')).toBeFocused();
  await app.keyboard.press('Space');
  await d.getByRole('button', { name: /Open in tab/ }).click();
  await expect(d).toHaveCount(0);
  await expect(view(app, 'hello.ts')).toBeVisible();
});

test('quick_look_never_opens_from_the_search_box_or_on_a_folder', async ({ app, core }) => {
  await setup(app, core, { extra: (dir) => (fs.mkdirSync(path.join(dir, 'adir')), fs.writeFileSync(path.join(dir, 'adir/in.txt'), 'inside\n')) });
  const search = app.getByRole('textbox', { name: 'Search files' });
  await search.click();
  await app.keyboard.type('a b');
  await expect(search).toHaveValue('a b');
  await expect(ql(app)).toHaveCount(0);
  await search.fill('');
  // Space on a folder still opens and closes it, never a card.
  await focusRow(app, 'adir');
  await app.keyboard.press('Space');
  await expect(row(app, 'adir/in.txt')).toBeVisible();
  await expect(ql(app)).toHaveCount(0);
  // Up and Down in Quick Look skip folders: from the first file Up stays on it.
  const first = (await paths(app))[0];
  await focusRow(app, first);
  await app.keyboard.press('Space');
  await expect(ql(app)).toHaveAttribute('data-path', first);
  await app.keyboard.press('ArrowUp');
  await expect(ql(app)).toHaveAttribute('data-path', first);
});

test('quick_look_unreadable_file_says_so_instead_of_a_blank_card', async ({ app, core }) => {
  const { dir } = await setup(app, core);
  await focusRow(app, 'hello.ts');
  fs.rmSync(path.join(dir, 'hello.ts'));
  await app.keyboard.press('Space');
  await expect(ql(app).getByRole('alert')).toContainText('hello.ts');
});

test('quick_look_resizes_from_all_8_edges_and_corners_within_the_limits', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  await expect(ql(app)).toBeVisible();
  await expect(app.locator('.ql .qrz')).toHaveCount(8);
  const start = await size(app);
  // The default is 0.56 x 0.68 of the 1440 x 900 window.
  near(start.w, 806);
  near(start.h, 612);
  // The card stays centred: a side grows by twice the move. [edge, dx, dy, expected change of width, of height]
  const moves: [string, number, number, number, number][] = [
    ['e', 30, 0, 60, 0],
    ['w', 30, 0, -60, 0],
    ['s', 0, 20, 0, 40],
    ['n', 0, 20, 0, -40],
    ['se', 20, 20, 40, 40],
    ['nw', 20, 20, -40, -40],
    ['ne', 20, 20, 40, -40],
    ['sw', 20, 20, -40, 40],
  ];
  for (const [edge, dx, dy, ew, eh] of moves) {
    const before = await size(app);
    await drag(app, edge, dx, dy);
    const after = await size(app);
    near(after.w - before.w, ew);
    near(after.h - before.h, eh);
  }
  // Limits: never under 480 x 360, never over 92% of the window.
  await drag(app, 'e', -2000, 0);
  await drag(app, 's', 0, -2000);
  expect(await size(app)).toEqual({ w: 480, h: 360 });
  await drag(app, 'e', 3000, 0);
  await drag(app, 's', 0, 3000);
  expect(await size(app)).toEqual({ w: Math.round(1440 * 0.92), h: Math.round(900 * 0.92) });
});

test('quick_look_preset_toggle_and_size_lock', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const d = ql(app);
  const presets = d.getByRole('group', { name: 'Preview size' });
  await expect(presets.getByRole('button', { name: 'Default' })).toHaveAttribute('aria-pressed', 'true');
  await presets.getByRole('button', { name: 'Large' }).click();
  await expect(presets.getByRole('button', { name: 'Large' })).toHaveAttribute('aria-pressed', 'true');
  near((await size(app)).w, 1181);
  near((await size(app)).h, 756);
  await presets.getByRole('button', { name: 'Default' }).click();
  near((await size(app)).w, 806);

  // Locked: no handle left to catch, the presets wait, and the drag that would have resized does nothing.
  const lock = d.getByRole('button', { name: 'Lock size' });
  await expect(lock).toHaveAttribute('aria-pressed', 'false');
  await lock.click();
  const unlock = d.getByRole('button', { name: 'Unlock size' });
  await expect(unlock).toHaveAttribute('aria-pressed', 'true');
  await expect(app.locator('.ql .qrz')).toHaveCount(0);
  await expect(presets.getByRole('button', { name: 'Large' })).toBeDisabled();
  const locked = await size(app);
  const b = (await d.boundingBox())!;
  await app.mouse.move(b.x + b.width - 2, b.y + b.height / 2);
  await app.mouse.down();
  await app.mouse.move(b.x + b.width + 80, b.y + b.height / 2);
  await app.mouse.up();
  expect(await size(app)).toEqual(locked);
  await unlock.click();
  await expect(app.locator('.ql .qrz')).toHaveCount(8);
  await expect(presets.getByRole('button', { name: 'Large' })).toBeEnabled();
});

test('quick_look_keeps_its_size_as_window_ratios_across_viewports_and_reloads', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  await drag(app, 'e', 50, 0);
  await drag(app, 's', 0, 30);
  const resized = await size(app);
  near(resized.w, 906);
  near(resized.h, 672);
  await app.getByRole('dialog').getByRole('button', { name: 'Lock size' }).click();
  const saved = JSON.parse((await app.evaluate((k) => localStorage.getItem(k), KEY))!);
  near(saved.w * 1000, (resized.w / 1440) * 1000);
  near(saved.h * 1000, (resized.h / 900) * 1000);
  expect(saved.locked).toBe(true);

  // A smaller window: the same shares, never under the floor.
  const sized = (page: Page, w: number, h: number) => expect.poll(async () => { const s = await size(page); return Math.max(Math.abs(s.w - w), Math.abs(s.h - h)); }).toBeLessThanOrEqual(2);
  await app.setViewportSize({ width: 1000, height: 700 });
  await sized(app, Math.max(480, saved.w * 1000), Math.max(360, saved.h * 700));
  // A very wide one: the share again, not the old pixels.
  await app.setViewportSize({ width: 2560, height: 1080 });
  await sized(app, Math.min(2560 * 0.92, saved.w * 2560), Math.min(1080 * 0.92, saved.h * 1080));
  await app.setViewportSize({ width: 1440, height: 900 });
  await sized(app, resized.w, resized.h);

  // Close and open again, then reload the window: the size and the lock stay.
  await app.keyboard.press('Escape');
  await expect(ql(app)).toHaveCount(0);
  await openWindow(app, {}, core); // a fresh load of the page: only localStorage carries over
  // The window remembers its open bars: the Files button would close the tree if it came back open.
  if (!(await app.getByRole('tree').isVisible())) await app.getByRole('button', { name: 'Files', exact: true }).click();
  await expect(row(app, 'hello.ts')).toBeVisible();
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  near((await size(app)).w, resized.w);
  near((await size(app)).h, resized.h);
  await expect(ql(app).getByRole('button', { name: 'Unlock size' })).toHaveAttribute('aria-pressed', 'true');
  await expect(app.locator('.ql .qrz')).toHaveCount(0);
});

test('quick_look_size_maths', () => {
  expect(sizePx({ w: 0.56, h: 0.68 }, 1440, 900)).toEqual({ w: 806, h: 612 });
  // Floor 480 x 360, cap 92%; on a window under 522 wide the cap wins over the floor.
  expect(sizePx({ w: 0.1, h: 0.1 }, 3440, 1440)).toEqual({ w: MIN_W, h: MIN_H });
  expect(sizePx({ w: 0.9, h: 0.9 }, 1000, 700)).toEqual({ w: 900, h: 630 });
  expect(clampPx(0.9, 500, MIN_W)).toBe(460);
  // Stored data that is damaged falls back to the default and never exceeds 92%.
  expect(parsePref(null)).toEqual({ w: 0.56, h: 0.68, locked: false });
  expect(parsePref({ w: 'x', h: -1, locked: 'yes' })).toEqual({ w: 0.56, h: 0.68, locked: false });
  expect(parsePref({ w: 3, h: 0.5, locked: true })).toEqual({ w: 0.92, h: 0.5, locked: true });
  expect(presetOf({ w: 0.82, h: 0.84, locked: false })).toBe('large');
  expect(presetOf({ w: 0.7, h: 0.84, locked: false })).toBeNull();
});
