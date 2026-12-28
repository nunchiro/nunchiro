// Quick Look (Space on a file in Files): a floating preview that moves no column, steps with Up and Down, closes on Space or
// Esc, promotes on Enter, resizes from 8 edges and corners, has a Default / Large preset and a size lock, and keeps its size
// as a share of the window. Real core; the Files tree on the right bar, as files.spec.ts opens it.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { openFile, row, setup, view } from './fixtures/files/harness';
import { clampPx, MIN_H, MIN_W, parsePref, presetOf, ratioOf, sizePx } from '../src/files/quickLookSize';

const KEY = 'nunchiro.quicklook.size';
const ql = (page: Page) => page.getByRole('dialog', { name: /^Quick Look / });
const paths = (page: Page) => page.locator('.frow:not([data-dir])').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.path!));
const size = async (page: Page) => {
  const b = (await ql(page).boundingBox())!;
  return { w: Math.round(b.width), h: Math.round(b.height) };
};
/** Focus the first row (Home), then walk down to `p` with the arrow keys: the tree's own roving focus. */
async function focusRow(page: Page, p: string) {
  const all = await page.locator('.frow').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.path!));
  await page.locator('.frow').first().focus();
  await page.keyboard.press('Home'); // the tree's active row is where the last key left it: start from the top again
  await expect(page.locator('.frow').first()).toBeFocused();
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

// Review R1 (UX-QUICKLOOK-01 fix 1).
test('quick_look_of_a_file_with_unsaved_edits_in_a_tab_keeps_the_tab_close_guard', async ({ app, core }) => {
  await setup(app, core);
  await openFile(app, 'hello.ts');
  const v = view(app, 'hello.ts');
  await v.getByRole('button', { name: 'Edit', exact: true }).click();
  await v.locator('.cm-content .cm-line').first().click();
  await app.keyboard.type('x');
  await expect(v.locator('[data-state="unsaved"]')).toBeVisible();
  // Look at the same file, step off it and close the card: the tab's own edits are still guarded.
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  await expect(ql(app)).toHaveAttribute('data-path', 'hello.ts');
  await app.keyboard.press('ArrowDown');
  await app.keyboard.press('Escape');
  await expect(ql(app)).toHaveCount(0);
  await app.locator('[aria-label="Close tab hello.ts"]').click({ force: true });
  await expect(app.getByText('Save or revert your edits first').first()).toBeVisible();
  await expect(v).toHaveCount(1);
});

test('quick_look_esc_closes_the_find_bar_first_and_closes_even_when_focus_is_nowhere', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const d = ql(app);
  await d.locator('.cm-content').click();
  await app.keyboard.press('ControlOrMeta+f');
  await expect(d.locator('.fv-find')).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(d.locator('.fv-find')).toHaveCount(0);
  await expect(d).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(d).toHaveCount(0);

  // WebKit gives a clicked button no focus: with the focus on nothing, Esc still closes.
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  await d.getByRole('button', { name: 'Large' }).click();
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await expect(app.locator('body')).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(d).toHaveCount(0);
});

test('quick_look_header_buttons_keep_the_focus_so_space_arrows_and_enter_still_work', async ({ app, core }) => {
  await setup(app, core);
  const list = await paths(app);
  const i = list.indexOf('hello.ts');
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const d = ql(app);
  await d.getByRole('button', { name: 'Large' }).click();
  await expect(row(app, 'hello.ts')).toBeFocused();
  await d.getByRole('button', { name: 'Lock size' }).click();
  await app.keyboard.press('ArrowDown');
  await expect(d).toHaveAttribute('data-path', list[i + 1]);
  await app.keyboard.press('Space');
  await expect(d).toHaveCount(0);
  await expect(row(app, list[i + 1])).toBeFocused();
});

test('quick_look_resize_release_writes_the_final_size_and_a_lost_button_ends_the_drag', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const b = (await app.locator('.ql .qrz[data-edge="e"]').boundingBox())!;
  const x = b.x + b.width / 2;
  const y = b.y + b.height / 2;
  // One move and the release in the same task, so no render comes between them: the saved share is the moved one, not the one before.
  await app.mouse.move(x, y);
  await app.mouse.down();
  await app.locator('.ql .qrz[data-edge="e"]').evaluate((el, [cx, cy]) => {
    const init = { bubbles: true, pointerId: 1, button: 0, clientX: cx, clientY: cy };
    el.dispatchEvent(new PointerEvent('pointermove', { ...init, buttons: 1 }));
    el.dispatchEvent(new PointerEvent('pointerup', { ...init, buttons: 0 }));
  }, [x + 50, y]);
  await app.mouse.up();
  const saved = JSON.parse((await app.evaluate((k) => localStorage.getItem(k), KEY))!);
  near(saved.w * 1440, 806 + 100);
  await expect.poll(async () => Math.abs((await size(app)).w - saved.w * 1440)).toBeLessThanOrEqual(2); // drawn, before the next drag reads the size

  // The button came up where the page saw nothing: a move without it ends the drag, and later moves do nothing.
  const e = (await app.locator('.ql .qrz[data-edge="e"]').boundingBox())!;
  const before = await size(app);
  await app.mouse.move(e.x + 2, e.y + 20);
  await app.mouse.down();
  await app.locator('.ql .qrz[data-edge="e"]').dispatchEvent('pointermove', { pointerId: 1, buttons: 0, clientX: e.x + 120, clientY: e.y + 20 });
  await app.mouse.move(e.x + 80, e.y + 20);
  expect(await size(app)).toEqual(before);
  await app.mouse.up();
});

test('quick_look_close_button_does_not_sit_under_the_corner_handle', async ({ app, core }) => {
  await setup(app, core);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const x = (await app.locator('.ql .qx').boundingBox())!;
  const c = (await app.locator('.ql .qrz[data-edge="ne"]').boundingBox())!;
  expect(c.x + c.width <= x.x || x.x + x.width <= c.x || c.y + c.height <= x.y || x.y + x.height <= c.y).toBe(true);
});

test('quick_look_ends_on_a_session_switch_and_keeps_its_file_when_the_tree_gains_files', async ({ app, core }) => {
  const { dir } = await setup(app, core);
  core.shell(dir, 'second'); // a second session in the same project: its tab is ⌘2
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const d = ql(app);
  await expect(d).toBeVisible();
  // A file that sorts before the one shown arrives while the focus is elsewhere (the tree reloads then): the card stays on its file.
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.mouse.move(2, 2);
  fs.writeFileSync(path.join(dir, '0-new.txt'), 'new\n');
  await expect(row(app, '0-new.txt')).toBeVisible({ timeout: 15_000 });
  await expect(d).toHaveAttribute('data-path', 'hello.ts');
  await expect(d).toContainText('hello.ts');
  // ⌘1..9 while the tree holds its session: the card does not stay up over the old one.
  await row(app, 'hello.ts').focus();
  await app.keyboard.press('Meta+Digit1');
  await app.keyboard.press('Meta+Digit2');
  await expect(d).toHaveCount(0);
});

test('quick_look_home_and_end_jump_to_files_and_left_right_are_ignored', async ({ app, core }) => {
  await setup(app, core, { extra: (dir) => (fs.mkdirSync(path.join(dir, 'adir')), fs.mkdirSync(path.join(dir, 'zdir')), fs.writeFileSync(path.join(dir, 'adir/in.txt'), 'a\n')) });
  const list = await paths(app);
  await focusRow(app, 'hello.ts');
  await app.keyboard.press('Space');
  const d = ql(app);
  await app.keyboard.press('ArrowLeft');
  await app.keyboard.press('ArrowRight');
  await expect(d).toHaveAttribute('data-path', 'hello.ts');
  await app.keyboard.press('End');
  await expect(d).toHaveAttribute('data-path', list[list.length - 1]);
  await app.keyboard.press('Home');
  await expect(d).toHaveAttribute('data-path', list[0]);
  await expect(row(app, list[0])).toBeFocused();
});

test('quick_look_arrow_steps_over_a_folder_between_two_files', async ({ app, core }) => {
  await setup(app, core, {
    extra: (dir) => {
      for (const n of ['adir', 'bdir']) (fs.mkdirSync(path.join(dir, n)), fs.writeFileSync(path.join(dir, n, 'f.txt'), `${n}\n`));
    },
  });
  await focusRow(app, 'adir');
  await app.keyboard.press('Space');
  await expect(row(app, 'adir/f.txt')).toBeVisible();
  await focusRow(app, 'bdir');
  await app.keyboard.press('Space');
  await expect(row(app, 'bdir/f.txt')).toBeVisible();
  // adir/f.txt, then the folder bdir, then bdir/f.txt.
  await focusRow(app, 'adir/f.txt');
  await app.keyboard.press('Space');
  const d = ql(app);
  await expect(d).toHaveAttribute('data-path', 'adir/f.txt');
  await app.keyboard.press('ArrowDown');
  await expect(d).toHaveAttribute('data-path', 'bdir/f.txt');
  await expect(row(app, 'bdir/f.txt')).toBeFocused();
  await app.keyboard.press('ArrowUp');
  await expect(d).toHaveAttribute('data-path', 'adir/f.txt');
});

test('quick_look_a_damaged_saved_size_falls_back_to_the_default', async ({ app, core }) => {
  await setup(app, core);
  for (const bad of ['{bad', '']) {
    await app.evaluate(([k, v]) => localStorage.setItem(k, v), [KEY, bad]);
    await focusRow(app, 'hello.ts');
    await app.keyboard.press('Space');
    const s = await size(app);
    near(s.w, 806);
    near(s.h, 612);
    await app.keyboard.press('Escape');
    await expect(ql(app)).toHaveCount(0);
  }
  expect(ratioOf(300, 0)).toBeGreaterThan(0);
  expect(Number.isFinite(ratioOf(300, 0))).toBe(true);
});

test('quick_look_handles_leave_the_edge_of_the_card_free: the scroll area of the text reaches the card edge', async ({ app, core }) => {
  await setup(app, core, { extra: (dir) => fs.writeFileSync(path.join(dir, 'long.md'), 'A line of text.\n\n'.repeat(300)) });
  await focusRow(app, 'long.md');
  await app.keyboard.press('Space');
  await expect(ql(app)).toHaveAttribute('data-path', 'long.md');
  await expect(ql(app)).toContainText('A line of text.');
  const covered = await ql(app).evaluate((d) => {
    const r = d.getBoundingClientRect();
    const at: [number, number][] = [];
    for (const inset of [1, 3, 5]) {
      for (let x = r.left + 14; x <= r.right - 14; x += 6) at.push([x, r.top + inset], [x, r.bottom - inset]);
      for (let y = r.top + 14; y <= r.bottom - 14; y += 6) at.push([r.left + inset, y], [r.right - inset, y]);
    }
    return at.filter(([x, y]) => !d.contains(document.elementFromPoint(x, y)) || document.elementFromPoint(x, y)!.closest('.qrz')).length;
  });
  expect(covered).toBe(0);
});

test('quick_look_cuts_a_long_name: at the smallest width nothing runs outside the card', async ({ app, core }) => {
  const name = 'W'.repeat(70) + '.md';
  await setup(app, core, { extra: (dir) => fs.writeFileSync(path.join(dir, name), 'text\n') });
  await focusRow(app, name);
  await app.keyboard.press('Space');
  await expect(ql(app)).toHaveAttribute('data-path', name);
  await expect(ql(app)).toContainText('text');
  await drag(app, 'e', -2000, 0);
  expect((await size(app)).w).toBe(480);
  const { left, right } = await ql(app).evaluate((d) => ({ left: d.getBoundingClientRect().left, right: d.getBoundingClientRect().right }));
  for (const b of await ql(app).getByRole('button').all()) {
    const r = (await b.boundingBox())!;
    expect(r.x).toBeGreaterThanOrEqual(left);
    expect(r.x + r.width).toBeLessThanOrEqual(right);
  }
  // Beside the card, past the reach of the handles, no point belongs to it.
  const outside = await ql(app).evaluate((d) => {
    const r = d.getBoundingClientRect();
    let n = 0;
    for (let y = r.top + 2; y < r.bottom; y += 4) if (d.contains(document.elementFromPoint(r.right + 14, y))) n++;
    return n;
  });
  expect(outside).toBe(0);
  const title = ql(app).locator('.qh b');
  await expect(title).toHaveCSS('text-overflow', 'ellipsis');
  expect(await title.evaluate((e) => e.scrollWidth > e.clientWidth)).toBe(true);
});
