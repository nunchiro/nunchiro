// Owner 2026-11-16: the Settings modal is resized by hand; the size is kept; a double click restores full size.
// Like a macOS window it resizes from all 4 edges and 4 corners.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { closeModal, openLevels, openSettings } from './settings-modal';

const EDGES = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'];
const panelOf = (app: Page) => app.locator('.ovl-panel');
const handle = (app: Page, edge: string) => app.locator(`.ovl-rz[data-edge="${edge}"]`);
const rect = async (app: Page) => {
  const b = (await panelOf(app).boundingBox())!;
  return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) };
};
async function drag(app: Page, edge: string, dx: number, dy: number) {
  const b = (await handle(app, edge).boundingBox())!;
  const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
  await app.mouse.move(x, y);
  await app.mouse.down();
  await app.mouse.move(x + dx, y + dy, { steps: 4 });
  await app.mouse.up();
}
async function settings(app: Page, core: Core) {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
}

test('overlay_resize: the corner makes Settings smaller, the size survives a reopen, a double click restores it', async ({ app, core }) => {
  await settings(app, core);
  const panel = panelOf(app);
  const full = (await panel.boundingBox())!;
  // No mark is drawn in the corner; the pointer alone tells that it resizes.
  expect(await handle(app, 'se').evaluate((el) => getComputedStyle(el, '::after').content)).toBe('none');
  const grip = (await handle(app, 'se').boundingBox())!;
  await app.mouse.move(grip.x + 8, grip.y + 8);
  await app.mouse.down();
  await app.mouse.move(grip.x - 92, grip.y - 52, { steps: 4 });
  await app.mouse.up();
  const small = (await panel.boundingBox())!;
  expect(Math.round(full.width - small.width)).toBe(200); // centred: both edges move
  expect(Math.round(full.height - small.height)).toBe(120);
  expect(Math.round(small.x - full.x)).toBe(100);
  await app.keyboard.press('Escape');
  await expect(panel).toHaveCount(0);
  await openSettings(app);
  expect(Math.round((await panel.boundingBox())!.width)).toBe(Math.round(small.width));
  await handle(app, 'se').dblclick();
  expect(Math.round((await panel.boundingBox())!.width)).toBe(Math.round(full.width));
});

test('overlay_resize_every_edge_and_corner_follows_the_pointer_and_the_size_is_kept', async ({ app, core }) => {
  await settings(app, core);
  await expect(app.locator('.ovl-rz')).toHaveCount(8);
  const cursors = await Promise.all(EDGES.map((e) => handle(app, e).evaluate((el) => getComputedStyle(el).cursor)));
  expect(cursors).toEqual(['ns-resize', 'ns-resize', 'ew-resize', 'ew-resize', 'nesw-resize', 'nwse-resize', 'nwse-resize', 'nesw-resize']);
  // The panel stays centred: a side grows by twice the move. [edge, dx, dy, change of width, of height]
  const moves: [string, number, number, number, number][] = [
    ['w', 100, 0, -200, 0],
    ['n', 0, 60, 0, -120],
    ['e', -50, 0, -100, 0],
    ['s', 0, -30, 0, -60],
    ['nw', -20, -20, 40, 40],
    ['se', -20, -20, -40, -40],
    ['ne', 10, -10, 20, 20],
    ['sw', -10, 10, 20, 20],
  ];
  for (const [edge, dx, dy, dw, dh] of moves) {
    const before = await rect(app);
    await drag(app, edge, dx, dy);
    // The dragged side stays under the pointer, the opposite side mirrors it.
    await expect.poll(() => rect(app), { message: edge }).toEqual({ x: before.x - dw / 2, y: before.y - dh / 2, w: before.w + dw, h: before.h + dh });
  }
  const kept = await rect(app);
  await app.keyboard.press('Escape');
  await expect(panelOf(app)).toHaveCount(0);
  await openSettings(app);
  expect(await rect(app)).toEqual(kept);
});

test('overlay_resize_double_click_on_any_edge_or_corner_restores_full_size', async ({ app, core }) => {
  await settings(app, core);
  const full = await rect(app);
  for (const edge of EDGES) {
    await drag(app, 'se', -80, -60);
    await expect.poll(() => rect(app)).not.toEqual(full);
    await handle(app, edge).dblclick();
    await expect.poll(() => rect(app), { message: edge }).toEqual(full);
    expect(await app.evaluate(() => localStorage.getItem('nunchiro.overlay.size.settings'))).toBeNull();
  }
});

test('overlay_resize_stops_at_the_smallest_size_and_at_the_window', async ({ app, core }) => {
  await settings(app, core);
  const full = await rect(app);
  await drag(app, 'w', 1400, 0);
  await drag(app, 'n', 0, 800);
  await expect.poll(() => rect(app)).toMatchObject({ w: 640, h: 420 });
  await drag(app, 'se', 398, 250); // past the window on both sides of the centre
  await expect.poll(() => rect(app)).toEqual(full);
  // What is kept is what is shown: the way back has no dead zone.
  expect(await app.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.overlay.size.settings')!))).toEqual({ w: full.w, h: full.h });
});

/** Each point, 3 px inside each corner of the control, answers to the control itself. */
const uncovered = (app: Page, selector: string) =>
  app.locator(selector).evaluate((el) => {
    const r = el.getBoundingClientRect();
    return [[r.left + 3, r.top + 3], [r.right - 3, r.top + 3], [r.left + 3, r.bottom - 3], [r.right - 3, r.bottom - 3]].every(([x, y]) => el.contains(document.elementFromPoint(x, y)));
  });

test('overlay_resize_handles_leave_the_close_button_search_and_scrollbar_free', async ({ app, core }) => {
  await settings(app, core);
  expect(await uncovered(app, '.ovl-panel .sclose'), 'close').toBe(true);
  expect(await uncovered(app, '.ovl-panel .snavsearch input.search'), 'search').toBe(true);
  // A classic scrollbar sits in the last 15 px of the page: all but its outer 2 px stays with the page.
  const covered = await panelOf(app).evaluate((p) => {
    const r = p.getBoundingClientRect();
    return [3, 8, 14].filter((in_) => document.elementFromPoint(r.right - in_, r.top + r.height / 2)?.closest('.ovl-rz'));
  });
  expect(covered).toEqual([]);
});

test('overlay_resize_keeps_one_size_per_view', async ({ app, core }) => {
  await settings(app, core);
  const full = await rect(app);
  await drag(app, 'se', -100, -60);
  await expect.poll(() => rect(app)).toMatchObject({ w: full.w - 200, h: full.h - 120 });
  await openLevels(app); // Settings turns into the Bots view inside the same modal
  await expect.poll(() => rect(app)).toEqual(full);
  expect(await uncovered(app, '.ovl-panel .ovl-x'), 'close').toBe(true);
  await closeModal(app);
  await openSettings(app);
  await expect.poll(() => rect(app)).toMatchObject({ w: full.w - 200, h: full.h - 120 });
});

test('overlay_resize_a_drag_keeps_the_side_that_it_does_not_change', async ({ app, core }) => {
  await settings(app, core);
  const kept = () => app.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.overlay.size.settings') ?? 'null'));
  const full = await rect(app);
  await drag(app, 'e', -50, 0);
  await expect.poll(() => rect(app)).toMatchObject({ w: full.w - 100, h: full.h });
  expect(await kept()).toEqual({ w: full.w - 100 });
  await app.setViewportSize({ width: 600, height: 700 });
  const { h } = await rect(app);
  await drag(app, 's', 0, -10);
  expect(await kept()).toEqual({ w: full.w - 100, h: h - 20 });
  await drag(app, 'se', -5, -10);
  expect(await kept()).toEqual({ w: full.w - 100, h: h - 40 });
});
