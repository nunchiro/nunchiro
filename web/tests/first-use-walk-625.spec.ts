// Ticket 625 (first-use walk 6, F10): dead ends a fresh walk found, each fixed with its test here.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';

/** Opens the window, then switches it to Korean (openWindow waits for the English "Connected"). */
async function korean(app: Page) {
  await openWindow(app);
  await app.evaluate(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ ...JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}'), language: 'ko' })));
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^연결됨$/ })).toBeVisible();
}

// The split chooser in Korean listed the library's widgets with the registry's English data ("Tree waiting slots",
// "Agents dots · spawn order"). It now shows the library card's words in the window's language.
test('split_chooser_in_korean: widget rows read in Korean, no English registry notes', async ({ app, core }) => {
  core.shell(core.project('demo'), 's');
  await korean(app);
  await app.locator('.tab[data-tab]:not([data-tab="settings"])').first().click();
  await app.keyboard.press('Meta+d');
  const chooser = app.getByRole('listbox', { name: '새 분할 창 선택' }).or(app.locator('.chooser'));
  await expect(chooser.getByRole('option').first()).toBeFocused();
  const text = await chooser.innerText();
  // Ticket 1070 retired the Agents widget ("에이전트마다 점 하나, 상태 표시"); the tree's card stands for the waiting-slots note.
  expect(text).toContain('항상 배치에 있고, 옮길 수 있음');
  expect(text).toContain('따라가기 또는 고정');
  expect(text).not.toMatch(/spawn order|follows or pinned|waiting slots/);
});

// The key sheet (⌘/ or the prefix then ?) in Korean showed its area names and most rows in English; it now uses the
// Keys page's words.
test('key_sheet_in_korean: area names and command rows read in Korean', async ({ app, core }) => {
  core.shell(core.project('demo'), 's');
  await korean(app);
  await app.keyboard.press('Meta+Slash');
  const help = app.locator('.prefix-help');
  await expect(help).toBeVisible();
  await expect(help.locator('.ph-area b').first()).toHaveText('팔레트와 창');
  await expect(help.locator('.ph-row[data-command="focus.tree"]')).toContainText('트리로');
  await expect(help).not.toContainText('Palette and window');
});
