// Tickets 311, 312: a row's reset shows only while it differs from its default; a card goes back in one click and one undo;
// a failed read says so in plain words and Retry recovers. Real core; the one refused read is injected on the socket.
import type { Page } from '@playwright/test';
import { explainError, plainError } from '../src/errors';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

async function page(app: Page, name: string) {
  await app.keyboard.press('Meta+Comma');
  await goPage(app, name);
}

test('settings_kit_plain_error: a known failure gets its sentence, an unknown one the generic line with its words under Details', () => {
  const t = ((k: string) => k) as Parameters<typeof explainError>[0];
  expect(plainError(t, new Error('core disconnected'))).toBe('settings.err.core');
  expect(plainError(t, '/a/b: Permission denied (os error 13)')).toBe('settings.err.denied');
  // Ticket 601 r2 (4804bfd82) gave 'agents.toml is too large' its group line, so the unknown case uses words no group knows.
  expect(explainError(t, new Error('agents.toml is too large')).what).toBe('err.h.fileBad');
  expect(explainError(t, new Error('the frobnicator jammed'))).toEqual({ what: 'err.failed', todo: 'err.failed.todo', details: 'the frobnicator jammed', known: false });
  // Another program's words are not Nunchiro's: no sentence about Nunchiro being busy or a folder's permissions.
  expect(explainError(t, 'git@host: Permission denied (publickey).').what).toBe('err.failed');
  expect(explainError(t, 'ssh: connect to host a port 22: Operation timed out').what).toBe('err.failed');
  expect(explainError(t, 'core disconnected', true)).toEqual({ what: 'err.failed', todo: 'err.failed.todo', details: 'core disconnected', known: false });
});

test('settings_kit_reset_only_when_changed: the row arrow and the card button put defaults back, undo restores the card', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await page(app, 'Terminal');
  // Ticket 391: Padding sits in Look's closed Advanced fold.
  await app.locator('section[aria-labelledby="h-term-look"] details > summary').click();
  const row = app.locator('[data-row="termPadLeft"]');
  const value = row.locator('input[type="number"]');
  const arrow = row.getByRole('button', { name: /^Reset .* to default$/ });
  const card = app.getByRole('button', { name: 'Reset Appearance to defaults' }); // 79926e264 renamed the Look card to Appearance
  await expect(row).toContainText(/Default \d+ px/);
  await expect(arrow).toHaveCount(0);
  await expect(card).toHaveCount(0);

  await value.fill('12');
  await arrow.click();
  await expect(value).toHaveValue('10');
  await expect(arrow).toHaveCount(0);
  await expect(value).toBeFocused(); // the arrow is gone; focus must not fall to the page

  await value.fill('7');
  await card.click();
  await expect(value).toHaveValue('10');
  await expect(card).toHaveCount(0);
  await app.keyboard.press('Meta+z');
  await expect(value).toHaveValue('7');

  // An edit made between the reset and the undo survives it, in this card and in another.
  const top = app.locator('[data-row="termPadTop"] input[type="number"]');
  const scroll = app.locator('[data-row="termScroll"] input[type="number"]');
  await card.click();
  await top.fill('9');
  await scroll.fill('2');
  await app.locator('.sbody h1, .sbody h2').first().click();
  await app.keyboard.press('Meta+z');
  await expect(value).toHaveValue('7');
  await expect(top).toHaveValue('9');
  await expect(scroll).toHaveValue('2');
});

// Ticket 391 (audit pick): each Terminal section shows its everyday rows; the rest wait in one closed Advanced fold.
test('terminal_advanced_fold: closed on open, a search for ligatures opens it and focuses the switch', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await page(app, 'Terminal');
  const folds = app.locator('section[aria-labelledby^="h-term-"] details');
  await expect(folds).toHaveCount(2);
  for (const f of await folds.all()) await expect(f).not.toHaveAttribute('open');
  // Kept outside the folds: scroll speed, Option as Meta, cursor.
  for (const row of ['termScroll', 'termOptionMeta', 'termCursor']) await expect(app.locator(`[data-row="${row}"]`)).toBeVisible();
  await expect(app.locator('[data-row="termLigatures"]')).toBeHidden();
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('ligatures');
  await search.press('Enter');
  const ligatures = app.getByRole('switch', { name: 'Ligatures' });
  await expect(ligatures).toBeFocused();
  await expect(app.locator('section[aria-labelledby="h-term-look"] details')).toHaveAttribute('open');
});

test('settings_kit_retry_after_failed_read: plain words, no endless reading line, Try again loads the page', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  let refuse = 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      const r = typeof msg === 'string' ? JSON.parse(msg) : null;
      if (r?.request?.op === 'quit_settings' && refuse-- > 0) return ws.send(JSON.stringify({ id: r.id, response: { Err: 'core is stopping' } }));
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });
  // Settings opens straight on Skills & hooks (the orchestration switch lives here). Reached through the rail, the
  // Providers fold of the same section reads the core's settings first and would take the one refused read.
  await app.addInitScript(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ settingsPage: 'extensions' })));
  await openWindow(app);
  refuse = 1;
  await app.keyboard.press('Meta+Comma');
  await expect(app.locator('#snav-extensions')).toHaveAttribute('aria-current', 'page');
  await expect(app.getByRole('alert')).toContainText('Lost the connection');
  await expect(app.locator('.sbody [role="status"]')).toHaveCount(0);
  await app.getByRole('button', { name: 'Try again' }).click();
  await expect(app.getByRole('alert')).toHaveCount(0);
  await expect(app.locator('[data-setting="orchEnabled"]')).toBeVisible();
});

test('settings_kit_card_and_normal_flow_header: .scard uses 10px radius + hairline edge and .sec-act never overlaps a long title (S-20)', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await page(app, 'Terminal');
  const sec = app.locator('section[aria-labelledby="h-term-look"]');
  const card = sec.locator(':scope > .scard');
  await expect(card).toBeVisible();

  // §4.4: every Settings card uses --r-10 (10px) and box-shadow: var(--ring-line) (not none).
  const cardStyle = await card.evaluate((el) => {
    const s = getComputedStyle(el);
    return { radius: s.borderTopLeftRadius, shadow: s.boxShadow };
  });
  expect(cardStyle.radius).toBe('10px');
  expect(cardStyle.shadow).not.toBe('none');

  // Trigger SecReset inside .sec-act, then replace h2 with a long Korean title and verify S-20 normal flex flow.
  await sec.locator('details > summary').click();
  await app.locator('[data-row="termPadLeft"] input[type="number"]').fill('12');
  const act = sec.locator(':scope > .sec-act');
  await expect(act.getByRole('button', { name: 'Reset Appearance to defaults' })).toBeVisible();

  const layout = await sec.evaluate((el) => {
    const h2 = el.querySelector<HTMLElement>(':scope > h2')!;
    const a = el.querySelector<HTMLElement>(':scope > .sec-act')!;
    h2.textContent = '매우 긴 한국어 섹션 제목이 오른쪽 초기화 액션 버튼과 겹치지 않고 자연스럽게 줄바꿈되는지 확인하는 테스트용 제목입니다';
    const sr = el.getBoundingClientRect();
    const hr = h2.getBoundingClientRect();
    const ar = a.getBoundingClientRect();
    const overlaps = !(hr.right <= ar.left + 1 || ar.right <= hr.left + 1 || hr.bottom <= ar.top + 1 || ar.bottom <= hr.top + 1);
    return {
      secDisplay: getComputedStyle(el).display,
      actPos: getComputedStyle(a).position,
      overlaps,
      h2Fits: hr.right <= sr.right + 1,
      actFits: ar.right <= sr.right + 1,
    };
  });
  expect(layout.secDisplay).toBe('flex');
  expect(layout.actPos).toBe('static');
  expect(layout.overlaps).toBe(false);
  expect(layout.h2Fits).toBe(true);
  expect(layout.actFits).toBe(true);
});
