// The chat turn rail: one tick per message you sent, in the transcript's left gutter. It previews a turn, jumps to it,
// and stays 6px per tick however many turns or however much height the pane has.
import type { Locator, Page } from '@playwright/test';
import { patch } from './attention-patch';
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';

const filler = (i: number) => `answer **${i}** with \`code\`\n\n${Array.from({ length: 6 }, (_, p) => `paragraph ${p} of reply ${i}.`).join('\n\n')}`;
const turns = (n: number) => Array.from({ length: n }, (_, i) => [rec.user(`question ${i + 1}`), rec.assistant(filler(i + 1))]).flat();

let errors: string[] = [];
test.beforeEach(({ page }) => {
  errors = [];
  page.on('console', (m) => void (m.type() === 'error' && errors.push(m.text())));
  page.on('pageerror', (e) => void errors.push(e.message));
});
test.afterEach(() => expect(errors).toEqual([]));

const rail = (view: Locator) => view.locator('.trail');
const ticks = (view: Locator) => view.locator('.trail .trtick');
const active = (view: Locator) => view.locator('.trail .trtick[data-active]');
const previous = (view: Locator) => view.getByRole('button', { name: 'Previous turn' });
const next = (view: Locator) => view.getByRole('button', { name: 'Next turn' });
const row = (view: Locator, text: string) => view.locator('.crow').filter({ has: view.page().getByText(text, { exact: true }) });
/** How far a row's top lies below the top of the transcript's view. */
const offset = (view: Locator, text: string) =>
  view.locator('.cscroll').evaluate((sc, want) => {
    const r = [...sc.querySelectorAll('.crow')].find((e) => e.querySelector('.ut')?.textContent === want);
    return r ? Math.round(r.getBoundingClientRect().top - sc.getBoundingClientRect().top) : null;
  }, text);
const box = async (l: Locator) => (await l.boundingBox())!;

async function open(page: Page, chatCore: { chat(label?: string): { id: string; file: string } }, records: unknown[], label = 'rail') {
  const s = chatCore.chat(label);
  append(s.file, records);
  await openChat(page, s.id);
  return { s, view: chat(page, s.id) };
}

test('hidden until a second turn, and on a pane of 440px or less', async ({ page, chatCore }) => {
  const { s, view } = await open(page, chatCore, [rec.user('only question'), rec.assistant('only answer')]);
  await expect(view.getByText('only answer')).toBeVisible();
  await expect(rail(view)).toHaveCount(0);
  append(s.file, rec.user('second question'));
  await expect(ticks(view)).toHaveCount(2);
  const style = await page.addStyleTag({ content: '.chat { right: auto !important; width: 440px !important; }' });
  await expect(rail(view)).toHaveCount(0);
  await style.evaluate((el) => (el.textContent = '.chat { right: auto !important; width: 441px !important; }'));
  await expect(ticks(view)).toHaveCount(2);
});

test('compact 6px pitch, centred in the gutter, clear of the text', async ({ page, chatCore }) => {
  const { view } = await open(page, chatCore, turns(4));
  await expect(ticks(view)).toHaveCount(4);
  const ys = await ticks(view).evaluateAll((els) => els.map((e) => e.getBoundingClientRect().top));
  expect(ys.slice(1).map((y, i) => y - ys[i])).toEqual([6, 6, 6]);
  const pane = await box(view.locator('.cscroll'));
  const nav = await box(rail(view));
  expect(pane.height).toBeGreaterThan(500);
  expect(nav.height).toBeLessThan(80);
  expect(Math.abs(nav.y + nav.height / 2 - (pane.y + pane.height / 2))).toBeLessThanOrEqual(1);
  expect(nav.x - pane.x).toBeLessThan(12);
  // Narrow panes are where the centred column leaves no gutter of its own.
  for (const width of [1200, 760, 470]) {
    await page.addStyleTag({ content: `.chat { right: auto !important; width: ${width}px !important; }` });
    await expect.poll(async () => Math.round((await box(view.locator('.cscroll'))).width)).toBe(width);
    await expect
      .poll(async () => {
        const right = (await box(rail(view))).x + (await box(rail(view))).width;
        const text = await view.locator('.crow .md').first().evaluate((e) => e.getBoundingClientRect().left);
        return Math.floor(text - right);
      }, { message: `text left of ${width}px pane` })
      .toBeGreaterThanOrEqual(4);
  }
});

test('hover and focus preview the message and its reply inside the pane; leaving and Esc hide it', async ({ page, chatCore }) => {
  const { view } = await open(page, chatCore, [...turns(3), rec.user('not answered yet')]);
  const card = view.locator('.trpop');
  await expect(ticks(view)).toHaveCount(4);
  await expect(card).toHaveCount(0);
  const inside = async () => {
    const [c, p] = [await box(card), await box(view)];
    expect(c.x).toBeGreaterThanOrEqual(p.x);
    expect(c.y).toBeGreaterThanOrEqual(p.y);
    expect(c.x + c.width).toBeLessThanOrEqual(p.x + p.width);
    expect(c.y + c.height).toBeLessThanOrEqual(p.y + p.height);
  };
  await ticks(view).nth(1).hover();
  await expect(card.locator('.trq')).toHaveText('question 2');
  await expect(card.locator('.tra')).toContainText('answer 2 with code paragraph 0 of reply 2.');
  await inside();
  await expect.poll(async () => (await box(ticks(view).nth(1).locator('span'))).width).toBe(15);
  await expect.poll(async () => (await box(ticks(view).nth(0).locator('span'))).width).toBe(11);
  await expect.poll(async () => (await box(ticks(view).nth(3).locator('span'))).width).toBeGreaterThanOrEqual(8);
  await ticks(view).nth(3).hover();
  await expect(card.locator('.trq')).toHaveText('not answered yet');
  await expect(card.locator('.tra')).toHaveCount(0);
  await view.locator('.cscroll').hover({ position: { x: 300, y: 40 } });
  await expect(card).toHaveCount(0);

  await ticks(view).nth(0).focus();
  await expect(card.locator('.trq')).toHaveText('question 1');
  await page.keyboard.press('Escape');
  await expect(card).toHaveCount(0);
  await ticks(view).nth(2).focus();
  await expect(card).toBeVisible();
  await ticks(view).nth(2).blur();
  await expect(card).toHaveCount(0);

  // A pane too short and narrow to hold the card beside its tick still holds it whole.
  await page.addStyleTag({ content: '.chat { right: auto !important; bottom: auto !important; width: 460px !important; height: 260px !important; }' });
  await expect(ticks(view).first()).toBeVisible();
  for (const i of [0, 3]) {
    await ticks(view).nth(i).hover();
    await expect(card).toBeVisible();
    await inside();
  }
});

test('an image-only message previews as "Image"', async ({ page, chatCore }) => {
  const image = rec.userImage('x');
  image.message.content = image.message.content.slice(1);
  const { view } = await open(page, chatCore, [rec.user('words'), rec.assistant('ok'), image]);
  await expect(ticks(view)).toHaveCount(2);
  await ticks(view).nth(1).hover();
  await expect(view.locator('.trpop .trq')).toHaveText('Image');
});

test('a tick and the arrows jump to a turn and mark it; the active tick follows scrolling', async ({ page, chatCore }) => {
  const { view } = await open(page, chatCore, turns(8));
  await expect(ticks(view)).toHaveCount(8);
  const activeIs = (n: number) => expect(active(view)).toHaveAttribute('aria-label', `Turn ${n}`);
  await activeIs(8);
  await expect(next(view)).toBeDisabled();

  await ticks(view).nth(2).click();
  await activeIs(3);
  await expect.poll(() => offset(view, 'question 3')).toBeLessThanOrEqual(20);
  expect(await offset(view, 'question 3')).toBeGreaterThanOrEqual(-1);
  await expect(row(view, 'question 3')).toHaveAttribute('data-hit', '');
  await expect(view.locator('.crow[data-hit]')).toHaveCount(0); // the mark is brief

  await previous(view).click();
  await activeIs(2);
  await expect.poll(() => offset(view, 'question 2')).toBeLessThanOrEqual(20);
  await expect(row(view, 'question 2')).toHaveAttribute('data-hit', '');
  await next(view).click();
  await activeIs(3);
  await expect.poll(() => offset(view, 'question 3')).toBeLessThanOrEqual(20);
  await previous(view).click();
  await previous(view).click();
  await activeIs(1);
  await expect(previous(view)).toBeDisabled();

  await view.locator('.cscroll').hover();
  await page.mouse.wheel(0, 40_000);
  await activeIs(8);
  await page.mouse.wheel(0, -40_000);
  await activeIs(1);
});

test('new output does not pull the view off a turn the rail jumped to', async ({ page, chatCore }) => {
  const { s, view } = await open(page, chatCore, turns(8));
  await ticks(view).nth(1).click();
  await expect.poll(() => offset(view, 'question 2')).toBeLessThanOrEqual(20);
  const at = await offset(view, 'question 2');
  append(s.file, rec.assistant('a late line'));
  await expect(view.getByRole('button', { name: /new/i })).toBeVisible();
  expect(await offset(view, 'question 2')).toBe(at);
});

test('a new message while following the end takes the active tick from a jumped-to turn', async ({ page, chatCore }) => {
  // Short turns at the end: the jump cannot bring one to the top, so the view stays at the end and the row in view.
  const short = [rec.user('short a'), rec.assistant('ok'), rec.user('short b'), rec.assistant('ok')];
  const { s, view } = await open(page, chatCore, [...turns(3), ...short]);
  await expect(ticks(view)).toHaveCount(5);
  await ticks(view).nth(3).click();
  await expect(active(view)).toHaveAttribute('aria-label', 'Turn 4');
  append(s.file, [rec.user('newest question'), rec.assistant('newest answer')]);
  await expect(ticks(view)).toHaveCount(6);
  await expect(view.getByText('newest answer')).toBeInViewport();
  await expect(active(view)).toHaveAttribute('aria-label', 'Turn 6');
});

test('arrow keys move along the ticks, and one tick takes Tab', async ({ page, chatCore }) => {
  const { view } = await open(page, chatCore, turns(3));
  await expect(ticks(view)).toHaveCount(3);
  await expect(view.locator('.trail .trtick[tabindex="0"]')).toHaveCount(1);
  await ticks(view).nth(2).focus();
  await page.keyboard.press('ArrowUp');
  await expect(ticks(view).nth(1)).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(ticks(view).nth(2)).toBeFocused();
  await ticks(view).nth(0).focus();
  await page.keyboard.press('Enter');
  await expect(active(view)).toHaveAttribute('aria-label', 'Turn 1');
});

test('the previous arrow at the oldest loaded turn loads earlier history', async ({ page, chatCore }) => {
  // A page holds 2 MiB. The newest one starts inside a long turn, so the oldest loaded message sits far enough down that
  // jumping to it does not itself reach the zone near the top that loads older pages.
  const long = Array.from({ length: 100 }, (_, i) => rec.assistant(`step ${i}\n\n${'a long line of work. '.repeat(1200)}`));
  let asked = 0;
  page.on('websocket', (ws) => ws.on('framesent', (f) => void (String(f.payload).includes('"before"') && asked++)));
  const { view } = await open(page, chatCore, [rec.user('ancient question'), ...long, ...turns(2)]);
  await expect(ticks(view)).toHaveCount(2);
  await ticks(view).nth(0).click();
  await expect.poll(() => offset(view, 'question 1')).toBeLessThanOrEqual(20);
  expect(asked).toBe(0);
  await expect(previous(view)).toBeEnabled();
  await previous(view).click();
  await expect.poll(() => asked).toBe(1);
  await expect(ticks(view)).toHaveCount(3);
  await previous(view).click();
  await expect.poll(() => offset(view, 'ancient question')).toBeLessThanOrEqual(20);
  await expect(previous(view)).toBeDisabled();
});

test('a long conversation draws a sliding slice of at most 28 ticks, 32 on a tall pane', async ({ page, chatCore }) => {
  const { view } = await open(page, chatCore, turns(45));
  await expect(ticks(view)).toHaveCount(28);
  const labels = () => ticks(view).evaluateAll((els) => els.map((e) => e.getAttribute('aria-label')));
  expect((await labels())[0]).toBe('Turn 18');
  expect((await labels())[27]).toBe('Turn 45');
  // Walking back past the middle of the slice moves the slice one turn per step, the active tick staying centred.
  for (let i = 0; i < 16; i++) await previous(view).click();
  await expect(active(view)).toHaveAttribute('aria-label', 'Turn 29');
  expect((await labels())[0]).toBe('Turn 15');
  await previous(view).click();
  await expect(ticks(view).first()).toHaveAttribute('aria-label', 'Turn 14');
  await next(view).click();
  await expect(ticks(view).first()).toHaveAttribute('aria-label', 'Turn 15');
  await expect(ticks(view)).toHaveCount(28);

  await page.setViewportSize({ width: 1440, height: 1400 });
  await expect(ticks(view)).toHaveCount(32);
  // The rows drawn by the growth are still being measured: shrinking in the same moment, after scrolling up, makes WebKit
  // report a ResizeObserver loop in the chat list, with or without the rail.
  await page.waitForTimeout(500);
  await page.setViewportSize({ width: 1440, height: 560 });
  await expect.poll(() => ticks(view).count()).toBeLessThan(28);
  expect(await ticks(view).count()).toBeGreaterThanOrEqual(12);
});

test('a long chat\'s slice stays still while the pointer is over the rail or a tick has keyboard focus', async ({ page, chatCore }) => {
  const { view } = await open(page, chatCore, turns(45));
  await expect(ticks(view)).toHaveCount(28);
  const first = () => expect(ticks(view).first());
  const activeIs = (n: number) => expect(active(view)).toHaveAttribute('aria-label', `Turn ${n}`);
  await first().toHaveAttribute('aria-label', 'Turn 18');

  // Keyboard: ArrowUp walks to Turn 21 and Enter jumps there.
  await ticks(view).nth(4).focus();
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('Enter');
  await activeIs(21);
  await expect.poll(() => offset(view, 'question 21')).toBeLessThanOrEqual(20);
  await first().toHaveAttribute('aria-label', 'Turn 18');
  await expect(ticks(view).nth(3)).toBeFocused();
  await ticks(view).nth(3).blur();
  await first().toHaveAttribute('aria-label', 'Turn 7');

  // Pointer: the clicked tick stays under it, so the preview still shows the same turn.
  await ticks(view).nth(3).hover();
  await ticks(view).nth(3).click();
  await activeIs(10);
  await expect.poll(() => offset(view, 'question 10')).toBeLessThanOrEqual(20);
  await first().toHaveAttribute('aria-label', 'Turn 7');
  await expect(view.locator('.trpop .trq')).toHaveText('question 10');
  // The arrows still move the slice one turn per press.
  await previous(view).click();
  await activeIs(9);
  await first().toHaveAttribute('aria-label', 'Turn 6');
  await next(view).click();
  await next(view).click();
  await activeIs(11);
  await first().toHaveAttribute('aria-label', 'Turn 8');
  await ticks(view).nth(0).hover();
  await ticks(view).nth(0).click();
  await first().toHaveAttribute('aria-label', 'Turn 8');
  await view.locator('.cscroll').hover({ position: { x: 300, y: 40 } });
  await first().toHaveAttribute('aria-label', 'Turn 1');
});

test('a held slice that the active turn has left still has one tick that takes Tab', async ({ page, chatCore }) => {
  const { view } = await open(page, chatCore, turns(45));
  await expect(ticks(view)).toHaveCount(28);
  await expect(active(view)).toHaveAttribute('aria-label', 'Turn 45');
  await expect.poll(() => view.locator('.cscroll').evaluate((sc) => sc.scrollTop)).toBeGreaterThan(0);
  await rail(view).hover();
  await view.locator('.cscroll').evaluate((sc) => (sc.scrollTop = 0));
  await expect(active(view)).toHaveCount(0);
  await expect(view.locator('.trail .trtick[tabindex="0"]')).toHaveCount(1);
  await expect(ticks(view).first()).toHaveAttribute('tabindex', '0');
});

test('a turn that waits for your answer has an orange tick', async ({ page, chatCore }) => {
  await patch(page, { asks: 'waiting' });
  const { view } = await open(page, chatCore, turns(2), 'asks');
  const you = view.locator('.trail .trtick[data-you]');
  await expect(you).toHaveCount(1);
  await expect(you).toHaveAttribute('aria-label', 'Turn 2');
  const got = await you.locator('span').evaluate((el) => {
    const probe = document.body.appendChild(document.createElement('i'));
    probe.style.background = 'var(--light-you)';
    const out = [getComputedStyle(el).backgroundColor, getComputedStyle(probe).backgroundColor, el.getBoundingClientRect().width];
    probe.remove();
    return out;
  });
  expect(got[0]).toBe(got[1]);
  expect(got[2]).toBe(9);
});
