// Restored launch: a restored tab that is not the shown one mounts no view until it is first shown; the strip still
// lists it, and once shown its view stays mounted (same xterm, same screen) when another tab is shown and it comes back.
import { expect, openWindow, test } from './fixtures';

test('restored_tabs_lazy: a non-active restored tab mounts its view on first show and keeps it after', async ({ app, core }) => {
  const p = core.project('demo');
  const [a, b, c] = ['one', 'two', 'three'].map((l) => core.shell(p, l).id);
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a}"]`).click();
  await expect(app.locator(`.term[data-session="${a}"] .xterm`)).toHaveCount(1);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  // Order, names and the shown tab come back; only the shown tab has a view.
  expect(await app.locator('.tab[data-tab]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.tab))).toEqual([a, b, c]);
  await expect(app.locator(`.tab[data-tab="${b}"]`)).toContainText('two');
  await expect(app.locator(`.tab[data-tab="${a}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator(`.term[data-session="${a}"] .xterm`)).toHaveCount(1);
  await expect(app.locator(`.term[data-session="${b}"]`)).toHaveCount(0);
  await expect(app.locator(`.term[data-session="${c}"]`)).toHaveCount(0);

  await app.locator(`.tab[data-tab="${b}"]`).click();
  const term = app.locator(`.term[data-session="${b}"] .xterm`);
  await expect(term).toHaveCount(1);
  await term.click();
  await app.keyboard.type('kept-123');
  await expect(app.locator(`.term[data-session="${b}"] .xterm-rows`)).toContainText('kept-123');
  await term.evaluate((el) => ((el as HTMLElement & { keep?: number }).keep = 7));

  await app.locator(`.tab[data-tab="${a}"]`).click();
  await expect(app.locator(`.term[data-session="${b}"]`)).toBeHidden();
  await app.locator(`.tab[data-tab="${b}"]`).click();
  expect(await term.evaluate((el) => (el as HTMLElement & { keep?: number }).keep)).toBe(7);
  await expect(app.locator(`.term[data-session="${b}"] .xterm-rows`)).toContainText('kept-123');
  await expect(app.locator(`.term[data-session="${c}"]`)).toHaveCount(0);
});
