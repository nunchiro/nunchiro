// Desktop layout unification: single side slot (Terminal, Browser, Preview), composer & answer strip inside the chat column,
// and max 3 workspace columns with Files opening a reusable center Preview tab.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { append, openChat, rec, test as chatTest } from './fixtures/chat/harness';
import { injectPending, item } from './agent-pane';
import { shot } from './side-chat';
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
        if (cmd === 'browser_tabs')
          return Promise.resolve({
            tabs: [
              { tab: 1, url: 'http://127.0.0.1:5731/app', title: 'App' },
              { tab: 2, url: 'http://127.0.0.1:5731/second', title: 'Second' },
            ],
            current: 1,
            agent: false,
          });
        if (cmd === 'browser_nav') {
          const url = args.tab === 2 ? 'http://127.0.0.1:5731/second' : 'http://127.0.0.1:5731/app';
          return Promise.resolve({ url, title: args.tab === 2 ? 'Second' : 'App', back: false, forward: false, loading: false, progress: 1 });
        }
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

test('resized_composer_stays_in_the_chat_column: a height from an older layout neither spans the split nor cuts the box', async ({ app, core }) => {
  const a = agent(core, 'a');
  await app.setViewportSize({ width: 1000, height: 780 });
  for (const tray of ['', '\n[[root.children]]\nid = "needs-you"\nwidgets = ["needs_you"]\nsize = 60\n']) {
    const seed = `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n${tray}\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\nsize = 88\n`;
    fs.writeFileSync(layoutFile(core), seed);
    await openWindow(app, {}, core);
    await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'sp-r', side: 'right', what: 'diff' }] })), a.id);
    await app.reload();
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    await openTab(app, a.id);
    await expect(app.locator('[data-split-id="sp-r"]')).toBeVisible();
    await shot(app, tray ? 'box-tray' : 'box');
    await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
    await expect(zone(app, 'composer')).toHaveCount(0);
    const split = (await app.locator('[data-split-id="sp-r"]').boundingBox())!;
    const card = (await app.locator('.composer:not([data-pinned]) .cbox').boundingBox())!;
    expect(card.x + card.width).toBeLessThanOrEqual(split.x + 1);
    const host = (await app.locator('.sview-composer').boundingBox())!;
    expect(card.y + card.height).toBeLessThanOrEqual(host.y + host.height + 1);
    const send = (await app.locator('.composer:not([data-pinned]) .send').boundingBox())!;
    expect(send.y + send.height).toBeLessThanOrEqual(780);
    expect(readLayout(core)).toBe(seed);
  }
});

for (const where of ['column', 'zone'] as const)
  test(`low_composer_${where}: a stored height below the controls is raised to what they need`, async ({ app, core }) => {
    const a = agent(core, 'a');
    await app.setViewportSize({ width: 1000, height: 780 });
    const zoneOf = (id: string, more = '') => `\n[[root.children]]\nid = "${id}"\nwidgets = ["${id}"]\n${more}`;
    // In a zone of its own the box stands above the chat, where the user moved it.
    if (where === 'zone') fs.writeFileSync(layoutFile(core), `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n${zoneOf('composer', 'size = 56\n')}${zoneOf('terminal')}`);
    await openWindow(app, {}, core);
    await app.evaluate(([id, low]) => {
      localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'sp-r', side: 'right', what: 'diff' }] }));
      if (low) localStorage.setItem('nunchiro.composer.height.v1', '56');
    }, [a.id, where === 'column' ? 'low' : ''] as const);
    await app.reload();
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    await openTab(app, a.id);
    const host = where === 'column' ? app.locator('.sview-composer') : zone(app, 'composer');
    await expect(host.locator('.cbox .send')).toBeVisible();
    await shot(app, `box-low-${where}`);
    const [h, c, text, send] = await Promise.all([host, host.locator('.cbox'), host.locator('.cbox textarea'), host.locator('.cbox .send')].map(async (l) => (await l.boundingBox())!));
    expect(c.y + c.height).toBeLessThanOrEqual(h.y + h.height + 1);
    expect(send.y + send.height).toBeLessThanOrEqual(c.y + c.height + 1);
    expect(send.y).toBeGreaterThanOrEqual(text.y + text.height - 1);
    expect(text.height).toBeGreaterThanOrEqual(38);
  });

test('low_composer_stacked: the height follows the tab that is shown, not the stored one', async ({ app, core }) => {
  const a = agent(core, 'a');
  await app.setViewportSize({ width: 1000, height: 780 });
  fs.writeFileSync(
    layoutFile(core),
    'version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "stack"\nwidgets = ["needs_you", "composer"]\nsize = 56\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n',
  );
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  const host = zone(app, 'stack');
  await host.locator('.ztabs').getByRole('tab', { name: 'Composer' }).click();
  await expect(host.locator('.cbox .send')).toBeVisible();
  const [h, c] = await Promise.all([host, host.locator('.cbox')].map(async (l) => (await l.boundingBox())!));
  expect(c.y + c.height).toBeLessThanOrEqual(h.y + h.height + 1);
});

test('low_composer_drag: the zone keeps the height of its controls while the divider is dragged', async ({ app, core }) => {
  const a = agent(core, 'a');
  await app.setViewportSize({ width: 1000, height: 780 });
  fs.writeFileSync(
    layoutFile(core),
    'version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "stack"\nwidgets = ["needs_you", "composer"]\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n',
  );
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  const host = zone(app, 'stack');
  await host.locator('.ztabs').getByRole('tab', { name: 'Composer' }).click();
  await expect(host.locator('.cbox .send')).toBeVisible();
  const before = (await host.boundingBox())!;
  const g = (await app.locator('.layout .gutter[data-split="column"]:not(.composer-gutter)').first().boundingBox())!;
  await app.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
  await app.mouse.down();
  await app.mouse.move(g.x + g.width / 2, before.y + 20, { steps: 6 });
  const [h, c] = await Promise.all([host, host.locator('.cbox')].map(async (l) => (await l.boundingBox())!));
  await app.mouse.up();
  expect(c.y + c.height).toBeLessThanOrEqual(h.y + h.height + 1);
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
  const b = agent(core, 'b');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  await icon(app, 'right', 'Browser').click();
  const slot = sidebar(app, 'right');
  await expect(slot.getByLabel('Address')).toHaveValue('http://127.0.0.1:5731/app');
  const savedW = Math.round((await slot.boundingBox())!.width);
  // Switch to a non-default agent space (b) and tab 2 before taking over full-size.
  await slot.locator('select.bspace').selectOption(b.id);
  await slot.getByRole('tab', { name: 'Second' }).click();
  await expect(slot.getByLabel('Address')).toHaveValue('http://127.0.0.1:5731/second');
  await slot.getByRole('button', { name: 'Take over and open full size' }).click();
  await expect(slot.locator('[data-side-pane]')).toHaveAttribute('data-max', '');
  // Clicking Diff on the right bar automatically hands back the exact taken { space, tab } and opens Diff in the slot.
  await icon(app, 'right', 'Diff').click();
  await expect
    .poll(async () => app.evaluate(() => (window as unknown as { __calls: [string, Record<string, unknown>][] }).__calls.filter((x) => x[0] === 'browser_hand_back').map((x) => x[1])))
    .toEqual([{ space: b.id, tab: 2 }]);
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
  // Inject a pending permission on session b so the Needs you tray renders a visible card directly above the composer.
  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run tests?', actionable: true }];
  state.push();
  await expect(zone(app, 'waiting')).toHaveCount(0);
  await expect(app.locator('.sview #waiting-strip .qcard')).toBeVisible();
  const split = (await app.locator('[data-split-id="sp-r"]').boundingBox())!;
  const comp = (await app.locator('.sview .composer:not([data-pinned])').boundingBox())!;
  const strip = (await app.locator('.sview #waiting-strip').boundingBox())!;
  expect(strip.y + strip.height).toBeLessThanOrEqual(comp.y + 2);
  expect(strip.x + strip.width).toBeLessThanOrEqual(split.x + 1);
});

test('moving_terminal_or_browser_icon_never_mounts_sidebar_centre_view', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  // Move Terminal to the left bar via context menu: must NOT set active.left='terminal' or mount a 2nd CentreView.
  await icon(app, 'right', 'Terminal').click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Move to the other bar' }).click();
  await expect(icon(app, 'left', 'Terminal')).toBeVisible();
  await expect(app.locator('.composer:not([data-pinned])')).toHaveCount(1);
  await expect(app.locator('.sview')).toHaveCount(1);
  await expect(sidebar(app, 'left')).not.toHaveAttribute('data-widget', 'terminal');
  // Clicking the moved Terminal icon opens Terminal in the left slot cleanly.
  await icon(app, 'left', 'Terminal').click();
  await expect(sidebar(app, 'left')).toHaveAttribute('data-widget', 'terminal');
  await expect(sidebar(app, 'left').locator('[data-side-pane]')).toBeVisible();
  await expect(app.locator('.composer:not([data-pinned])')).toHaveCount(1);
  await expect(app.locator('.sview')).toHaveCount(1);
  // Move Browser to the left bar too: must NOT open an empty sidebar; clicking opens Browser in the left slot.
  await icon(app, 'right', 'Browser').click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Move to the other bar' }).click();
  await expect(icon(app, 'left', 'Browser')).toBeVisible();
  await expect(sidebar(app, 'left')).not.toHaveAttribute('data-widget', 'browser');
  await icon(app, 'left', 'Browser').click();
  await expect(sidebar(app, 'left')).toHaveAttribute('data-widget', 'browser');
  await expect(sidebar(app, 'left').locator('.bview')).toBeVisible();
  await expect(app.locator('.composer:not([data-pinned])')).toHaveCount(1);
  await expect(app.locator('.sview')).toHaveCount(1);
});

test('column_gutter_skips_omitted_hosted_composer_and_resizes_visible_sibling', async ({ app, core }) => {
  const a = agent(core, 'a');
  // Column [terminal, composer(hosted/omitted), diff(size=160)] — exact tree after `layout edge down diff`.
  fs.writeFileSync(
    layoutFile(core),
    `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\n\n[[root.children]]\nid = "diff"\nsize = 160\nwidgets = ["diff"]\n`,
  );
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
  await expect(zone(app, 'composer')).toHaveCount(0);
  await expect(zone(app, 'diff')).toBeVisible();
  const diffBefore = Math.round((await zone(app, 'diff').boundingBox())!.height);
  // Drag the layout gutter between terminal and diff upward by 60px -> diff grows, composer stays hosted and unsized.
  const gutter = app.locator('.layout > .lz-split > .gutter[data-split="column"]');
  await expect(gutter).toHaveCount(1);
  const g = (await gutter.boundingBox())!;
  await app.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
  await app.mouse.down();
  await app.mouse.move(g.x + g.width / 2, g.y + g.height / 2 - 60, { steps: 6 });
  await app.mouse.up();
  await expect.poll(async () => Math.round((await zone(app, 'diff').boundingBox())!.height)).toBeGreaterThan(diffBefore + 40);
  await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
  await expect(zone(app, 'composer')).toHaveCount(0);
  // layout.toml must update diff's size and NEVER write a size onto composer.
  const toml = readLayout(core);
  expect(toml).toMatch(/id = "composer"\nwidgets = \["composer"\]/);
  expect(toml).not.toMatch(/id = "composer"\nsize =/);
});

test('hosted_composer_resizes_in_sview_without_touching_layout_toml', async ({ app, core }) => {
  const a = agent(core, 'a');
  const file = layoutFile(core);
  const seed = `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\n`;
  fs.writeFileSync(file, seed);
  await openWindow(app, {}, core);
  await openTab(app, a.id);
  const sep = app.getByRole('separator', { name: 'Resize Composer', exact: true });
  await expect(sep).toHaveCount(1);
  const host = app.locator('.sview-composer');
  const h0 = Math.round((await host.boundingBox())!.height);
  // Keyboard ArrowUp grows composer height; pointer drag grows further; double-click resets to auto.
  await sep.focus();
  await app.keyboard.press('ArrowUp');
  await expect.poll(async () => Math.round((await host.boundingBox())!.height)).toBeGreaterThanOrEqual(h0 + 14);
  const hKey = Math.round((await host.boundingBox())!.height);
  const g = (await sep.boundingBox())!;
  await app.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
  await app.mouse.down();
  await app.mouse.move(g.x + g.width / 2, g.y + g.height / 2 - 48, { steps: 5 });
  await app.mouse.up();
  await expect.poll(async () => Math.round((await host.boundingBox())!.height)).toBeGreaterThanOrEqual(hKey + 40);
  const hDrag = Math.round((await host.boundingBox())!.height);
  // Survives reload via window storage without modifying layout.toml.
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  await expect.poll(async () => Math.round((await host.boundingBox())!.height)).toBe(hDrag);
  expect(readLayout(core)).toBe(seed);
  // Double-click resets back to auto content height.
  const g2 = (await sep.boundingBox())!;
  await app.mouse.dblclick(g2.x + g2.width / 2, g2.y + g2.height / 2);
  await expect.poll(async () => Math.round((await host.boundingBox())!.height)).toBe(h0);
});

chatTest('preview_stays_pinned_to_right_slot_when_terminal_moves_left', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  const md = '# Right pinned preview\n\nbody';
  fs.writeFileSync(path.join(s.cwd, 'pinned.md'), md);
  append(s.file, [
    rec.use('w1', 'Write', { file_path: path.join(s.cwd, 'pinned.md'), content: md }),
    rec.result('w1', `File created successfully at: ${path.join(s.cwd, 'pinned.md')}`, { toolUseResult: { type: 'create', filePath: path.join(s.cwd, 'pinned.md'), content: md, structuredPatch: [] } }),
  ]);
  await openChat(page, s.id);
  await expect(sidebar(page, 'left')).toHaveAttribute('data-widget', 'tree');
  // Move Terminal to the left bar; left Tree must remain intact when clicking file-card Open.
  await icon(page, 'right', 'Terminal').click({ button: 'right' });
  await page.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Move to the other bar' }).click();
  await expect(icon(page, 'left', 'Terminal')).toBeVisible();
  await page.locator(`.chat[data-session="${s.id}"] .chcard li.art`).getByRole('button', { name: 'Open' }).click();
  await expect(sidebar(page, 'right')).toHaveAttribute('data-widget', 'preview');
  await expect(sidebar(page, 'right').locator('.preview .pv-body h1')).toHaveText('Right pinned preview');
  await expect(sidebar(page, 'left')).toHaveAttribute('data-widget', 'tree');
});

test('browser_badge_skips_when_already_in_split_and_clears_on_split', async ({ app, core }) => {
  await fakeApp(app);
  const a = agent(core, 'a');
  const b = agent(core, 'b');
  await openWindow(app, {}, core);
  // Open Browser in a split for session a: agent navigation must NOT leave a stuck badge on Browser icon.
  await app.evaluate((id) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [id]: [{ id: 'br-1', side: 'right', what: 'browser' }] })), a.id);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openTab(app, a.id);
  await app.evaluate((space) => (window as unknown as { __emit: (e: string, p: unknown) => void }).__emit('browser-moved', { space, url: 'http://127.0.0.1:5731/app' }), a.id);
  await app.waitForTimeout(200);
  await expect(icon(app, 'right', 'Browser').locator('.wdot')).toHaveCount(0);
  // For session b with Diff open, agent navigation raises a calm badge on Browser icon instead of replacing Diff.
  await openTab(app, b.id);
  await icon(app, 'right', 'Diff').click();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
  await app.evaluate((space) => (window as unknown as { __emit: (e: string, p: unknown) => void }).__emit('browser-moved', { space, url: 'http://127.0.0.1:5731/app' }), b.id);
  await expect(icon(app, 'right', 'Browser').locator('.wdot')).toBeVisible();
  await expect(sidebar(app, 'right')).toHaveAttribute('data-widget', 'diff');
});

test('second_unpinned_terminal_zone_never_mounts_second_hosted_composer', async ({ app, core }) => {
  const a = agent(core, 'a');
  fs.writeFileSync(
    layoutFile(core),
    `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "row"\nsplit = "row"\n\n[[root.children.children]]\nid = "terminal"\nwidgets = ["terminal"]\n\n[[root.children.children]]\nid = "terminal-2"\nwidgets = ["terminal"]\n\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\n`,
  );
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).first().click();
  await expect(app.locator(`.chat[data-session="${a.id}"]`).first()).toBeVisible();
  await expect(app.locator('.sview')).toHaveCount(2);
  await expect(app.locator('.composer:not([data-pinned])')).toHaveCount(1);
});

test('pinned_terminal_tab_before_unpinned_still_hosts_composer', async ({ app, core }) => {
  const a = agent(core, 'a');
  fs.writeFileSync(
    layoutFile(core),
    `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal@${a.id}", "terminal"]\nactive = 1\n\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\n`,
  );
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).first().click();
  await expect(app.locator(`.chat[data-session="${a.id}"]`).first()).toBeVisible();
  await expect(app.locator('.composer:not([data-pinned])')).toHaveCount(1);
});
