// M2 BRD-3: Unified right-docked Details/History 2-tab panel (Columns + Watch), inline title rename on manual cards
// (click title when selected / double-click / ⇧⌘R, Enter & blur save, Escape cancels, empty reverts), macOS-native
// shortcuts (⌘[, ⌘], ⌘↩ alongside Alt+Arrow, ignored in inputs/textareas/contenteditable), and 8-locale i18n + AA contrast.
import AxeBuilder from '@axe-core/playwright';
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

  // Accessible 2-tab bar: Details active by default, History inactive; both aria-controls panels stay in the DOM.
  const tablist = detail.getByRole('tablist', { name: 'Card sections' });
  const detailsTab = tablist.getByRole('tab', { name: 'Details' });
  const historyTab = tablist.getByRole('tab', { name: 'History' });
  await expect(detailsTab).toHaveAttribute('aria-selected', 'true');
  await expect(historyTab).toHaveAttribute('aria-selected', 'false');
  const detailsPanelId = (await detailsTab.getAttribute('aria-controls'))!;
  const historyPanelId = (await historyTab.getAttribute('aria-controls'))!;
  const detailsPanelEl = detail.locator(`[id="${detailsPanelId}"]`);
  const historyPanelEl = detail.locator(`[id="${historyPanelId}"]`);
  await expect(detailsPanelEl).toHaveAttribute('role', 'tabpanel');
  await expect(historyPanelEl).toHaveAttribute('role', 'tabpanel');
  await expect(detailsPanelEl).not.toHaveAttribute('hidden', '');
  await expect(historyPanelEl).toHaveAttribute('hidden', '');
  const detailsPanel = detail.getByRole('tabpanel', { name: 'Details' });
  await expect(detailsPanel).toBeVisible();
  await expect(detail.locator('.wd-ribbon .wdr').first()).toContainText('Working');
  await expect(detailsPanel).toContainText('codex-1');
  await expect(detail.locator('.wd-hints')).toContainText('⌘[ / ⌘] move · ⌘↩ done · ⇧⌘R rename');

  // ArrowRight goes from Details over Terminal to History and moves the focus with it.
  await detailsTab.focus();
  await app.keyboard.press('ArrowRight');
  await expect(tablist.getByRole('tab', { name: 'Terminal' })).toBeFocused();
  await app.keyboard.press('ArrowRight');
  await expect(historyTab).toBeFocused();
  await expect(historyTab).toHaveAttribute('aria-selected', 'true');
  await expect(detailsTab).toHaveAttribute('aria-selected', 'false');
  await expect(detailsPanelEl).toHaveAttribute('hidden', '');
  await expect(historyPanelEl).not.toHaveAttribute('hidden', '');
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

  // ArrowLeft goes back to Details.
  await historyTab.focus();
  await app.keyboard.press('ArrowLeft');
  await app.keyboard.press('ArrowLeft');
  await expect(detailsTab).toBeFocused();
  await expect(detailsPanel).toBeVisible();

  // Escape closes the panel and restores focus to the card.
  await app.keyboard.press('Escape');
  await expect(detail).toHaveCount(0);
  await expect(card.locator('.bmain')).toBeFocused();

  // Watch view keeps the unified 2-tab panel working seamlessly and omits column-only shortcut hints.
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemradio', { name: 'View: watch' }).click();
  await app.keyboard.press('Escape');
  await board.locator('.wcard').filter({ hasText: 'Inspect panel card' }).click();
  await expect(detail).toBeVisible();
  await expect(detail.locator('.wd-hints')).toHaveCount(0);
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

  // 2. Clicking the title of the already-selected card enters inline rename; axe nested-interactive stays clean; Enter saves via board_put.
  await cardOf(app, 'Original title').locator('.btt').click();
  const renamingCard = board.locator('.bcard[data-renaming="true"]');
  const input = cardOf(app, 'Original title').or(renamingCard).getByRole('textbox', { name: 'Rename card title' });
  await expect(input).toBeVisible();
  await expect(input).toBeFocused();
  await expect(renamingCard.locator('.bmain')).not.toHaveAttribute('role', 'button');
  const axe = await new AxeBuilder({ page: app }).include('.bcard[data-renaming="true"]').withRules(['nested-interactive']).analyze();
  expect(axe.violations).toEqual([]);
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

test('board_brd3_panel_header_rename: .wd-title-btn click, Enter saves, Escape cancels, blur saves, focus returns to .wd-title-btn', async ({ app, core }) => {
  seed(core, [{ id: 'ph1', title: 'Panel header title', column: 'todo' }]);
  const puts: unknown[] = [];
  await overlay(app, { forward: { board_put: (r) => (puts.push(r), r) } });
  await openBoard(app, core);

  await cardOf(app, 'Panel header title').locator('.bmain').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await expect(detail).toBeVisible();

  // 1. Click .wd-title-btn -> Enter saves and returns focus to .wd-title-btn.
  const titleBtn = detail.locator('.wd-title-btn');
  await titleBtn.click();
  const enterInput = detail.locator('.wd-title-edit');
  await expect(enterInput).toBeVisible();
  await expect(enterInput).toBeFocused();
  await enterInput.fill('Panel Enter rename');
  await enterInput.press('Enter');
  await expect(enterInput).toHaveCount(0);
  await expect(titleBtn).toHaveText('Panel Enter rename');
  await expect(titleBtn).toBeFocused();
  await expect(cardOf(app, 'Panel Enter rename')).toBeVisible();
  await expect.poll(() => stored(core, 'ph1')?.title).toBe('Panel Enter rename');
  expect(puts).toHaveLength(1);

  // 2. Click .wd-title-btn -> Escape cancels without saving and returns focus to .wd-title-btn.
  await titleBtn.click();
  const escInput = detail.locator('.wd-title-edit');
  await expect(escInput).toBeFocused();
  await escInput.fill('Panel discarded');
  await escInput.press('Escape');
  await expect(escInput).toHaveCount(0);
  await expect(detail).toBeVisible();
  await expect(titleBtn).toHaveText('Panel Enter rename');
  await expect(titleBtn).toBeFocused();
  expect(puts).toHaveLength(1);

  // 3. Click .wd-title-btn -> blur saves and keeps focus where the user moved it.
  await titleBtn.click();
  const blurInput = detail.locator('.wd-title-edit');
  await expect(blurInput).toBeFocused();
  await blurInput.fill('Panel blur rename');
  await detail.getByRole('tab', { name: 'History' }).click();
  await expect(blurInput).toHaveCount(0);
  await expect(titleBtn).toHaveText('Panel blur rename');
  await expect(titleBtn).not.toBeFocused();
  await expect.poll(() => stored(core, 'ph1')?.title).toBe('Panel blur rename');
  expect(puts).toHaveLength(2);
});

test('board_brd3_shortcut_outside_board_falls_through: with panel open, Meta+[ outside Board does not move card and is not hijacked', async ({ app, core }) => {
  seed(core, [{ id: 'out1', title: 'Scoped shortcut card', column: 'working' }]);
  await openBoard(app, core);
  const card = cardOf(app, 'Scoped shortcut card');

  await card.locator('.bmain').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await expect(detail).toBeVisible();

  // Move focus to a non-input button outside .board (the overlay topbar's Close Board control) and observe window capture keydown.
  // Because dispatchBoardKey calls stopImmediatePropagation() only when it claims the key (while useGlobalKeys calls stopPropagation()),
  // a later window capture listener fires iff the Board let Meta+[ fall through to global keys (decision.back).
  const outsideBtn = app.getByRole('button', { name: 'Close Board' });
  await outsideBtn.focus();
  await expect(outsideBtn).toBeFocused();
  const focusedOutside = await app.evaluate(() => {
    (window as unknown as { __brd3KeyEvents?: string[] }).__brd3KeyEvents = [];
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey && e.code === 'BracketLeft') {
        (window as unknown as { __brd3KeyEvents: string[] }).__brd3KeyEvents.push(e.code);
      }
    };
    (window as unknown as { __brd3KeyCleanup?: () => void }).__brd3KeyCleanup = () => window.removeEventListener('keydown', onKey, true);
    window.addEventListener('keydown', onKey, true);
    return !!document.activeElement && !document.activeElement.closest('.board');
  });
  expect(focusedOutside).toBe(true);

  await app.keyboard.press('Meta+BracketLeft');
  await app.waitForTimeout(150);
  expect(await columnOf(app, 'Scoped shortcut card')).toBe('working');
  expect(await app.evaluate(() => (window as unknown as { __brd3KeyEvents?: string[] }).__brd3KeyEvents ?? [])).toEqual(['BracketLeft']);

  // Focusing back inside the Board's detail panel restores the detail fallback so Meta+[ moves the card and is claimed by Board.
  await detail.getByRole('tab', { name: 'Details' }).focus();
  await app.keyboard.press('Meta+BracketLeft');
  await expect.poll(() => columnOf(app, 'Scoped shortcut card')).toBe('todo');
  const afterBoardHandled = await app.evaluate(() => {
    const w = window as unknown as { __brd3KeyEvents?: string[]; __brd3KeyCleanup?: () => void };
    w.__brd3KeyCleanup?.();
    return w.__brd3KeyEvents ?? [];
  });
  expect(afterBoardHandled).toEqual(['BracketLeft']);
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
    'board.shortcuts.hintMove',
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
