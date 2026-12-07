// M2 BRD-3: Unified right-docked Details/History 2-tab panel (Columns + Watch), inline title rename on manual cards
// (click title when selected / double-click / ⇧⌘R, Enter & blur save, Escape cancels, empty reverts), macOS-native
// shortcuts (⌘[, ⌘], ⌘↩ alongside Alt+Arrow, ignored in inputs/textareas/contenteditable), and 8-locale i18n + AA contrast.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { busyShell, cardOf, openBoard, overlay, seed } from './fixtures/board/coord';
import { EN, TABLES } from './i18n-tables';

type StoredManual = { id: string; title: string; note: string; column: string; session_id: string | null };
const stored = (core: Core, id: string) =>
  (JSON.parse(fs.readFileSync(path.join(core.home, 'board.json'), 'utf8')).manual as StoredManual[]).find((c) => c.id === id);

const columnOf = (app: Page, title: string) =>
  cardOf(app, title).evaluate((el) => el.closest('[data-column]')?.getAttribute('data-column'));

function parseRgb(color: string): [number, number, number] {
  const m = color.match(/rgba?\(\s*([\d.]+),\s*([\d.]+),\s*([\d.]+)/);
  if (!m) throw new Error(`unexpected color: ${color}`);
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

function luminance([r, g, b]: [number, number, number]) {
  const c = [r, g, b].map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.7152 * 0 + 0.0722 * c[2];
}

function contrast(fg: string, bg: string) {
  const [l1, l2] = [luminance(parseRgb(fg)), luminance(parseRgb(bg))].sort((a, b) => b - a);
  return (l1 + 0.05) / (l2 + 0.05);
}

test('board_brd3_2tab_panel_columns_and_watch: Details and History tabs with Undo work in Columns and Watch without expanding card heights', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const worker = core.shell(p, 'codex-1');
  seed(core, [
    { id: 'p1', title: 'Inspect panel card', column: 'todo', attachments: [{ session_id: worker.id, role: 'Builder' }] },
  ]);
  const board = await openBoard(app, core);
  const card = cardOf(app, 'Inspect panel card');

  // Card-inline history accordion (.bexp) is gone in Columns view.
  await expect(board.locator('.bexp')).toHaveCount(0);

  // Move once via real core so History has a real from -> to entry and Undo is enabled.
  await card.locator('.bmain').focus();
  await app.keyboard.press('Alt+ArrowRight');
  await expect.poll(() => columnOf(app, 'Inspect panel card')).toBe('working');

  const hBefore = (await card.boundingBox())!.height;
  await card.locator('.bmain').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await expect(detail).toBeVisible();
  await expect(card).toHaveAttribute('data-open', 'true');

  // Accessible 2-tab bar: Details active by default, History inactive.
  const tablist = detail.getByRole('tablist', { name: 'Card sections' });
  const detailsTab = tablist.getByRole('tab', { name: 'Details' });
  const historyTab = tablist.getByRole('tab', { name: 'History' });
  await expect(detailsTab).toHaveAttribute('aria-selected', 'true');
  await expect(historyTab).toHaveAttribute('aria-selected', 'false');
  const detailsPanel = detail.getByRole('tabpanel', { name: 'Details' });
  await expect(detailsPanel).toBeVisible();
  await expect(detailsPanel.locator('.wdr').first()).toContainText('Working');
  await expect(detailsPanel).toContainText('codex-1');
  await expect(detailsPanel).toContainText('⌘[ / ⌘]');

  // ArrowRight switches from Details to History and moves focus to the History tab.
  await detailsTab.focus();
  await app.keyboard.press('ArrowRight');
  await expect(historyTab).toBeFocused();
  await expect(historyTab).toHaveAttribute('aria-selected', 'true');
  await expect(detailsTab).toHaveAttribute('aria-selected', 'false');
  const historyPanel = detail.getByRole('tabpanel', { name: 'History' });
  await expect(historyPanel).toBeVisible();
  await expect(historyPanel.locator('.bhist li').first()).toContainText('you To do → Working');
  await expect(historyPanel.locator('.bhist time').first()).toHaveText(/\d{2}:\d{2}/);

  // Opening Details/History never expands the card's height in the column grid.
  expect(Math.abs((await card.boundingBox())!.height - hBefore)).toBeLessThanOrEqual(1);

  // Undo inside the History tab moves the card back through the real core.
  const undo = historyPanel.getByRole('button', { name: 'Undo last change' });
  await expect(undo).toBeEnabled();
  await undo.click();
  await expect.poll(() => columnOf(app, 'Inspect panel card')).toBe('todo');
  await expect(historyPanel.locator('.bhist li').first()).toContainText('you undo Working → To do');
  await expect(undo).toBeDisabled();

  // ArrowLeft switches back to Details.
  await historyTab.focus();
  await app.keyboard.press('ArrowLeft');
  await expect(detailsTab).toBeFocused();
  await expect(detailsPanel).toBeVisible();

  // Escape closes the panel and restores focus to the card.
  await app.keyboard.press('Escape');
  await expect(detail).toHaveCount(0);
  await expect(card.locator('.bmain')).toBeFocused();

  // Watch view keeps the unified 2-tab panel working seamlessly.
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemradio', { name: 'View: watch' }).click();
  await app.keyboard.press('Escape');
  await board.locator('.wcard').filter({ hasText: 'Inspect panel card' }).click();
  await expect(detail).toBeVisible();
  await detail.getByRole('tab', { name: 'History' }).click();
  await expect(detail.locator('.bhist li').first()).toContainText('you undo Working → To do');
});

test('board_brd3_inline_title_rename: click selected title, Enter/blur save, Escape cancels, empty reverts, ⇧⌘R, drag safe, session cards excluded', async ({ app, core }) => {
  const p = core.project('nunchiro');
  busyShell(core, p, 'live-shell');
  seed(core, [{ id: 'r1', title: 'Original title', column: 'todo' }]);
  // Give the manual card a note so we prove inline rename preserves note & column.
  const storePath = path.join(core.home, 'board.json');
  const raw = JSON.parse(fs.readFileSync(storePath, 'utf8'));
  raw.manual[0].note = 'Keep this note';
  fs.writeFileSync(storePath, JSON.stringify(raw));

  const puts: unknown[] = [];
  await overlay(app, { forward: { board_put: (r) => (puts.push(r), r) } });
  const board = await openBoard(app, core);
  const detail = app.getByRole('complementary', { name: 'Card detail' });

  // 1. First click on card opens the right-docked panel (does NOT enter rename).
  await cardOf(app, 'Original title').locator('.btt').click();
  await expect(detail).toBeVisible();
  await expect(board.getByRole('textbox', { name: 'Rename card title' })).toHaveCount(0);

  // 2. Clicking the title of the already-selected card enters inline rename; Enter saves via board_put.
  await cardOf(app, 'Original title').locator('.btt').click();
  const input = cardOf(app, 'Original title').or(board.locator('.bcard[data-renaming="true"]')).getByRole('textbox', { name: 'Rename card title' });
  await expect(input).toBeVisible();
  await expect(input).toBeFocused();
  await input.fill('Renamed via Enter');
  await input.press('Enter');
  await expect(board.getByRole('textbox', { name: 'Rename card title' })).toHaveCount(0);
  await expect(cardOf(app, 'Renamed via Enter')).toBeVisible();
  await expect(detail.getByRole('heading', { name: 'Renamed via Enter' })).toBeVisible();
  await expect.poll(() => stored(core, 'r1')?.title).toBe('Renamed via Enter');
  expect(stored(core, 'r1')?.note).toBe('Keep this note');
  expect(stored(core, 'r1')?.column).toBe('todo');
  expect(puts).toHaveLength(1);

  // 3. Escape cancels cleanly without saving and keeps the right-docked panel open.
  await cardOf(app, 'Renamed via Enter').locator('.btt').click();
  const escInput = board.locator('.bcard[data-renaming="true"]').getByRole('textbox', { name: 'Rename card title' });
  await expect(escInput).toBeVisible();
  await escInput.fill('Discard this edit');
  await escInput.press('Escape');
  await expect(board.getByRole('textbox', { name: 'Rename card title' })).toHaveCount(0);
  await expect(cardOf(app, 'Renamed via Enter')).toBeVisible();
  await expect(detail).toBeVisible();
  expect(puts).toHaveLength(1);

  // 4. Empty / whitespace title is rejected and reverted cleanly without sending board_put.
  await cardOf(app, 'Renamed via Enter').locator('.btt').click();
  const blankInput = board.locator('.bcard[data-renaming="true"]').getByRole('textbox', { name: 'Rename card title' });
  await blankInput.fill('    ');
  await blankInput.press('Enter');
  await expect(cardOf(app, 'Renamed via Enter')).toBeVisible();
  expect(puts).toHaveLength(1);

  // 5. Blur saves when changed.
  await cardOf(app, 'Renamed via Enter').locator('.btt').click();
  const blurInput = board.locator('.bcard[data-renaming="true"]').getByRole('textbox', { name: 'Rename card title' });
  await blurInput.fill('Renamed via blur');
  await board.locator('.bsummary').click();
  await expect(cardOf(app, 'Renamed via blur')).toBeVisible();
  await expect.poll(() => stored(core, 'r1')?.title).toBe('Renamed via blur');
  expect(puts).toHaveLength(2);

  // 6. Close panel, focus card, and trigger inline rename via ⇧⌘R.
  await app.keyboard.press('Escape');
  await expect(detail).toHaveCount(0);
  await cardOf(app, 'Renamed via blur').locator('.bmain').focus();
  await app.keyboard.press('Shift+Meta+KeyR');
  const keyInput = board.locator('.bcard[data-renaming="true"]').getByRole('textbox', { name: 'Rename card title' });
  await expect(keyInput).toBeVisible();
  await expect(keyInput).toBeFocused();
  await keyInput.fill('Renamed via shortcut');
  await keyInput.press('Enter');
  await expect(cardOf(app, 'Renamed via shortcut')).toBeVisible();
  await expect.poll(() => stored(core, 'r1')?.title).toBe('Renamed via shortcut');

  // 7. Dragging a selected manual card from its title moves it and never triggers inline rename.
  await cardOf(app, 'Renamed via shortcut').locator('.bmain').click();
  await expect(detail).toBeVisible();
  const titleBox = (await cardOf(app, 'Renamed via shortcut').locator('.btt').boundingBox())!;
  const workingBox = (await board.locator('.bcell[data-column="working"] .bcards').first().boundingBox())!;
  await app.mouse.move(titleBox.x + titleBox.width / 2, titleBox.y + titleBox.height / 2);
  await app.mouse.down();
  await app.mouse.move(workingBox.x + workingBox.width / 2, workingBox.y + 20, { steps: 6 });
  await app.mouse.up();
  await expect.poll(() => columnOf(app, 'Renamed via shortcut')).toBe('working');
  await expect(board.getByRole('textbox', { name: 'Rename card title' })).toHaveCount(0);

  // 8. Session cards do not enter inline rename on ⇧⌘R.
  await expect(cardOf(app, 'live-shell')).toBeVisible({ timeout: 10_000 });
  await cardOf(app, 'live-shell').focus();
  await app.keyboard.press('Shift+Meta+KeyR');
  await expect(board.getByRole('textbox', { name: 'Rename card title' })).toHaveCount(0);
});

test('board_brd3_macos_shortcuts_and_input_guard: ⌘[, ⌘], ⌘↩ work alongside Alt+Arrow and are ignored in inputs, textareas and contenteditable', async ({ app, core }) => {
  seed(core, [{ id: 's1', title: 'Shortcut card', column: 'todo' }]);
  const board = await openBoard(app, core);
  const card = cardOf(app, 'Shortcut card');

  // Focus card: ⌘] moves right, ⌘[ moves left, Alt+ArrowRight still works, ⌘↩ jumps to Done.
  await card.locator('.bmain').focus();
  await app.keyboard.press('Meta+BracketRight');
  await expect.poll(() => columnOf(app, 'Shortcut card')).toBe('working');
  await expect(card.locator('.bmain')).toBeFocused();

  await app.keyboard.press('Meta+BracketRight');
  await expect.poll(() => columnOf(app, 'Shortcut card')).toBe('needs-decision');

  await app.keyboard.press('Meta+BracketLeft');
  await expect.poll(() => columnOf(app, 'Shortcut card')).toBe('working');

  // Existing Alt+Arrow binding preserved alongside ⌘[/⌘].
  await app.keyboard.press('Alt+ArrowLeft');
  await expect.poll(() => columnOf(app, 'Shortcut card')).toBe('todo');
  await app.keyboard.press('Alt+ArrowRight');
  await expect.poll(() => columnOf(app, 'Shortcut card')).toBe('working');

  // ⌘↩ moves directly to Done and persists to board.json.
  await app.keyboard.press('Meta+Enter');
  await expect.poll(() => columnOf(app, 'Shortcut card')).toBe('done');
  await expect.poll(() => stored(core, 's1')?.column).toBe('done');

  // Also works on a selected card when the right-docked detail panel is open.
  await card.locator('.bmain').click();
  await expect(app.getByRole('complementary', { name: 'Card detail' })).toBeVisible();
  await app.keyboard.press('Meta+BracketLeft');
  await expect.poll(() => columnOf(app, 'Shortcut card')).toBe('review');

  // No-op while focused inside an <input> (Board search box).
  const search = board.getByRole('textbox', { name: 'Search cards' });
  await search.focus();
  await app.keyboard.press('Meta+BracketLeft');
  await app.keyboard.press('Meta+BracketRight');
  await app.keyboard.press('Meta+Enter');
  await app.keyboard.press('Shift+Meta+KeyR');
  await app.waitForTimeout(150);
  expect(await columnOf(app, 'Shortcut card')).toBe('review');
  await expect(board.getByRole('textbox', { name: 'Rename card title' })).toHaveCount(0);

  // No-op while focused inside a <textarea> (CardEditor note field).
  await app.getByRole('complementary', { name: 'Card detail' }).getByRole('button', { name: 'Edit card' }).click();
  const noteArea = app.getByRole('dialog', { name: 'Edit card' }).getByLabel('Note');
  await noteArea.focus();
  await app.keyboard.press('Meta+BracketLeft');
  await app.keyboard.press('Meta+Enter');
  await app.keyboard.press('Shift+Meta+KeyR');
  await app.waitForTimeout(150);
  expect(await columnOf(app, 'Shortcut card')).toBe('review');
  await app.getByRole('dialog', { name: 'Edit card' }).getByRole('button', { name: 'Cancel' }).click();

  // No-op while focused inside a contenteditable element.
  await app.evaluate(() => {
    const ce = document.createElement('div');
    ce.id = 'brd3-ce-probe';
    ce.contentEditable = 'true';
    ce.tabIndex = 0;
    document.querySelector('.board')!.append(ce);
    ce.focus();
  });
  await app.keyboard.press('Meta+BracketLeft');
  await app.keyboard.press('Meta+Enter');
  await app.keyboard.press('Shift+Meta+KeyR');
  await app.waitForTimeout(150);
  expect(await columnOf(app, 'Shortcut card')).toBe('review');
  await expect(board.getByRole('textbox', { name: 'Rename card title' })).toHaveCount(0);
  await app.evaluate(() => document.getElementById('brd3-ce-probe')?.remove());
});

test('board_brd3_i18n_8_locales: every BRD-3 key exists and is non-empty across all 8 locales', () => {
  const keys = [
    'board.detail.tabs',
    'board.detail.tab.details',
    'board.detail.tab.history',
    'board.hist.empty',
    'board.rename.label',
    'board.rename.hint',
    'board.shortcuts.hint',
  ] as const;
  for (const key of keys) {
    expect(EN[key], `en ${key}`).toBeTruthy();
    for (const lang of ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt'] as const) {
      const val = (TABLES as unknown as Record<string, Record<string, string>>)[lang]?.[key];
      expect(val?.trim(), `${lang} ${key}`).toBeTruthy();
    }
  }
});

for (const scheme of ['light', 'dark'] as const) {
  test(`board_brd3_tab_contrast_aa (${scheme}): active Details/History tab meets WCAG AA contrast`, async ({ app, core }) => {
    await app.emulateMedia({ colorScheme: scheme });
    seed(core, [{ id: 'c1', title: 'Contrast check', column: 'working' }]);
    await openBoard(app, core);
    await cardOf(app, 'Contrast check').locator('.bmain').click();
    const detail = app.getByRole('complementary', { name: 'Card detail' });
    await expect(detail).toBeVisible();
    const colors = await detail.evaluate((el) => {
      const on = el.querySelector('.wdtab[aria-selected="true"]')!;
      const cs = getComputedStyle(on);
      return { fg: cs.color, bg: cs.backgroundColor };
    });
    expect(contrast(colors.fg, colors.bg), `${scheme} selected tab`).toBeGreaterThanOrEqual(4.5);
  });
}
