// v25-chat-calm: the chat width moves the transcript's column and the composer box together (needs 144). 100 % is the full
// chat column with its side padding, at every window size and in a split.
import type { Page } from '@playwright/test';
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';
import { drag, icon } from './d5b';
import { goPage } from './settings-nav';

const PAD = 40; // the composer's 20 px on each side
/** Left edge and width of the pane, the composer box and the text column, in whole pixels. */
const measure = (page: Page, id: string) =>
  chat(page, id).evaluate((el) => {
    const at = (e: Element | null) => {
      const r = e!.getBoundingClientRect();
      return { x: Math.round(r.x), w: Math.round(r.width) };
    };
    const cin = el.querySelector('.cin')!;
    const text = at(cin);
    const pad = parseFloat(getComputedStyle(cin).paddingLeft);
    const scroll = el.querySelector('.cscroll')!;
    return { pane: at(document.querySelector('.composer')), box: at(document.querySelector('.composer .cbox')), text: { x: text.x + pad, w: text.w - 2 * pad }, over: scroll.scrollWidth - scroll.clientWidth };
  });
async function setWidth(page: Page, id: string, value: string) {
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await goPage(page, 'Appearance');
  await page.getByRole('spinbutton', { name: 'Chat width' }).fill(value);
  await page.keyboard.press('Escape'); // Settings is a modal over the tabs
  await page.locator(`.tab[data-tab="${id}"]`).click();
}
const LONG = 'A line that goes on for long enough to reach the end of a wide column. '.repeat(12);
const TABLE = `| ${Array.from({ length: 14 }, (_, i) => `Column ${i}`).join(' | ')} |\n|${' --- |'.repeat(14)}\n| ${Array.from({ length: 14 }, (_, i) => `a longer value ${i}`).join(' | ')} |`;

for (const width of [1280, 1600, 2560])
  test(`chat_width_full_${width}: 100 % fills the chat column, the text lines up with the box, and nothing is wider`, async ({ page, chatCore }) => {
    await page.setViewportSize({ width, height: 900 });
    const s = chatCore.chat('calm');
    append(s.file, rec.user('hello'), rec.assistant(`${LONG}\n\n${TABLE}`));
    await openChat(page, s.id);
    await expect(chat(page, s.id).locator('.md table')).toBeVisible();
    const full = await measure(page, s.id);
    expect(full.box).toEqual({ x: full.pane.x + PAD / 2, w: full.pane.w - PAD });
    expect(full.text.x - full.box.x, 'the text starts at the box').toBeLessThanOrEqual(16);
    expect(full.text.x).toBeGreaterThanOrEqual(full.box.x);
    expect(full.box.w - full.text.w, 'the text is as wide as the box').toBeLessThanOrEqual(20);
    expect(full.over, 'no sideways scroll').toBe(0);
  });

test('chat_width_bar_applies_and_persists: one setting, both widths, kept across reload', async ({ page, chatCore }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  const s = chatCore.chat('calm');
  append(s.file, rec.user('hello'), rec.assistant('Hi there.'));
  await openChat(page, s.id);
  await expect(chat(page, s.id).locator('.md')).toContainText('Hi there.');
  const full = await measure(page, s.id);
  await setWidth(page, s.id, '60');
  const want = Math.round((full.pane.w - PAD) * 0.6);
  await expect.poll(async () => (await measure(page, s.id)).box.w).toBe(want);
  const now = await measure(page, s.id);
  expect(Math.abs(now.text.w - now.box.w)).toBeLessThanOrEqual(20);
  expect(Math.abs(now.box.x + now.box.w / 2 - (now.pane.x + now.pane.w / 2)), 'the box stays in the middle').toBeLessThanOrEqual(1);
  await page.reload();
  await expect(page.locator('.composer .cbox')).toBeVisible();
  await expect(chat(page, s.id).locator('.cin').first()).toBeVisible();
  await expect.poll(async () => (await measure(page, s.id)).box.w).toBe(want);
});

test('chat_width_beside: with the Inspector docked and in a split, 100 % is the column that is left', async ({ page, chatCore }) => {
  await page.setViewportSize({ width: 1600, height: 900 });
  const s = chatCore.chat('calm');
  append(s.file, rec.user('hello'), rec.assistant(LONG));
  await page.addInitScript(() => localStorage.removeItem('nunchiro.test.inspector-auto')); // it docks by itself in a wide window
  await openChat(page, s.id);
  await expect(page.locator('.sbar[data-widget="inspector"]')).toBeVisible();
  const fits = async () => {
    const m = await measure(page, s.id);
    return { box: m.box.w - (m.pane.w - PAD), text: m.text.w - (m.box.w - 4), over: m.over };
  };
  await expect(chat(page, s.id).locator('.md')).toContainText('A line that goes on');
  const docked = (await measure(page, s.id)).pane.w;
  await expect.poll(fits).toEqual({ box: 0, text: 0, over: 0 });
  const host = (await page.locator('[data-split-host]').boundingBox())!;
  await drag(page, icon(page, 'right', 'Diff'), { x: host.x + host.width - 30, y: host.y + host.height / 2 });
  await expect(page.locator('[data-split-id]')).toHaveCount(1);
  await expect.poll(async () => (await measure(page, s.id)).pane.w).toBeLessThan(docked - 100);
  await expect.poll(fits).toEqual({ box: 0, text: 0, over: 0 });
});

test('chat_width_every_part: each part above the box has the width of the box, and a line inside it fills it, at 100 and at 60 %', async ({ page, chatCore }) => {
  await page.setViewportSize({ width: 1500, height: 900 });
  const s = chatCore.chat('calm');
  append(s.file, rec.user('hello'), rec.assistant('Hi there.'));
  await openChat(page, s.id);
  await expect(chat(page, s.id).locator('.md')).toContainText('Hi there.');
  // Empty stand-ins of the parts that show only now and then, at their real places.
  const parts = () =>
    chat(page, s.id).evaluate((el) => {
      const width = (parent: Element, cls: string, inner = '') => {
        const e = parent.appendChild(document.createElement('div'));
        e.className = cls;
        const box = inner ? e.appendChild(document.createElement('div')) : e;
        if (inner) box.style.flex = '1 1 auto'; // empty, it would have no width in a row
        const w = Math.round(box.getBoundingClientRect().width);
        e.remove();
        return w;
      };
      const composer = document.querySelector('.composer')!;
      const cbox = composer.querySelector('.cbox')!;
      const box = Math.round(cbox.getBoundingClientRect().width);
      return {
        hint: width(cbox, 'chint') - width(cbox, ''),
        dock: width(composer, 'dock', 'card') - box,
        queue: width(composer, 'qlist') - box,
        goal: width(composer, 'goal-row') - box,
        waiting: width(composer, 'wm') - box,
        plan: width(el, 'pstrip') - box,
        working: width(el, 'wline') - box,
        views: width(el, 'cview', 'inner') - box,
      };
    });
  const want = { hint: 0, dock: 0, queue: -28, goal: 0, waiting: 0, plan: -4, working: -4, views: 0 };
  expect(await parts()).toMatchObject(want);
  await setWidth(page, s.id, '60');
  await expect.poll(async () => { const m = await measure(page, s.id); return m.box.w < (m.pane.w - PAD) * 0.7; }).toBe(true);
  const at60 = await parts();
  for (const [k, v] of Object.entries(want)) expect(Math.abs((at60 as Record<string, number>)[k]! - v), k).toBeLessThanOrEqual(1);
});