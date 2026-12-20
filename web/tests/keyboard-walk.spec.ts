// Accessibility check "every main screen works with the keyboard only": one walk each of chat, the Board, Home and Bots. After
// the page loads, the only input is keyboard.press and keyboard.type: a key the product binds, arrows, Tab, Enter and
// Escape, else a hint label (the prefix, f, then the letters on the control). The page counts every pointer event and
// each walk ends on a count of 0; the last test reads this file for a call that would use the pointer or set focus.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { openWindow, REPO } from './fixtures';
import { busyShell } from './fixtures/board/coord';
import { append, chat, expect, rec, test } from './fixtures/chat/harness';
import { mates, sessions, tokenClaude } from './leader-990';

type Seams = { __pointer: number; __hintTargets: { el?: Element; label: string }[] };

/** Before the load: the page counts every pointer press, touch and wheel turn it gets. */
const countPointer = (page: Page) =>
  page.addInitScript(() => {
    const w = window as unknown as Seams;
    w.__pointer = 0;
    for (const type of ['pointerdown', 'mousedown', 'touchstart', 'wheel']) window.addEventListener(type, () => w.__pointer++, true);
  });
const pointer = (page: Page) => page.evaluate(() => (window as unknown as Seams).__pointer);

/** A key after the prefix. */
const prefix = async (page: Page, code: string) => {
  await page.keyboard.press('Control+Space');
  await page.keyboard.press(code);
};
/** A label letter's QWERTY key code. */
const codeOf = (k: string) => (/\d/.test(k) ? `Digit${k}` : `Key${k.toUpperCase()}`);
/** Picks a control by its hint label (the suite's seam in Hints.tsx says which label names which element). */
async function hintPick(page: Page, target: Locator) {
  await prefix(page, 'KeyF');
  await expect(page.locator('.hint').first()).toBeVisible();
  const label = await target.evaluate((el) => (window as unknown as Seams).__hintTargets.find((h) => h.el === el)?.label ?? '');
  expect(label, 'the control has a hint label').not.toBe('');
  for (const k of label) await page.keyboard.press(codeOf(k));
  await expect(page.locator('.hint')).toHaveCount(0);
}
/** Presses `key` until `at` holds the focused element (40 presses at most), expects it, and returns how many presses it took. */
async function pressUntil(page: Page, key: string, at: string) {
  const focused = page.locator(`:is(${at}):focus`);
  let i = 0;
  for (; i < 40 && !(await focused.count()); i++) await page.keyboard.press(key);
  await expect(focused).toHaveCount(1);
  return i;
}
/** A step a user would take: at most this many presses of one key to reach a control. */
const FEW = 14;
const inside = (sel: string) => `${sel} *`;

test('keyboard_walk_chat: tabs by number, a message typed and sent, the view cycled, the other session opened from the tree, where its composer takes the typing', async ({ page, chatCore }) => {
  const a = chatCore.chat('a', true, true, 'p'); // worktree sessions: each has a row in the tree
  const b = chatCore.chat('b', true, true, 'p');
  for (const x of [a, b]) append(x.file, rec.user('hello'), rec.assistant('Hi.'), rec.end());
  await countPointer(page);
  await page.goto('/');
  await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await expect(page.locator('.tab')).toHaveCount(2);
  const box = page.locator('#composer');

  // C1: the tabs by their number; the session that shows takes the composer.
  await page.keyboard.press('Meta+Digit1');
  await expect(page.locator('.tab').first()).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('Meta+Digit2');
  await expect(page.locator('.tab').nth(1)).toHaveAttribute('aria-selected', 'true');
  const s = (await page.locator('.tab').nth(1).getAttribute('data-tab'))!;
  const other = s === a.id ? b.id : a.id;
  await expect(chat(page, s).locator('.clist')).toHaveAttribute('aria-busy', 'false');
  await expect(box).toBeFocused();

  // C2: type and send; the agent's terminal got the line.
  await page.keyboard.type('walk one');
  await expect(box).toHaveValue('walk one');
  await page.keyboard.press('Enter');
  await expect(box).toHaveValue('');
  await expect.poll(() => chatCore.read(s)).toContain('walk one');

  // C3: the view of the transcript changes by its key.
  const view = chat(page, s).locator('.cview button');
  const before = (await view.getAttribute('aria-label'))!;
  await page.keyboard.press('Control+KeyO');
  await expect(view).not.toHaveAttribute('aria-label', before);

  // C4: into the tree (the key lands on the shown session's row), from the first row down to the other session's row, Enter opens it.
  await prefix(page, 'KeyE');
  await expect(page.locator(`:is(${inside('.tree')}):focus`)).toHaveCount(1);
  await page.keyboard.press('Home');
  expect(await pressUntil(page, 'ArrowDown', `.tree button.row.wt2[data-menu-session="${other}"]`)).toBeLessThanOrEqual(FEW);
  await page.keyboard.press('Enter');
  await expect(page.locator(`.tab[data-tab="${other}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(chat(page, other).locator('.clist')).toHaveAttribute('aria-busy', 'false');

  // C5: the session opened with Enter takes the composer, so the next keys are its text.
  await expect(box).toBeFocused();
  await page.keyboard.type('walk two');
  await expect(box).toHaveValue('walk two');
  expect(await pointer(page)).toBe(0);
});

test('keyboard_walk_board: the Board opens by its key, Tab reaches a card, Enter opens its detail, Escape closes the detail and then the Board', async ({ app, core, browserName }) => {
  const p = core.project('demo');
  busyShell(core, p, 'one');
  busyShell(core, p, 'two');
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode')); // the view a user gets: the watch view
  await countPointer(app);
  await openWindow(app);

  // B1
  await prefix(app, 'KeyK');
  const board = app.locator('.ovl .board');
  await expect(board).toBeVisible();
  await expect(board.locator('.wcard').first()).toBeVisible();

  // B2: WebKit's plain Tab skips buttons unless Full Keyboard Access is on; Option+Tab walks every control.
  expect(await pressUntil(app, browserName === 'webkit' ? 'Alt+Tab' : 'Tab', '.wcard')).toBeLessThanOrEqual(FEW);
  const card = app.locator(`.wcard[data-card="${await app.locator('.wcard:focus').getAttribute('data-card')}"]`);
  await app.keyboard.press('Enter');
  await expect(app.locator('.wdetail')).toBeVisible();
  await expect(card).toHaveAttribute('aria-expanded', 'true');

  // B3
  await app.keyboard.press('Escape');
  await expect(app.locator('.wdetail')).toHaveCount(0);
  await expect(board).toBeVisible();

  // B4
  await app.keyboard.press('Escape');
  await expect(app.locator('.ovl')).toHaveCount(0);
  expect(await pointer(app)).toBe(0);
});

test('keyboard_walk_home: the Home lead opens from the tree, its Team view by a hint label, the parts by arrows, a room line typed and sent, the composer by its key', async ({ app, core }) => {
  test.setTimeout(120_000);
  tokenClaude(core);
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox' },
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
  ]);
  await countPointer(app);
  await openWindow(app, {}, core);

  // H1: into the tree, Home to its first row, down to the lead's row, Enter starts its seat.
  await prefix(app, 'KeyE');
  await expect(app.locator(`:is(${inside('.tree')}):focus`)).toHaveCount(1);
  await app.keyboard.press('Home');
  expect(await pressUntil(app, 'ArrowDown', inside('.home-mate[data-mate="mate-chief"]'))).toBeLessThanOrEqual(FEW);
  await app.keyboard.press('Enter');
  let chief = '';
  await expect.poll(() => (chief = sessions(core).find((x) => x.teammate === 'mate-chief' && x.state === 'running')?.id ?? ''), { timeout: 15_000 }).not.toBe('');
  await expect(app.locator(`.tab[data-tab="${chief}"]`)).toHaveAttribute('aria-selected', 'true');

  // H2: the lead's header chip opens the Team view.
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toBeVisible();
  await hintPick(app, chip);
  const view = app.locator('.sbar[data-widget="team"] .teamv');
  await expect(view).toBeVisible();
  const tabs = view.locator('[role="tab"]');
  await expect(tabs).toHaveText(['Projects', 'Bots', 'Room']);
  // Opening the view moves focus to its selected tab a frame later (focusTeam); the next keys wait for that move.
  await expect(view.locator('[role="tab"][aria-selected="true"]')).toBeFocused();

  // H3: the parts by arrows, with the wrap at both ends.
  const part = (name: string) => view.getByRole('tab', { name });
  const shown = async (name: string) => {
    await expect(part(name)).toHaveAttribute('aria-selected', 'true');
    await expect(part(name)).toBeFocused();
  };
  await hintPick(app, view.locator('[role="tab"][aria-selected="true"]'));
  await app.keyboard.press('ArrowRight');
  await shown('Bots');
  await expect(view.locator('[data-part="assistants"]')).toBeVisible();
  await app.keyboard.press('ArrowRight');
  await shown('Room');
  await app.keyboard.press('ArrowRight');
  await shown('Projects');
  await app.keyboard.press('ArrowLeft');
  await shown('Room');
  // The chip again, with the view open: Room stays the shown part and its tab keeps focus. The chip's focus move comes a
  // frame later; a frame asked for after the pick runs after it (frames run in the order they were asked for).
  await hintPick(app, chip);
  await app.evaluate(() => new Promise<void>((r) => requestAnimationFrame(() => r())));
  await expect(view.locator('.teamv-room')).toBeVisible();
  await shown('Room');

  // H4: a line typed into the room and sent with Enter.
  const line = view.locator('.room-composer input');
  await hintPick(app, line);
  await expect(line).toBeFocused();
  await app.keyboard.type('walk line');
  await app.keyboard.press('Enter');
  await expect(line).toHaveValue('');
  await expect(view.locator('.room-chat')).toContainText('walk line');

  // H5: back to the composer by its key.
  await prefix(app, 'KeyI');
  await expect(app.locator('.cbox textarea').filter({ visible: true }).first()).toBeFocused();
  expect(await pointer(app)).toBe(0);
});

test('keyboard_walk_bots: the Bots view opens from the palette, Tab reaches a bot, Enter opens its page, its SOUL is edited and saved, the back button and Escape leave', async ({ app, core, browserName }) => {
  core.shell(core.project('alpha'), 'a1');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox' },
  ]);
  await countPointer(app);
  await openWindow(app, {}, core);
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab'; // as in the Board walk

  // T1: the palette by its key, the command by its name, Enter.
  await app.keyboard.press('Meta+KeyK');
  const search = app.getByRole('combobox', { name: 'Command palette search' });
  await expect(search).toBeFocused();
  await app.keyboard.type('Open Bots');
  await expect(search).toHaveValue('Open Bots');
  await expect(app.getByRole('option', { selected: true })).toContainText('Open Bots');
  await app.keyboard.press('Enter');
  const view = app.getByRole('dialog', { name: 'Bots' });
  await expect(view.locator('.bot-row')).toHaveCount(2);

  // T2: Tab to the second bot's row.
  expect(await pressUntil(app, tab, '.bot-row[data-bot="mate-inbox"]')).toBeLessThanOrEqual(FEW);

  // T3: Enter opens the bot's page; its heading takes focus (the row that had it is gone).
  await app.keyboard.press('Enter');
  const bot = view.locator('[data-bot-page="mate-inbox"]');
  await expect(bot.locator('h2')).toContainText('Inbox');
  await expect(bot.locator('h2')).toBeFocused();

  // The tablist takes one Tab stop. Arrows reach both views and move focus with selection.
  const toProfile = await pressUntil(app, tab, '[data-bot-tab="profile"]');
  for (const [key, target] of [['ArrowRight', 'memory'], ['ArrowLeft', 'profile']] as const) {
    await app.keyboard.press(key);
    const selected = bot.locator(`[data-bot-tab="${target}"]`);
    await expect(selected).toBeFocused();
    await expect(selected).toHaveAttribute('aria-selected', 'true');
  }

  // T4: its SOUL, the page's own field: Tab to Edit, Enter, the field takes the typing, Tab to Save, Enter.
  await expect(bot.locator('[data-soul-edit]')).toBeVisible(); // it shows once the page has read the SOUL
  expect(toProfile + (await pressUntil(app, tab, '[data-soul-edit]'))).toBeLessThanOrEqual(FEW);
  await app.keyboard.press('Enter');
  const soul = bot.locator('[data-bot-soul] textarea');
  await expect(soul).toBeFocused();
  await app.keyboard.type('walk soul');
  await expect(soul).toHaveValue(/walk soul/);
  expect(await pressUntil(app, tab, '[data-bot-soul] button[type="submit"]')).toBeLessThanOrEqual(FEW);
  await app.keyboard.press('Enter');
  await expect(soul).toHaveCount(0);
  await expect(bot.locator('pre.bot-soul')).toContainText('walk soul');
  await expect(bot.locator('[data-soul-edit]')).toBeFocused(); // Edit, back in the form's place, holds focus
  // Edit again, then Cancel: as after Save, Edit holds focus.
  await app.keyboard.press('Enter');
  await expect(soul).toBeFocused();
  expect(await pressUntil(app, tab, '[data-bot-soul] .bot-acts button[type="button"]')).toBeLessThanOrEqual(FEW);
  await app.keyboard.press('Enter');
  await expect(soul).toHaveCount(0);
  await expect(bot.locator('[data-soul-edit]')).toBeFocused();

  // T5: back to every bot by the page's back button (the shorter way, backwards), then Escape closes the view.
  expect(await pressUntil(app, `Shift+${tab}`, '.bot-back')).toBeLessThanOrEqual(FEW);
  await app.keyboard.press('Enter');
  await expect(bot).toHaveCount(0);
  await expect(view.locator('.bot-row')).toHaveCount(2);
  await expect(view.locator('.bot-row[data-bot="mate-inbox"]')).toBeFocused(); // the row of the bot that was open

  // T6: the list's last fold (Memory, after Models and limits) by Tab; Enter opens it.
  const fold = view.locator('[data-bots-memory]');
  expect(await pressUntil(app, tab, '[data-bots-memory] > summary')).toBeLessThanOrEqual(FEW);
  await app.keyboard.press('Enter');
  await expect(fold.locator('[role="region"]')).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(app.locator('.ovl')).toHaveCount(0);
  expect(await pointer(app)).toBe(0);
});

test('keyboard_walk_source: this file imports only known names, names no call that uses the pointer or sets focus, and sends no key press to a locator', () => {
  const source = fs.readFileSync(path.join(REPO, 'web/tests/keyboard-walk.spec.ts'), 'utf8');
  // A new import could click or focus for the walk: every imported name is one of these.
  const lines = [...source.matchAll(/^import\b([^;]*?)\sfrom\s/gms)];
  expect(lines.length, 'every import line has a from').toBe(source.match(/^import\b/gm)!.length);
  const imports = lines.flatMap((m) => m[1].split(/[\s,{}]+/).filter((n) => n && n !== 'type'));
  expect(imports.sort()).toEqual(['fs', 'path', 'Locator', 'Page', 'openWindow', 'REPO', 'busyShell', 'append', 'chat', 'expect', 'rec', 'test', 'mates', 'sessions', 'tokenClaude'].sort());
  // Built from parts so this file does not contain the names it hunts for.
  const names = ['click', 'dblclick', 'hover', 'tap', 'focus', 'fill', 'check', 'selectOption', 'dragTo', 'clear', 'selectText', 'blur', 'setInputFiles', 'uncheck', 'setChecked'];
  // No fixture helper that clicks (the chat, seat, team and Board openers, the composer's show).
  const helpers = [...['Chat', 'Seat', 'Team', 'Board'].map((n) => `open${n}`), `show${'Composer'}`];
  const banned = [...names.map((n) => `.${n}(`), `.${'mouse'}`, `dispatch${'Event'}`, `${'import'}(`, `${'require'}(`, ...helpers];
  expect(banned.filter((b) => source.includes(b))).toEqual([]);
  // A key press sent to a locator focuses it by script first: every press and every typed word goes to the keyboard.
  expect(source.match(/(?<!keyboard)\.(press|type|pressSequentially)\(/g)).toBeNull();
});
