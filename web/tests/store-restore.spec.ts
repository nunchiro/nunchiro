// The start window when the core refused the task database. No core runs here: the app's two commands are played.
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';

const NOW = new Date(2027, 0, 2, 17, 15).getTime();
const FACTS = { kept: true, begun: false };
const COPY = { number: 41, at: NOW - 35 * 60_000, ...FACTS };
const PRESS = 'Restore the copy of 2 Jan, 16:40';

/** `offers` answers `store_offer` in turn, the last one again and again. */
const open = async (page: Page, offers: unknown[], restore: 'done' | 'fails' | 'runs' = 'done') => {
  await page.clock.setFixedTime(NOW);
  await page.addInitScript(
    ([offers, restore]) => {
      const w = window as unknown as Record<string, unknown>;
      const calls: unknown[] = (w.__calls = JSON.parse(sessionStorage.getItem('calls') ?? '[]'));
      const note = (call: unknown) => (calls.push(call), sessionStorage.setItem('calls', JSON.stringify(calls)));
      w.__NUNCHIRO__ = { failed: 'start', port: 0, token: '' };
      w.__TAURI_INTERNALS__ = {
        invoke: async (command: string, args: unknown) => {
          if (command === 'store_offer') return offers.length > 1 ? offers.shift() : offers[0];
          if (command !== 'store_restore') return null;
          note(args);
          if (restore === 'fails') throw 'failed';
          if (restore === 'runs') await new Promise(() => {});
          return null;
        },
      };
      note('load');
    },
    [offers, restore] as const,
  );
  await page.goto('/');
};
const calls = (page: Page) => page.evaluate(() => (window as unknown as { __calls: unknown[] }).__calls);

test('store restore: the window says what is lost, and one press puts that copy back', async ({ page }) => {
  await open(page, [COPY]);
  const card = page.getByRole('alert');
  await expect(card).toContainText('The task database cannot be read');
  await expect(card).toContainText('Nunchiro did not start, and it starts no agent. Nothing was changed.');
  await expect(card.locator('dt')).toHaveText(['Last copy', 'Lost', 'Kept', 'Held']);
  await expect(card.locator('dd')).toHaveText([
    '2 Jan, 16:40 (35 minutes ago), on this Mac',
    'Tasks, reviews, Board changes and plans saved after this copy',
    'Chats, project files and the unreadable file',
    'Messages that still waited to be sent',
  ]);
  await expect(card.getByRole('button')).toHaveText([PRESS, 'Retry']);
  await card.getByRole('button', { name: PRESS }).click();
  // The page asks for a core again by loading anew.
  await expect.poll(() => calls(page)).toEqual(['load', { number: 41 }, 'load']);
});

test('store restore: at work there is no second press', async ({ page }) => {
  await open(page, [COPY], 'runs');
  await page.getByRole('button', { name: PRESS }).click();
  const card = page.getByRole('status');
  await expect(card).toContainText('Restoring the copy of 2 Jan, 16:40');
  await expect(card.getByRole('button')).toHaveText(['Restoring…']);
  await expect(card.getByRole('button')).toBeDisabled();
});

test('store restore: a restore that failed says so and offers what is true now', async ({ page }) => {
  await open(page, [COPY, { none: 'space', ...FACTS }, { ...COPY, number: 40 }, null], 'fails');
  const card = page.getByRole('alert');
  await card.getByRole('button', { name: PRESS }).click();
  await expect(card).toContainText('The copy could not be restored');
  await expect(card).toContainText('This Mac does not have enough free space.');
  await card.getByRole('button', { name: PRESS }).click();
  await expect(card).not.toContainText('free space');
  await card.getByRole('button', { name: PRESS }).click();
  // The database opens after all: the message of every failed start, with its Retry.
  await expect(card).toContainText('Nunchiro could not start or update its background service.');
  expect(await calls(page)).toEqual(['load', { number: 41 }, { number: 41 }, { number: 40 }]);
});

test('store restore: it says nothing that is not true', async ({ page }) => {
  await open(page, [{ ...COPY, kept: false, begun: true }]);
  const card = page.getByRole('alert');
  await expect(card.locator('dd').nth(2)).toHaveText('Chats and project files');
  await expect(card).not.toContainText('Nothing was changed');
  // The window was left open for two hours.
  await page.clock.setFixedTime(NOW + 120 * 60_000);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(card.locator('dd').first()).toContainText('(3 hours ago)');
});

for (const [why, title, says] of [
  ['space', 'The task database cannot be read', 'Free some space, then press Retry.'],
  ['copy', 'The task database cannot be read', 'There is no good copy.'],
  ['version', 'The task database belongs to another version of Nunchiro', 'Update Nunchiro on this Mac, then open it again.'],
] as const)
  test(`store restore: no copy is offered because of ${why}`, async ({ page }) => {
    await open(page, [{ none: why, ...FACTS }]);
    const card = page.getByRole('alert');
    await expect(card).toContainText(title);
    await expect(card).toContainText(says);
    await expect(card.getByRole('button')).toHaveText(['Retry']);
  });
