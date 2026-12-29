// A large split above or below the main chat leaves it little height: its message box and its card must stay in reach.
import type { Locator } from '@playwright/test';
import { expect, test } from './fixtures';
import { permission, setup, shot } from './side-chat';

/** The top of `l` is on the screen and nothing lies over it. */
const seen = (l: Locator) =>
  l.evaluate((e) => {
    const r = e.getBoundingClientRect();
    const hit = document.elementFromPoint(r.x + r.width / 2, r.y + Math.min(8, r.height / 2));
    return !!hit && e.contains(hit);
  });

for (const height of ['own', 'chosen'] as const)
  test(`low_main_chat_${height}: beside the largest split the message box is whole, and a card can be reached and answered`, async ({ app, core }) => {
    if (height === 'chosen') await app.addInitScript(() => localStorage.setItem('nunchiro.composer.height.v1', '200'));
    const { main, st, sview, split } = await setup(app, core, 1000, 'up');
    await app.setViewportSize({ width: 1000, height: 700 });
    await app.locator('[data-split-gutter="sp-r"]').focus();
    await app.keyboard.press('End');
    await expect.poll(async () => (await split.boundingBox())!.height).toBeGreaterThan(300);
    const [s, c, send] = await Promise.all([sview, sview.locator('.cbox'), sview.locator('.composer .send')].map(async (l) => (await l.boundingBox())!));
    expect(c.y).toBeGreaterThanOrEqual(s.y - 1);
    expect(c.y + c.height).toBeLessThanOrEqual(s.y + s.height + 1);
    expect(send.y + send.height).toBeLessThanOrEqual(c.y + c.height + 1);
    st.items[main] = [permission(main, 'p1')];
    st.push();
    const card = sview.locator('.deccard.docked');
    await expect(card).toBeAttached();
    await shot(app, `low-main-${height}`);
    // The card is on the screen at once, inside the chat, never over the split or the tabs.
    await expect.poll(() => seen(card)).toBe(true);
    expect((await card.boundingBox())!.y).toBeGreaterThanOrEqual((await sview.boundingBox())!.y - 1);
    const go = sview.locator('.composer .send');
    await go.evaluate((e) => e.scrollIntoView({ block: 'center' }));
    expect(await seen(go)).toBe(true);
    const allow = card.locator('[data-act="allow"]');
    await allow.evaluate((e) => e.scrollIntoView({ block: 'center' }));
    expect(await seen(allow)).toBe(true);
    await allow.click();
    await expect.poll(() => st.answers.map((a) => a.item)).toEqual(['p1']);
  });

test('low_main_chat_menu: with a card in the lowest chat every command of the list can be reached', async ({ app, core }) => {
  const { main, st, sview } = await setup(app, core, 1000, 'up');
  await app.setViewportSize({ width: 1000, height: 700 });
  await app.locator('[data-split-gutter="sp-r"]').focus();
  await app.keyboard.press('End');
  st.items[main] = [permission(main, 'p1')];
  st.push();
  await expect(sview.locator('.dock[data-flow]')).toBeAttached();
  await sview.locator('.composer textarea:not(.hoff-edit)').click();
  await app.keyboard.type('/');
  const menu = sview.locator('.composer-menu');
  await expect(menu.getByRole('option').first()).toBeAttached();
  await shot(app, 'low-main-menu');
  // Nothing of the menu lies above the start of the part that scrolls: no scrolling brings that back.
  const above = await menu.evaluate((e) => {
    const pane = e.closest('.sview')!;
    return e.getBoundingClientRect().top - pane.getBoundingClientRect().top + pane.scrollTop;
  });
  expect(above).toBeGreaterThanOrEqual(0);
  for (const row of [menu.getByRole('option').first(), menu.getByRole('option').last()]) {
    await row.evaluate((e) => e.scrollIntoView({ block: 'nearest' }));
    expect(await seen(row)).toBe(true);
  }
});
