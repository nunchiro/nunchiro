// The window under the tab strip's "+" takes the shared resize: it stays under the button, its free side and its lower side
// follow the pointer, the list gets the room, and a drag neither closes it nor starts anything.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { startOf } from './start-op';

const dlg = (app: Page) => app.getByRole('dialog', { name: 'New tab' });
const rect = async (app: Page) => {
  const b = (await dlg(app).boundingBox())!;
  return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) };
};
async function drag(app: Page, edge: string, dx: number, dy: number) {
  const b = (await app.locator(`.rzf:has(> .newtab) > .ovl-rz[data-edge="${edge}"]`).boundingBox({ timeout: 3000 }))!;
  const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
  await app.mouse.move(x, y);
  await app.mouse.down();
  await app.mouse.move(x + dx, y + dy, { steps: 4 });
  await app.mouse.up();
}
const open = async (app: Page) => {
  await app.locator('.tadd').click();
  await expect(dlg(app)).toBeVisible();
  await expect(dlg(app).getByRole('combobox', { name: 'Search tabs' })).toBeFocused();
};
/** The end of the list can be read: its last row is on screen and in the window. */
const lastRow = (app: Page) =>
  dlg(app).locator('.nt-list').evaluate((l) => {
    l.scrollTop = l.scrollHeight;
    const r = l.lastElementChild!.getBoundingClientRect();
    const seen = l.contains(document.elementFromPoint(r.left + 20, r.bottom - 4));
    l.scrollTop = 0;
    return seen;
  });

test('window_resize_new_tab: at the right edge it opens as before, and a drag moves only the left and the lower side', async ({ app, core }) => {
  core.shell(core.project('demo'), 'plain');
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 1440, height: 900 });
  await open(app);
  const plus = (await app.locator('.tadd').boundingBox())!;
  const first = await rect(app);
  expect(plus.x).toBeGreaterThan(1072);
  expect(first).toMatchObject({ x: 1072, y: Math.round(plus.y + plus.height + 4), w: 360 });
  await expect(app.locator('.rzf:has(> .newtab) > .ovl-rz')).toHaveCount(3);
  await drag(app, 'w', -120, 0);
  await expect.poll(() => rect(app)).toEqual({ ...first, x: first.x - 120, w: 480 });
  await expect(dlg(app).getByRole('combobox', { name: 'Search tabs' })).toBeFocused();
  // Lower: the list scrolls, the search stays.
  await drag(app, 'sw', 900, -900);
  await expect.poll(() => rect(app)).toEqual({ x: first.x + 40, y: first.y, w: 320, h: 220 });
  await expect(dlg(app).getByRole('combobox', { name: 'Search tabs' })).toBeInViewport({ ratio: 1 });
  expect(await lastRow(app)).toBe(true);
  // Higher: the list has the room.
  await drag(app, 's', 0, 380);
  await expect.poll(() => rect(app)).toEqual({ x: first.x + 40, y: first.y, w: 320, h: 600 });
  expect(await dlg(app).evaluate((d) => d.getBoundingClientRect().bottom - d.querySelector('.nt-list')!.getBoundingClientRect().bottom)).toBeLessThan(2);
  // Kept at the next opening, until a double click on an edge.
  await app.keyboard.press('Escape');
  await expect(dlg(app)).toHaveCount(0);
  await open(app);
  await expect.poll(() => rect(app)).toEqual({ x: first.x + 40, y: first.y, w: 320, h: 600 });
  await app.locator('.rzf:has(> .newtab) > .ovl-rz[data-edge="s"]').dblclick();
  await expect.poll(() => rect(app)).toEqual(first);
  // A press outside still closes it.
  await app.mouse.click(first.x - 400, 700);
  await expect(dlg(app)).toHaveCount(0);
});

test('window_resize_new_tab_free_button: under a button with room beside it, a drag moves only the right and the lower side', async ({ app, core }) => {
  core.shell(core.project('demo'), 'plain');
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 1440, height: 900 });
  await app.addStyleTag({ content: '.tadd { position: fixed !important; left: 500px; }' });
  await expect.poll(async () => (await app.locator('.tadd').boundingBox())?.x).toBe(500);
  await open(app);
  const first = await rect(app);
  expect(first).toMatchObject({ x: 500, w: 360 });
  await drag(app, 'e', 120, 0);
  await expect.poll(() => rect(app)).toEqual({ ...first, w: 480 });
  await drag(app, 'se', 2000, 0);
  await expect.poll(() => rect(app)).toEqual({ ...first, w: 932 });
});

test('window_resize_new_tab_small_window: a large kept size stays in the app window, and comes back', async ({ app, core }) => {
  core.shell(core.project('demo'), 'plain');
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 1440, height: 900 });
  await open(app);
  await drag(app, 'sw', -2000, 2000);
  const large = await rect(app);
  expect([large.x, large.x + large.w, large.y + large.h]).toEqual([8, 1432, 892]);
  await app.setViewportSize({ width: 900, height: 560 });
  await expect.poll(async () => { const r = await rect(app); return [r.x, r.x + r.w, r.y + r.h]; }).toEqual([8, 892, 552]);
  expect(await lastRow(app)).toBe(true);
  await app.setViewportSize({ width: 1440, height: 900 });
  await expect.poll(() => rect(app)).toEqual(large);
});

test('window_resize_new_tab_message: in a small window the buttons of a long message can be reached', async ({ app, core }) => {
  core.shell(core.project('demo'), 'plain');
  const folder = '/' + Array.from({ length: 12 }, (_, i) => `a-folder-with-a-long-name-${i}`).join('/');
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      const r = typeof msg === 'string' ? JSON.parse(msg) : null;
      if (startOf(r?.request)) return ws.send(JSON.stringify({ id: r.id, response: { Err: `file_access: cannot read ${folder}: Operation not permitted (os error 1)` } }));
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 1440, height: 900 });
  await open(app);
  await drag(app, 'sw', 900, -900);
  await expect.poll(async () => (await rect(app)).h).toBe(220);
  await dlg(app).getByRole('option', { name: /^Claude/ }).click();
  for (const name of ['Open Settings', 'Open Full Disk Access']) {
    const b = dlg(app).getByRole('alert').getByRole('button', { name });
    const inWindow = () => b.evaluate((e) => { const [r, d] = [e.getBoundingClientRect(), e.closest('.newtab')!.getBoundingClientRect()]; return r.top >= d.top && r.bottom <= d.bottom; });
    await dlg(app).hover({ position: { x: 100, y: 150 } });
    await expect.poll(async () => { await app.mouse.wheel(0, 60); return inWindow(); }).toBe(true);
  }
});

test('window_resize_new_tab_selected_row: the selected row stays in view when the window gets lower', async ({ app, core }) => {
  core.shell(core.project('demo'), 'plain');
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 1440, height: 900 });
  await open(app);
  const seen = () => dlg(app).locator('[aria-selected="true"]').evaluate((e) => { const [r, l] = [e.getBoundingClientRect(), e.parentElement!.getBoundingClientRect()]; return r.top >= l.top - 1 && r.bottom <= l.bottom + 1; });
  await drag(app, 's', 0, 300);
  await app.keyboard.press('End');
  expect(await seen()).toBe(true);
  // By hand, then by the app window.
  await drag(app, 's', 0, -900);
  await expect.poll(async () => (await rect(app)).h).toBe(220);
  await expect.poll(seen).toBe(true);
  await app.locator('.rzf:has(> .newtab) > .ovl-rz[data-edge="s"]').dblclick();
  await app.keyboard.press('End');
  await app.setViewportSize({ width: 1440, height: 300 });
  await expect.poll(async () => { const r = await rect(app); return r.y + r.h; }).toBe(292);
  await expect.poll(seen).toBe(true);
});
