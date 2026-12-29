// A side chat stands in a split: what it asks has its card above the split's own message box, in a narrow pane, in the large
// form and while the main chat asks too.
import fs from 'node:fs';
import { layoutFile } from './d5b';
import { expect, test } from './fixtures';
import { permission, question, setup, shot, TRAY } from './side-chat';

for (const kind of ['question', 'permission'] as const)
  test(`side_chat_card_${kind}: the pane of the side chat shows the card, and a click answers it`, async ({ app, core }) => {
    const { side, st, split, sview } = await setup(app, core);
    st.items[side] = [kind === 'question' ? question(side, 'q1', 'Which one?') : permission(side, 'q1')];
    st.push();
    await expect(split.locator('.composer textarea')).toHaveAttribute('placeholder', /first/);
    await shot(app, `card-${kind}`);
    const card = split.locator('.composer .deccard.docked');
    await expect(card).toBeVisible();
    await expect(sview.locator('.deccard.docked')).toHaveCount(0);
    const [c, p] = await Promise.all([card.boundingBox(), split.boundingBox()]);
    expect(p!.width).toBeLessThanOrEqual(320);
    expect(c!.x).toBeGreaterThanOrEqual(p!.x);
    expect(c!.x + c!.width).toBeLessThanOrEqual(p!.x + p!.width + 1);
    expect(c!.y).toBeGreaterThanOrEqual(p!.y);
    // Only the chat under the card keeps room for it.
    const room = (at: typeof split) => at.locator('.chat:not([data-off]) .cscroll').evaluate((e) => parseFloat(getComputedStyle(e).paddingBottom));
    expect(await room(split)).toBeGreaterThanOrEqual(Math.floor(c!.height));
    expect(await room(sview)).toBeLessThan(60);
    await card.getByRole('button', { name: kind === 'question' ? /Use the second/ : /^Allow/ }).first().click();
    await expect.poll(() => st.answers).toEqual([{ item: 'q1', answer: kind === 'question' ? { type: 'choose', index: 1 } : { type: 'allow_once' } }]);
  });

test('side_chat_card_large: the large form of the side chat shows the card inside the pane', async ({ app, core }) => {
  const { side, st, split } = await setup(app, core, 1280);
  await split.getByRole('button', { name: 'Maximise' }).click();
  await expect(split).toHaveAttribute('data-maxed', '');
  st.items[side] = [question(side, 'q1', 'Which one?')];
  st.push();
  const card = split.locator('.composer .deccard.docked');
  await expect(card).toBeVisible();
  const [c, p] = await Promise.all([card.boundingBox(), split.boundingBox()]);
  expect(c!.y).toBeGreaterThanOrEqual(p!.y);
  // The dock measures the pane's own output: the main chat is not on the screen.
  const cap = await split.locator('.dock').evaluate((e) => parseFloat(getComputedStyle(e).maxHeight));
  expect(cap).toBeGreaterThan(200);
});

test('side_chat_card_beside_the_main_card: each chat has its own card, and each click answers its own chat', async ({ app, core }) => {
  const { main, side, st, split, sview } = await setup(app, core, 1280);
  st.items = { [main]: [question(main, 'm1', 'Main question?')], [side]: [question(side, 's1', 'Side question?')] };
  st.push();
  await expect(sview.locator('.deccard.docked')).toContainText('Main question?');
  await expect(split.locator('.deccard.docked')).toContainText('Side question?');
  await split.locator('.deccard.docked').getByRole('button', { name: /Stop here/ }).click();
  await expect.poll(() => st.answers).toEqual([{ item: 's1', answer: { type: 'choose', index: 2 } }]);
});

for (const who of ['main', 'side'] as const)
  for (const [key, index] of [['Enter', 0], ['2', 1]] as const)
    test(`side_chat_keys_${who}_${key}: a request opened from Needs you takes the keys, whichever chat stands first on the page`, async ({ app, core }) => {
      fs.writeFileSync(layoutFile(core), TRAY);
      const { main, side, st } = await setup(app, core, 1280, 'left'); // the side chat stands first in the document
      // The tray shows the oldest request.
      const at = (id: string) => ({ observed_at: Date.now() - (id === who ? 5000 : 0) });
      st.items = { [main]: [{ ...question(main, 'main', 'Main question?'), ...at('main') }], [side]: [{ ...question(side, 'side', 'Side question?'), ...at('side') }] };
      st.push();
      await expect(app.locator('.deccard.docked')).toHaveCount(2);
      await app.locator(`.qcard[data-item="${who}"] .qopen`).click();
      const card = app.locator('.deccard.docked').filter({ hasText: who === 'main' ? 'Main question?' : 'Side question?' });
      await expect.poll(() => card.evaluate((e) => e.contains(document.activeElement))).toBe(true);
      await app.keyboard.press(key);
      await expect.poll(() => st.answers).toEqual([{ item: who, answer: { type: 'choose', index } }]);
    });

for (const kind of ['permission', 'question'] as const)
    test(`shell_digit_${kind}: in shell mode a number is part of the command and never presses the card`, async ({ app, core }) => {
      const { main: id, st, sview: at } = await setup(app, core);
      st.items[id] = [kind === 'permission' ? permission(id, 'p1') : question(id, 'p1', 'Which one?')];
      st.push();
      await expect(at.locator('.deccard.docked')).toBeVisible();
      const box = at.locator('.composer textarea:not(.hoff-edit)');
      await box.click();
      await app.keyboard.press('Shift+Digit1');
      await expect(at.locator('.cbox')).toHaveAttribute('data-shell', '');
      await app.keyboard.press('1');
      await expect(box).toHaveValue('1');
      expect(st.answers).toEqual([]);
      // Out of shell mode the number answers, as before.
      await app.keyboard.press('Backspace');
      await app.keyboard.press('Backspace');
      await expect(at.locator('.cbox')).not.toHaveAttribute('data-shell', '');
      await app.keyboard.press('1');
      await expect.poll(() => st.answers).toHaveLength(1);
    });

test('side_chat_card_short: in the lowest split the card can be reached and answered, and the box too', async ({ app, core }) => {
  const { side, st, split } = await setup(app, core, 1000, 'up');
  await app.setViewportSize({ width: 1000, height: 700 });
  await app.locator('[data-split-gutter="sp-r"]').focus();
  await app.keyboard.press('Home');
  await expect.poll(async () => (await split.boundingBox())!.height).toBeLessThan(120);
  st.items[side] = [question(side, 'q1', 'Which one?')];
  st.push();
  const choice = split.locator('.deccard.docked').getByRole('button', { name: /Use the second/ });
  await expect(choice).toBeAttached();
  await shot(app, 'card-short');
  // The card is on the screen at once, inside its pane.
  const top = (l: typeof choice) => l.evaluate((e) => {
    const r = e.getBoundingClientRect();
    const hit = document.elementFromPoint(r.x + r.width / 2, r.y + Math.min(8, r.height / 2));
    return !!hit && e.contains(hit);
  });
  await expect.poll(() => top(split.locator('.deccard.docked'))).toBe(true);
  await choice.evaluate((e) => e.scrollIntoView({ block: 'center' }));
  expect(await top(choice)).toBe(true);
  const send = split.locator('.composer .send');
  await send.evaluate((e) => e.scrollIntoView({ block: 'center' }));
  expect(await top(send)).toBe(true);
  // The card covers no output here, so the chat keeps no room for it.
  expect(await split.evaluate((e) => getComputedStyle(e).getPropertyValue('--dock-h').trim())).toBe('0px');
  await choice.click();
  await expect.poll(() => st.answers).toEqual([{ item: 'q1', answer: { type: 'choose', index: 1 } }]);
});
