// The Inspector as a card beside the chat: its pin only changes how the open side bar is drawn, and only while one chat
// stands alone in front with room for its text. In every other state it is the side bar as always. The element stays the
// same one, so a draft, the focus and the scrolled place cannot be lost at the change.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import type { AskView } from '../src/types';
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';
import { byPalette, seed } from './inspector-seed';

const bar = (page: Page) => page.locator('.sbar[data-widget="inspector"]');
const card = (page: Page) => page.locator('.sbar[data-widget="inspector"][data-card]');
const FLOAT = 'Float beside the chat';
const DOCK = 'Dock again';
const WIDE = { width: 1440, height: 900 };
const box = async (l: Locator) => (await l.boundingBox())!;
/** Ends the layout edit; the form of a project script has a Cancel too. */
const cancel = (page: Page) => page.getByRole('toolbar', { name: 'Layout edit' }).getByRole('button', { name: 'Cancel', exact: true });
const icon = (page: Page, id: string) => page.locator(`[data-icon="${id}"] .ai`);
const saved = (page: Page) => page.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features?.['inspector.float'] ?? null);

async function float(page: Page, id: string) {
  const w = await byPalette(page, id);
  await w.getByRole('button', { name: FLOAT }).click();
  await expect(card(page)).toBeVisible();
}
/** Marks the Inspector's element: one that is made new does not have the mark. */
const mark = (page: Page) => page.locator('.insp').evaluate((el) => void (el.dataset.same = 'yes'));
const same = (page: Page) => expect(page.locator('.insp')).toHaveAttribute('data-same', 'yes');
/** The side bar as always: no card, and nothing of the page's middle under it. */
async function sideBar(page: Page) {
  await expect(bar(page)).toBeVisible();
  await expect(card(page)).toHaveCount(0);
  const b = await box(bar(page));
  const mid = await box(page.locator('.body > .layout'));
  expect(mid.x + mid.width).toBeLessThanOrEqual(b.x + 1);
}
/** Types a script and leaves it unsent; the Inspector is locked, so another page in front does not change its session. */
async function draft(page: Page, name: string) {
  await bar(page).getByRole('button', { name: `Keep showing ${name}` }).click();
  await bar(page).getByRole('button', { name: 'Add project script' }).click();
  await bar(page).getByRole('textbox', { name: 'Name' }).fill('check');
  await mark(page);
}
async function drafted(page: Page) {
  await expect(bar(page).getByRole('textbox', { name: 'Name' })).toHaveValue('check');
  await same(page);
}
async function openFile(page: Page, s: { id: string; cwd: string }) {
  fs.writeFileSync(path.join(s.cwd, 'notes.md'), '# Notes\n');
  await page.evaluate(([root, file]) => window.dispatchEvent(new CustomEvent('nunchiro:files.open', { detail: { root, path: file } })), [s.id, 'notes.md']);
  await expect(page.locator('.fview:visible .fv-bar')).toBeVisible();
}
const split = (page: Page, host: string, other: string) =>
  page.addInitScript(([h, o]) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [h]: [{ id: 'mx', side: 'right', what: `session:${o}` }] })), [host, other]);

test('the_pin_draws_the_side_bar_as_a_card_and_back', async ({ page, chatCore }) => {
  const s = chatCore.chat('pin');
  append(s.file, rec.user('A question'), rec.assistant('word '.repeat(400)));
  await seed(page);
  await byPalette(page, s.id);
  await mark(page);
  await bar(page).getByRole('button', { name: FLOAT }).click();
  await expect(card(page)).toBeVisible();
  await expect(card(page)).not.toHaveCSS('border-top-left-radius', '0px');
  const c = await box(card(page));
  for (const part of [chat(page, s.id), page.locator('.composer')]) {
    const b = await box(part);
    expect(b.x + b.width).toBeLessThanOrEqual(c.x);
  }
  await expect(page.locator('.insp')).toHaveCount(1);
  await expect.poll(() => saved(page)).toBe(true);
  await card(page).getByRole('button', { name: DOCK }).click();
  await sideBar(page);
  await same(page);
  await expect.poll(() => saved(page)).toBe(false);
});

test('the_card_is_320_wide_or_as_wide_as_a_wider_side_bar_and_stores_no_width', async ({ page, chatCore }) => {
  const s = chatCore.chat('width');
  await seed(page);
  await byPalette(page, s.id);
  const width = async () => Math.round((await box(bar(page))).width);
  const pin = async (name: string) => {
    await bar(page).getByRole('button', { name }).click();
    await expect(bar(page).getByRole('button', { name: name === FLOAT ? DOCK : FLOAT })).toBeVisible();
  };
  const docked = await width();
  expect(docked).toBeLessThan(320);
  await pin(FLOAT);
  await expect.poll(width).toBe(320);
  await pin(DOCK);
  await expect.poll(width).toBe(docked);
  await bar(page).getByRole('separator').focus();
  await expect(async () => {
    await page.keyboard.press('ArrowLeft');
    expect(await width()).toBeGreaterThan(330);
  }).toPass({ intervals: [50] });
  const wide = await width();
  await pin(FLOAT);
  await expect(card(page)).toBeVisible();
  expect(await width()).toBe(wide);
});

test('the_least_width_of_the_card_is_never_stored_for_the_side_bar', async ({ page, chatCore }) => {
  const s = chatCore.chat('least');
  await seed(page);
  await byPalette(page, s.id);
  const width = async () => Math.round((await box(bar(page))).width);
  const stored = () => page.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').bars?.widgetW?.inspector ?? null);
  const docked = await width();
  const before = await stored();
  await bar(page).getByRole('button', { name: FLOAT }).click();
  await expect(card(page)).toBeVisible();
  await expect.poll(width).toBe(320);
  const edge = bar(page).getByRole('separator');
  /** Drags the edge by each step in turn; to the right the card gets narrower. */
  const drag = async (...steps: number[]) => {
    const e = await box(edge);
    const [x, y] = [e.x + e.width / 2, e.y + e.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    for (const dx of steps) await page.mouse.move(x + dx, y, { steps: 3 });
    await page.mouse.up();
    await page.waitForTimeout(100); // time for a width that must not be stored
  };
  await drag(30);
  expect([await width(), await stored()], 'a drag to narrower').toEqual([320, before]);
  await edge.focus();
  await page.keyboard.press('ArrowRight');
  await page.waitForTimeout(100);
  expect([await width(), await stored()], 'a key step to narrower').toEqual([320, before]);
  await drag(-60, 30); // wider, and back again before the button goes up
  await expect.poll(width).toBe(320);
  await bar(page).getByRole('button', { name: DOCK }).click();
  await expect(card(page)).toHaveCount(0);
  await expect.poll(width).toBe(docked);
  // A width that the user chose is stored, and a wider card can go back to its least width.
  await bar(page).getByRole('button', { name: FLOAT }).click();
  await expect(card(page)).toBeVisible();
  await drag(-60);
  await expect.poll(width).toBe(380);
  await expect.poll(stored).toBe(380);
  await drag(90);
  await expect.poll(width).toBe(320);
});

test('beside_another_zone_of_the_layout_the_inspector_is_the_side_bar', async ({ page, chatCore }) => {
  const s = chatCore.chat('zones');
  await seed(page);
  await page.setViewportSize({ width: 2200, height: 900 });
  await float(page, s.id);
  const edit = page.getByRole('toolbar', { name: 'Layout edit' });
  const preset = async (name: string) => {
    await icon(page, 'layout').click();
    await edit.getByRole('button', { name: /^Presets/ }).click();
    await page.getByRole('menu', { name: 'Presets' }).getByRole('menuitemradio', { name }).click();
    await edit.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(edit).toHaveCount(0);
    if (!(await bar(page).count())) await icon(page, 'inspector').click(); // a preset has its own open widgets
    await expect(bar(page)).toBeVisible();
  };
  await preset('Review');
  await expect(page.locator('.lz[data-zone-id="diff"]')).toBeVisible();
  await sideBar(page);
  expect((await box(page.locator('.sview'))).width).toBeGreaterThan(604 + 82); // the card, 82 px wider, has its room: the room is not the reason
  await preset('Default');
  await expect(page.locator('.lz[data-zone-id="diff"]')).toHaveCount(0);
  await expect(card(page)).toBeVisible();
});

test('a_card_that_a_narrow_window_folds_stays_folded', async ({ page, chatCore }) => {
  const s = chatCore.chat('folds');
  await seed(page);
  await page.setViewportSize({ width: 2200, height: 900 });
  await float(page, s.id);
  // The chat keeps 80 columns of the terminal's text. A width of the chat at which the card folds for that, and at which a
  // count of the card without its margin (320 of 332 px) finds room for it again.
  const at = await page.evaluate(() => {
    const key = 'nunchiro.settings.v1';
    const settings = JSON.parse(localStorage.getItem(key)!);
    const ctx = document.createElement('canvas').getContext('2d')!;
    for (let size = 13; size < 20; size++) {
      ctx.font = `${size}px ${settings.termFont}`;
      const cell = ctx.measureText('W').width;
      for (let chat = Math.max(604, Math.ceil(80 * cell - 12)); chat < 80 * cell; chat++)
        if ((Math.floor((chat + 332) / cell) - 81) * cell >= 320) {
          localStorage.setItem(key, JSON.stringify({ ...settings, termFontSize: size }));
          return { chat, cell };
        }
    }
    return null;
  });
  expect(at).not.toBeNull();
  await page.reload();
  await expect(card(page)).toBeVisible();
  // Opened again, the tree is the newest: the Inspector folds first.
  await icon(page, 'tree').click();
  await expect(page.locator('.sbar.l')).toHaveCount(0);
  await icon(page, 'tree').click();
  await expect(page.locator('.sbar.l')).toBeVisible();
  const rest = 2200 - (await box(page.locator('.sview'))).width;
  /** How often the Inspector folds or unfolds in the second after the window got this width. */
  const folds = async (width: number) => {
    const count = page.evaluate(
      () =>
        new Promise<number>((done) => {
          const folded = () => !!document.querySelector('.sbar[data-widget="inspector"][data-folded]');
          let [n, was, end] = [0, folded(), 0];
          const wide = window.innerWidth;
          const frame = (now: number) => {
            if (!end && window.innerWidth !== wide) end = now + 1000;
            const is = folded();
            if (is !== was) (n++, (was = is));
            if (end && now > end) done(n);
            else requestAnimationFrame(frame);
          };
          requestAnimationFrame(frame);
        }),
    );
    await page.setViewportSize({ width, height: 900 });
    return count;
  };
  expect(await folds(Math.round(rest + at!.chat))).toBe(1);
  await expect(bar(page)).toBeHidden();
  expect(await folds(Math.round(rest + at!.chat + 3 * at!.cell + 2)), 'with more room it comes back once').toBe(1);
  await expect(card(page)).toBeVisible();
});

test('the_card_stands_below_the_header_of_the_chat_with_its_lines_from_edge_to_edge', async ({ page, chatCore }) => {
  const s = chatCore.chat('place');
  await seed(page);
  await float(page, s.id);
  const c = await box(card(page));
  const head = await box(page.locator('.shead'));
  expect(Math.round(c.y - head.y - head.height)).toBe(12);
  const part = await box(bar(page).locator('.insp-block').first());
  expect([Math.round(part.x - c.x), Math.round(c.x + c.width - part.x - part.width)]).toEqual([1, 1]); // the border of the card
  const top = await box(bar(page).locator('.insp-target'));
  expect(Math.round(top.x - c.x)).toBe(9);
  const handle = await box(bar(page).getByRole('separator'));
  expect(handle.x + handle.width).toBeLessThanOrEqual(top.x); // no control lies under the resize handle
});

test('the_card_has_the_measures_of_its_drawing', async ({ page, chatCore }) => {
  const s = chatCore.chat('measures');
  // The state of the drawing has a second line: "3 workers running, 1 needs you".
  const working = { working: true, waiting: false, failed: false, stale: false, last_activity: 0, working_since: Date.now() };
  await seed(page, { children: [{ id: 'c1', label: 'child-one', state: 'need' }], patch: { pending: [], attention: working, children: { running: 3, needs_you: 1, failed: 0 } } as never });
  await float(page, s.id);
  const w = bar(page);
  await expect(w.getByText('child-one', { exact: true })).toBeVisible();
  await expect(w.locator('.insp-state small')).toBeVisible();
  const c = await box(card(page));
  const near = async (l: Locator, of: 'x' | 'y') => (await box(l))[of] - c[of];
  // The words of a row, of a child and of the state start at 37, 43 and 43 px inside the border.
  expect([await near(w.locator('.insp-git .insp-grow').first(), 'x'), await near(w.locator('.lrow-n'), 'x'), await near(w.locator('.insp-state-t'), 'x')].map(Math.round)).toEqual([38, 44, 44]);
  await expect(w.locator('.insp-path')).toHaveCSS('padding-left', '29px');
  expect(Math.round(await near(w.locator('.insp-state'), 'y'))).toBe(43);
  expect(Math.abs((await box(w.locator('.insp-state'))).height - 51.5)).toBeLessThan(1);
  expect(Math.abs((await near(w.locator('.insp-loc'), 'y')) - 102.5)).toBeLessThan(1);
  // The real logos fill their whole box; the drawing's signs fill 12 of 16 px.
  for (const [sign, px] of [['.insp-state svg', 16], ['.lrow svg', 12], ['.insp-tbtn[aria-pressed="false"] svg', 14], ['.insp-tbtn[aria-pressed="true"] svg', 14]] as const) expect((await box(w.locator(sign).first())).width, sign).toBe(px);
  const style = (l: Locator) => l.evaluate((el) => [getComputedStyle(el).fontSize, getComputedStyle(el).fontWeight]);
  expect(await style(w.locator('.insp-title').first())).toEqual(['13px', '700']);
  for (const small of ['.insp-path', '.insp-count', '.rslot-t', '.insp-add-n']) expect((await style(w.locator(small).first()))[0], small).toBe('11.5px');
});

test('the_machine_badge_of_a_worker_is_small_and_quiet_and_leaves_room_for_the_role', async ({ page, chatCore }) => {
  const s = chatCore.chat('badge');
  await seed(page, { machines: ['macbook'], team: [{ id: 'b', name: 'builder' }], children: [{ id: 'c1', label: 'child-one', machine: 'macbook', teammate: 'b' }, { id: 'c2', label: 'suggestion-colour', machine: 'macbook', teammate: 'b' }] });
  await float(page, s.id);
  const row = (name: string) => bar(page).locator('.lrow', { hasText: name });
  const css = (l: Locator) => l.evaluate((el) => [getComputedStyle(el).fontSize, getComputedStyle(el).color]);
  const role = row('child-one').locator('.lrow-role');
  await expect(role).toBeVisible();
  expect(await css(row('child-one').locator('.mach-pill'))).toEqual(['10.5px', (await css(role))[1]]);
  const font = (l: Locator) => l.evaluate((el) => getComputedStyle(el).fontFamily);
  expect(await font(row('child-one').locator('.mach-pill-name'))).toBe(await font(role));
  // A role without room for all of it stays in the line of the name and ends in "…".
  const long = row('suggestion-colour');
  const [n, r] = [await box(long.locator('.lrow-n')), await box(long.locator('.lrow-role'))];
  expect(Math.abs(n.y - r.y)).toBeLessThan(2);
  await expect(long.locator('.lrow-role')).toHaveCSS('text-overflow', 'ellipsis');
});

test('the_card_ends_with_the_message_box_and_stands_12_px_beside_it', async ({ page, chatCore }) => {
  const s = chatCore.chat('beside');
  await seed(page);
  await float(page, s.id);
  const gap = async () => {
    const c = await box(card(page));
    const b = await box(page.locator('.cbox'));
    return [Math.round(c.x - b.x - b.width), Math.round(c.y + c.height - b.y - b.height)];
  };
  await page.setViewportSize({ width: 1290, height: 900 }); // the message box fills the chat
  await expect(card(page)).toBeVisible();
  await expect.poll(gap).toEqual([12, 0]);
  await page.setViewportSize({ width: 1700, height: 900 }); // the box has its largest width and stays in the middle
  const middle = async () => {
    const v = await box(page.locator('.sview'));
    const b = await box(page.locator('.cbox'));
    return Math.abs(b.x - v.x - (v.x + v.width - b.x - b.width));
  };
  await expect.poll(middle).toBeLessThanOrEqual(1);
});

test('the_focus_and_the_scrolled_place_stay_at_the_pin', async ({ page, chatCore }) => {
  const s = chatCore.chat('focus');
  await seed(page, { children: Array.from({ length: 12 }, (_, i) => ({ id: `c${i}`, label: `child-${i}`, state: 'work' as const })) });
  await page.setViewportSize({ width: 1440, height: 600 });
  const w = await byPalette(page, s.id);
  await expect(w.getByText('child-11', { exact: true })).toBeAttached();
  await w.getByRole('button', { name: FLOAT }).focus();
  await page.keyboard.press('Enter');
  await expect(card(page).getByRole('button', { name: DOCK })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(bar(page).getByRole('button', { name: FLOAT })).toBeFocused();
  const top = () => page.locator('.insp').evaluate((el) => Math.round(el.scrollTop));
  await page.locator('.insp').evaluate((el) => (el.scrollTop = 120));
  await expect.poll(top).toBe(120);
  for (const pin of [FLOAT, DOCK]) {
    await bar(page).getByRole('button', { name: pin }).evaluate((b: HTMLElement) => b.click()); // no scroll to the pin first
    await expect(bar(page).getByRole('button', { name: pin === FLOAT ? DOCK : FLOAT })).toBeAttached();
    await expect.poll(top).toBe(120);
  }
});

test('a_file_tab_in_front_makes_the_card_the_side_bar_and_keeps_the_draft', async ({ page, chatCore }) => {
  const s = chatCore.chat('file');
  await seed(page);
  await float(page, s.id);
  await draft(page, 'file');
  await openFile(page, s);
  await sideBar(page);
  await drafted(page);
  await page.locator(`.tab[data-tab="${s.id}"]`).click();
  await expect(card(page)).toBeVisible();
  await drafted(page);
});

test('a_terminal_tab_in_front_makes_the_card_the_side_bar_and_keeps_the_draft', async ({ page, chatCore }) => {
  const s = chatCore.chat('agent', true, false, 'pair');
  const shell = chatCore.shell(chatCore.project('pair'), 'sh');
  await seed(page);
  await float(page, s.id);
  await draft(page, 'agent');
  await page.locator(`.tab[data-tab="${shell.id}"]`).click();
  await expect(page.locator('.term:not([hidden])').first()).toBeVisible();
  await sideBar(page);
  await drafted(page);
  await page.locator(`.tab[data-tab="${s.id}"]`).click();
  await expect(card(page)).toBeVisible();
  await drafted(page);
});

test('editing_the_layout_makes_the_card_the_side_bar_and_keeps_the_draft', async ({ page, chatCore }) => {
  const s = chatCore.chat('edit');
  await seed(page);
  await float(page, s.id);
  await draft(page, 'edit');
  await icon(page, 'layout').click();
  await expect(cancel(page)).toBeVisible();
  await sideBar(page);
  await drafted(page);
  await cancel(page).click();
  await expect(card(page)).toBeVisible();
  await drafted(page);
});

test('beside_a_split_and_a_maximized_split_the_inspector_is_the_side_bar', async ({ page, chatCore }) => {
  const host = chatCore.chat('host', true, false, 'pair');
  const beside = chatCore.chat('sidekick', true, false, 'pair'); // shown in the split, so it has no tab
  const alone = chatCore.chat('alone', true, false, 'pair');
  await split(page, host.id, beside.id);
  await seed(page);
  await float(page, alone.id);
  await draft(page, 'alone');
  await page.locator(`.tab[data-tab="${host.id}"]`).click();
  const pane = page.locator('[data-split-id="mx"]');
  await expect(pane).toBeVisible();
  await sideBar(page);
  await drafted(page);
  await pane.getByRole('button', { name: 'Maximise split' }).click();
  await sideBar(page);
  await pane.getByRole('button', { name: 'Restore split' }).click();
  await sideBar(page);
  await page.locator(`.tab[data-tab="${alone.id}"]`).click();
  await expect(card(page)).toBeVisible();
  await drafted(page);
});

test('without_room_for_the_text_the_card_is_the_side_bar_with_the_focus_in_it', async ({ page, chatCore }) => {
  const s = chatCore.chat('narrow');
  await seed(page);
  await float(page, s.id);
  await icon(page, 'tree').click(); // closed: a narrow window would fold it first and give the chat its room back
  await expect(page.locator('.sbar.l')).toHaveCount(0);
  await draft(page, 'narrow');
  await bar(page).getByRole('textbox', { name: 'Name' }).focus();
  const room = async () => (await box(page.locator('.sview'))).width;
  await page.setViewportSize({ width: 1440 - Math.round((await room()) - 590), height: 900 });
  await sideBar(page);
  await drafted(page);
  await expect(bar(page).getByRole('textbox', { name: 'Name' })).toBeFocused();
  await page.setViewportSize(WIDE);
  await expect(card(page)).toBeVisible();
  await drafted(page);
});

test('a_question_in_the_chat_is_never_under_the_card', async ({ page, chatCore }) => {
  const s = chatCore.chat('question');
  append(s.file, rec.user('Go on'), rec.assistant('One question first.')); // an empty chat's headline lies over its rows
  const asks: AskView[] = [];
  const ask: AskView = { v: 1, id: 'item-1', shape: 'reply', tier: 'tap', title: 'Which colour?', bound: 'b', actions: [{ type: 'choose', index: 0, label: 'Blue' }, { type: 'words' }] as never, who: { session: s.id }, kind: 'item' };
  const core = await seed(page, { asks });
  await float(page, s.id);
  asks.push(ask);
  core.push();
  const question = chat(page, s.id).locator('[data-reply-ask]');
  await expect(question).toBeVisible();
  await expect(card(page)).toBeVisible();
  const q = await box(question);
  expect(q.x + q.width).toBeLessThanOrEqual((await box(card(page))).x);
  await question.getByRole('button', { name: 'Blue' }).click({ trial: true });
});

test('a_closed_inspector_stays_closed_and_its_icon_opens_the_card', async ({ page, chatCore }) => {
  const s = chatCore.chat('agent', true, false, 'pair');
  const shell = chatCore.shell(chatCore.project('pair'), 'sh');
  await seed(page);
  await float(page, s.id);
  await icon(page, 'inspector').click();
  await expect(bar(page)).toHaveCount(0);
  await page.locator(`.tab[data-tab="${shell.id}"]`).click();
  await expect(page.locator('.term:not([hidden])').first()).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
  await page.locator(`.tab[data-tab="${s.id}"]`).click();
  await expect(chat(page, s.id)).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
  await icon(page, 'inspector').click();
  await expect(card(page)).toBeVisible();
});

test('the_choice_is_stored_and_another_open_window_keeps_its_own', async ({ page, chatCore, context }) => {
  const s = chatCore.chat('windows');
  const other = await context.newPage();
  await other.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, chatCore.boot());
  await other.addInitScript(() => localStorage.setItem('nunchiro.test.inspector-auto', 'off'));
  await seed(page);
  await seed(other);
  await byPalette(other, s.id);
  await float(page, s.id);
  await expect.poll(() => saved(page)).toBe(true);
  await sideBar(other);
  await openChat(other, s.id); // it loads again
  await expect(card(other)).toBeVisible();
  await expect(other.locator('.insp')).toHaveCount(1);
});

test('auto_closes_the_card_in_a_narrow_window_and_opens_it_again', async ({ page, chatCore }) => {
  const s = chatCore.chat('auto');
  await page.addInitScript(() => localStorage.removeItem('nunchiro.test.inspector-auto'));
  await seed(page);
  await openChat(page, s.id);
  await bar(page).getByRole('button', { name: FLOAT }).click();
  await expect(card(page)).toBeVisible();
  await bar(page).evaluate(() => (document.activeElement as HTMLElement | null)?.blur()); // with the focus in it, it stays open
  await page.setViewportSize({ width: 1200, height: 900 });
  await expect(bar(page)).toHaveCount(0);
  await page.setViewportSize(WIDE);
  await expect(card(page)).toBeVisible();
});

test('the_wide_window_switch_shows_on_the_side_bar_and_not_on_the_card', async ({ page, chatCore }) => {
  const s = chatCore.chat('switch');
  await seed(page);
  const auto = bar(page).getByRole('button', { name: 'Open on wide windows' });
  await byPalette(page, s.id);
  await expect(auto).toBeVisible();
  await bar(page).getByRole('button', { name: FLOAT }).click();
  await expect(card(page)).toBeVisible();
  await expect(auto).toHaveCount(0);
  await bar(page).getByRole('button', { name: DOCK }).click();
  await expect(auto).toBeVisible();
});

// These two hold without the pin too: the card stands on them.
test('editing_the_layout_keeps_the_inspector_on_the_side_bar_and_its_draft', async ({ page, chatCore }) => {
  const s = chatCore.chat('still');
  await seed(page);
  await byPalette(page, s.id);
  await draft(page, 'still');
  await icon(page, 'layout').click();
  await expect(cancel(page)).toBeVisible();
  await drafted(page);
  await cancel(page).click();
  await expect(cancel(page)).toHaveCount(0);
  await drafted(page);
});

test('a_side_bar_that_a_narrow_window_folds_keeps_the_draft', async ({ page, chatCore }) => {
  const s = chatCore.chat('folded');
  await seed(page);
  await byPalette(page, s.id);
  await draft(page, 'folded');
  await page.setViewportSize({ width: 900, height: 900 });
  await expect(page.locator('.sbar.l')).toBeHidden();
  await icon(page, 'tree').click(); // shown again, the tree is the newest: the Inspector folds in its place
  await expect(bar(page)).toBeHidden();
  await same(page);
  await page.setViewportSize(WIDE);
  await expect(bar(page)).toBeVisible();
  await drafted(page);
});
