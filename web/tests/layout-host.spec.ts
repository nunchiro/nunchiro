// Desktop layout unification: single side slot (Terminal, Browser, Preview), composer & answer strip inside the chat column,
// and max 3 workspace columns with Files opening a reusable center Preview tab.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { append, openChat, rec, test as chatTest } from './fixtures/chat/harness';
import { injectPending, item } from './agent-pane';
import { bar, icon, layoutFile, readLayout, sidebar, zone } from './d5b';

const agent = (core: Core, label: string) => core.agent(core.project('agents'), label, 'never-created');
const openTab = async (page: Page, id: string) => {
  await page.locator(`.tab[data-tab="${id}"]`).click();
  await expect(page.locator(`.chat[data-session="${id}"]`)).toBeVisible();
};
const pressedOn = (page: Page, side: 'left' | 'right') =>
  bar(page, side)
    .locator('button.ai[aria-pressed="true"]')
    .evaluateAll((els) => els.map((e) => e.id));

const fakeApp = (page: Page) =>
  page.addInitScript(() => {
    const w = window as unknown as {
      __calls: [string, Record<string, unknown>][];
      __emit: (event: string, payload: unknown) => void;
      __TAURI_INTERNALS__: unknown;
    };
    const cbs = new Map<number, (e: unknown) => void>();
    const subs: [string, number][] = [];
    let next = 1;
    w.__calls = [];
    w.__emit = (event, payload) => subs.filter(([e]) => e === event).forEach(([, h]) => cbs.get(h)?.({ event, id: 1, payload }));
    w.__TAURI_INTERNALS__ = {
      transformCallback: (cb: (e: unknown) => void) => (cbs.set(next, cb), next++),
      invoke: (cmd: string, args: Record<string, unknown>) => {
        if (cmd === 'browser_tabs') return Promise.resolve({ tabs: [{ tab: 1, url: 'http://127.0.0.1:5731/app', title: 'App' }], current: 1, agent: false });
        if (cmd === 'browser_nav') return Promise.resolve({ url: 'http://127.0.0.1:5731/app', title: 'App', back: false, forward: false, loading: false, progress: 1 });
        w.__calls.push([cmd, args]);
        if (cmd === 'plugin:event|listen') subs.push([args.event as string, args.handler as number]);
        if (cmd === 'browser_control') return Promise.resolve({ space: args.space, user: false, reason: null });
        if (cmd === 'browser_take') w.__emit('browser-control', { space: args.space, user: true, reason: null });
        if (cmd === 'browser_hand_back') w.__emit('browser-control', { space: args.space, user: false, reason: null });
        return Promise.resolve(null);
      },
      metadata: {},
    };
  });

test('composer_stays_in_chat_column_beside_any_split', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'sp-r', side: 'right', what: 'diff' }] })), a.id);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  // Default composer renders inside .sview (chat column), not as a separate full-width LayoutView row.
  await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
  await expect(zone(app, 'composer')).toHaveCount(0);
  const chat = (await app.locator(`.chat[data-session="${a.id}"]`).boundingBox())!;
  const split = (await app.locator('[data-split-id="sp-r"]').boundingBox())!;
  const comp = (await app.locator('.sview .composer:not([data-pinned])').boundingBox())!;
  expect(comp.x).toBeGreaterThanOrEqual(chat.x - 1);
  expect(comp.x + comp.width).toBeLessThanOrEqual(split.x + 1);
  // Left split as well: composer stays strictly inside the chat column.
  await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'sp-l', side: 'left', what: 'diff' }] })), a.id);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  const splitL = (await app.locator('[data-split-id="sp-l"]').boundingBox())!;
  const compL = (await app.locator('.sview .composer:not([data-pinned])').boundingBox())!;
  expect(compL.x).toBeGreaterThanOrEqual(splitL.x + splitL.width - 1);
});

test('composer_card_never_spans_under_a_split', async ({ app, core }) => {
  const a = agent(core, 'a');
  await app.setViewportSize({ width: 920, height: 800 });
  await openWindow(app, {}, core);
  // Narrow viewport with a right split: composer must stay inside .sview and never bleed under the split.
  await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'sp-r', side: 'right', what: 'diff' }] })), a.id);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  const splitR = (await app.locator('[data-split-id="sp-r"]').boundingBox())!;
  const cardR = (await app.locator('.composer:not([data-pinned]) .cbox').boundingBox())!;
  expect(cardR.x + cardR.width).toBeLessThanOrEqual(splitR.x + 1);
  // Bottom split: composer sits ABOVE the bottom split, never below it.
  await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'sp-d', side: 'down', what: 'diff' }] })), a.id);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  const splitD = (await app.locator('[data-split-id="sp-d"]').boundingBox())!;
  const cardD = (await app.locator('.composer:not([data-pinned]) .cbox').boundingBox())!;
  expect(cardD.y + cardD.height).toBeLessThanOrEqual(splitD.y + 1);
});

test('moved_or_pinned_composer_keeps_its_zone', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  await expect(zone(app, 'composer')).toHaveCount(0);
  // Pinned composer stays in its LayoutView zone.
  core.cli('layout', 'pin', a.id, '--zone', 'composer');
  await expect(zone(app, 'composer')).toHaveCount(1);
  await expect(app.locator('.sview .composer')).toHaveCount(0);
  // Unpin and move composer to top edge: moved composer keeps its zone.
  core.cli('layout', 'unpin', '--zone', 'composer');
  core.cli('layout', 'move', 'composer', 'edge', 'up');
  await expect(zone(app, 'composer')).toHaveCount(1);
  await expect(app.locator('.sview .composer')).toHaveCount(0);
});

test('saved_layout_loads_with_no_write', async ({ app, core }) => {
  const a = agent(core, 'a');
  const file = layoutFile(core);
  const seed = `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\n`;
  fs.writeFileSync(file, seed);
  const mtime = fs.statSync(file).mtimeMs;
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
  await app.waitForTimeout(300);
  expect(readLayout(core)).toBe(seed);
  expect(fs.statSync(file).mtimeMs).toBe(mtime);
});

test('one_bar_icon_lit_per_side', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  for (const name of ['Diff', 'Terminal', 'Browser', 'Decisions', 'Artifacts', 'Terminal']) {
    await icon(app, 'right', name).click();
    const rightPressed = await pressedOn(app, 'right');
    const leftPressed = await pressedOn(app, 'left');
    expect(rightPressed.length, `right pressed after ${name}`).toBeLessThanOrEqual(1);
    expect(leftPressed.length, `left pressed after ${name}`).toBeLessThanOrEqual(1);
    await expect(app.locator('.sview [data-side-pane]')).toHaveCount(0);
  }
});

test('terminal_icon_replaces_open_widget', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  await icon(app, 'right', 'Diff').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(icon(app, 'right', 'Diff')).toHaveAttribute('aria-pressed', 'true');
  await icon(app, 'right', 'Terminal').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'terminal');
  await expect(sidebar(app, 'right').locator('[data-side-pane]')).toBeVisible();
  await expect(icon(app, 'right', 'Terminal')).toHaveAttribute('aria-pressed', 'true');
  await expect(icon(app, 'right', 'Diff')).toHaveAttribute('aria-pressed', 'false');
  await expect(sidebar(app, 'right')).toHaveCount(1);
  // Clicking Diff replaces Terminal back.
  await icon(app, 'right', 'Diff').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(icon(app, 'right', 'Terminal')).toHaveAttribute('aria-pressed', 'false');
  await expect(app.locator('[data-side-pane]')).toHaveCount(0);
});

test('browser_icon_replaces_open_widget', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  await icon(app, 'right', 'Diff').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await icon(app, 'right', 'Browser').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'browser');
  await expect(sidebar(app, 'right').locator('.bview')).toBeVisible();
  await expect(icon(app, 'right', 'Browser')).toHaveAttribute('aria-pressed', 'true');
  await expect(icon(app, 'right', 'Diff')).toHaveAttribute('aria-pressed', 'false');
  await expect(sidebar(app, 'right')).toHaveCount(1);
});

test('browser_full_size_hand_back_on_bar_click', async ({ app, core }) => {
  await fakeApp(app);
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  await icon(app, 'right', 'Browser').click();
  const slot = sidebar(app, 'right');
  await expect(slot.getByLabel('Address')).toHaveValue('http://127.0.0.1:5731/app');
  const savedW = Math.round((await slot.boundingBox())!.width);
  await slot.getByRole('button', { name: 'Take over and open full size' }).click();
  await expect(slot.locator('[data-side-pane]')).toHaveAttribute('data-max', '');
  // Clicking Diff on the right bar automatically hands back and opens Diff in the slot.
  await icon(app, 'right', 'Diff').click();
  await expect.poll(async () => app.evaluate(() => (window as unknown as { __calls: [string, unknown][] }).__calls.filter((x) => x[0] === 'browser_hand_back').length)).toBeGreaterThanOrEqual(1);
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(app.locator('html')).not.toHaveAttribute('data-browser-full', '');
  // Returning to Browser restores its saved slot width (not stuck full-size).
  await icon(app, 'right', 'Browser').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'browser');
  await expect(sidebar(app, 'right').locator('[data-side-pane]')).not.toHaveAttribute('data-max', '');
  expect(Math.abs(Math.round((await sidebar(app, 'right').boundingBox())!.width) - savedW)).toBeLessThanOrEqual(2);
});

test('meta_j_toggles_terminal_in_the_slot', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  // Closed -> Meta+J opens Terminal in the right slot.
  await app.keyboard.press('Meta+KeyJ');
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'terminal');
  await expect(icon(app, 'right', 'Terminal')).toHaveAttribute('aria-pressed', 'true');
  // Open on Terminal -> Meta+J closes the slot.
  await app.keyboard.press('Meta+KeyJ');
  await expect(sidebar(app, 'right')).toHaveCount(0);
  await expect(icon(app, 'right', 'Terminal')).toHaveAttribute('aria-pressed', 'false');
  // Open on Diff -> Meta+J replaces Diff with Terminal in the slot.
  await icon(app, 'right', 'Diff').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await app.keyboard.press('Meta+KeyJ');
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'terminal');
  await expect(icon(app, 'right', 'Diff')).toHaveAttribute('aria-pressed', 'false');
  await expect(icon(app, 'right', 'Terminal')).toHaveAttribute('aria-pressed', 'true');
});

chatTest('preview_opens_in_the_slot', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  const md = '# Slot preview\n\nhello';
  fs.writeFileSync(path.join(s.cwd, 'note.md'), md);
  append(s.file, [
    rec.use('w1', 'Write', { file_path: path.join(s.cwd, 'note.md'), content: md }),
    rec.result('w1', `File created successfully at: ${path.join(s.cwd, 'note.md')}`, { toolUseResult: { type: 'create', filePath: path.join(s.cwd, 'note.md'), content: md, structuredPatch: [] } }),
  ]);
  await openChat(page, s.id);
  await icon(page, 'right', 'Diff').click();
  await expect(sidebar(page, 'right')).toHaveAttribute('data-widget', 'diff');
  // File-card Open opens Preview in the single right slot, replacing Diff.
  await page.locator(`.chat[data-session="${s.id}"] .chcard li.art`).getByRole('button', { name: 'Open' }).click();
  await expect(sidebar(page, 'right')).toHaveAttribute('data-widget', 'preview');
  await expect(sidebar(page, 'right').locator('.preview .pv-body h1')).toHaveText('Slot preview');
  await expect(icon(page, 'right', 'Diff')).toHaveAttribute('aria-pressed', 'false');
  await expect(bar(page, 'right').getByRole('button', { name: /^Preview/ })).toHaveCount(0);
  // Diff icon brings Diff back.
  await icon(page, 'right', 'Diff').click();
  await expect(sidebar(page, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(page.locator('.preview')).toHaveCount(0);
});

test('files_click_reuses_center_preview_tab_max_three_cols', async ({ app, core }) => {
  const a = agent(core, 'a');
  fs.writeFileSync(path.join(a.cwd, 'first.ts'), 'export const first = 1;\n');
  fs.writeFileSync(path.join(a.cwd, 'second.ts'), 'export const second = 2;\n');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  // Move Files onto the right bar (moving it opens Files in the right slot).
  await icon(app, 'left', 'Files').click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Move to the other bar' }).click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'files');
  await expect(app.locator('.frow[data-path="first.ts"]')).toBeVisible();
  // Click first.ts -> opens a single Preview tab in the center split while Files stays open in the right slot.
  await app.locator('.frow[data-path="first.ts"]').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'files');
  await expect(app.locator('[data-split-host] .split')).toHaveCount(1);
  await expect(app.locator('[data-split-host] .fview[data-file="first.ts"]')).toBeVisible();
  await expect(app.locator(`.chat[data-session="${a.id}"]`)).toBeVisible();
  // Click second.ts -> reuses the SAME center Preview tab (still 1 split, still 3 work columns).
  await app.locator('.frow[data-path="second.ts"]').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'files');
  await expect(app.locator('[data-split-host] .split')).toHaveCount(1);
  await expect(app.locator('[data-split-host] .fview[data-file="second.ts"]')).toBeVisible();
  await expect(app.locator('[data-split-host] .fview[data-file="first.ts"]')).toHaveCount(0);
  // Close the Preview tab -> split closes, Files stays open.
  await app.locator('[data-split-host] [data-close-preview-tab]').click();
  await expect(app.locator('[data-split-host] .split')).toHaveCount(0);
  // With an Agent terminal (PTY) split already open, clicking a file attaches as a reusable tab beside it (no 4th column).
  await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'pty-1', side: 'right', what: 'pty' }] })), a.id);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  if ((await sidebar(app, 'right').count()) === 0) await icon(app, 'right', 'Files').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'files');
  await expect(app.locator('[data-split-host] .split')).toHaveCount(1);
  await app.locator('.frow[data-path="first.ts"]').click();
  await expect(app.locator('[data-split-host] .split')).toHaveCount(1);
  await expect(app.locator('[data-split-id="pty-1"] [role="tab"]')).toHaveCount(2);
  await expect(app.locator('[data-split-id="pty-1"] .fview[data-file="first.ts"]')).toBeVisible();
  // Switching back to the Agent terminal tab shows the PTY; clicking second.ts reuses the file tab.
  await app.locator('[data-split-id="pty-1"] [role="tab"]').first().click();
  await expect(app.locator(`[data-split-id="pty-1"] .term[data-session="${a.id}"]`)).toBeVisible();
  await app.locator('.frow[data-path="second.ts"]').click();
  await expect(app.locator('[data-split-host] .split')).toHaveCount(1);
  await expect(app.locator('[data-split-id="pty-1"] [role="tab"]')).toHaveCount(2);
  await expect(app.locator('[data-split-id="pty-1"] .fview[data-file="second.ts"]')).toBeVisible();
});

test('automatic_open_never_replaces_an_open_widget', async ({ app, core }) => {
  const a = agent(core, 'a');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  // Open Diff in the right slot.
  await icon(app, 'right', 'Diff').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  // A blocked TUI arrives -> Diff MUST NOT be replaced; Terminal icon carries a calm badge.
  state.items[a.id] = [item(a.id, 'dialog', ['screen'])];
  state.push();
  await app.waitForTimeout(300);
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await expect(icon(app, 'right', 'Terminal').locator('.wdot')).toBeVisible();
  // Clear blocked item, close Diff, then trigger blocked TUI again -> slot auto-opens and auto-closes on clear.
  state.items[a.id] = [];
  state.push();
  await expect(icon(app, 'right', 'Terminal').locator('.wdot')).toHaveCount(0);
  await icon(app, 'right', 'Diff').click();
  await expect(sidebar(app, 'right')).toHaveCount(0);
  state.items[a.id] = [item(a.id, 'dialog', ['screen'])];
  state.push();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'terminal');
  state.items[a.id] = [];
  state.push();
  await expect(sidebar(app, 'right')).toHaveCount(0);
});

test('strip_under_composer_stays_in_chat_column', async ({ app, core }) => {
  const a = agent(core, 'a');
  const b = agent(core, 'b');
  // Seed waiting directly under the default composer (exact structure created by `layout add waiting`).
  fs.writeFileSync(
    layoutFile(core),
    `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\n\n[[root.children]]\nid = "waiting"\nwidgets = ["waiting"]\n`,
  );
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'sp-r', side: 'right', what: 'diff' }] })), a.id);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  // Inject a pending permission on session b so the answer strip renders a visible card under the composer.
  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run tests?', actionable: true }];
  state.push();
  await expect(zone(app, 'waiting')).toHaveCount(0);
  await expect(app.locator('.sview #waiting-strip .qcard')).toBeVisible();
  const split = (await app.locator('[data-split-id="sp-r"]').boundingBox())!;
  const comp = (await app.locator('.sview .composer:not([data-pinned])').boundingBox())!;
  const strip = (await app.locator('.sview #waiting-strip').boundingBox())!;
  expect(strip.y).toBeGreaterThanOrEqual(comp.y + comp.height - 2);
  expect(strip.x + strip.width).toBeLessThanOrEqual(split.x + 1);
});
