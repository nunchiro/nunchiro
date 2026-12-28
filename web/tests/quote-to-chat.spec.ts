// Quote to chat: a code line's + or a picked line range in the Diff and the file viewer becomes one removable context
// chip in the composer, and goes with the next send as `@path:lines`. Real core, a fake Claude session.
import type { Locator, Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { ChatCore, expect, openChat, test } from './fixtures/chat/harness';
import { imeKeydown, REPO } from './fixtures';
import { addRef, refsOf, withRefs } from '../src/chat/contextRefs';
import { quoteTarget } from '../src/chat/quoteTarget';
import type { Session } from '../src/types';

const FILE = 'src/a.ts';
const LINES = Array.from({ length: 8 }, (_, i) => `const l${i + 1} = ${i + 1};`).join('\n') + '\n';

/** A Claude session on a git project: line 1 unchanged, one line removed, lines 2 to 8 added. */
function session(core: ChatCore) {
  const dir = core.project('demo');
  const git = (...args: string[]) => execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'gc.auto=0', ...args]);
  git('init', '-q');
  fs.mkdirSync(path.join(dir, 'src'), { recursive: true });
  fs.writeFileSync(path.join(dir, FILE), 'const l1 = 1;\nconst gone = 0;\n');
  git('add', '-A');
  git('commit', '-q', '-m', 'init');
  const s = core.chat('demo');
  fs.writeFileSync(path.join(dir, FILE), LINES);
  return s;
}

/** Every request the window sends. */
async function spy(page: Page) {
  const sent: { op: string; text?: string }[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      if (typeof m === 'string' && JSON.parse(m).request) sent.push(JSON.parse(m).request);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}

const composer = (page: Page) => page.locator('.cbox textarea:not(.hoff-edit)').first();
const chips = (page: Page) => page.locator('.cbox .cchip');
const chip = (page: Page, lines: string) => page.locator(`.cbox .cchip[data-ref="file:${FILE}:${lines}"]`);
const rangeButton = (page: Page) => page.getByRole('button', { name: /^\+ Quote L\d+–L\d+$/ });
const shot = (page: Page, name: string) => page.screenshot({ path: path.join(REPO, '.scratch/shots', `quote-${name}-${test.info().project.name}.png`) });

async function openDiff(page: Page) {
  await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  const diff = page.getByRole('region', { name: `Diff of ${FILE}` });
  await expect(diff.locator('tr.add').first()).toBeVisible();
  return diff;
}
const diffLine = (diff: Locator, n: number) => diff.locator('td.c').filter({ hasText: `const l${n} = ${n};` });

async function openFile(page: Page, root: string) {
  await page.evaluate(([r, f]) => window.dispatchEvent(new CustomEvent('nunchiro:files.open', { detail: { root: r, path: f } })), [root, FILE]);
  const view = page.locator(`.fview[data-file="${FILE}"]`).first();
  await expect(view.locator('.cm-content')).toContainText('const l8');
  return view;
}
const fileLine = (view: Locator, n: number) => view.locator('.cm-line').nth(n - 1);
const lineNumber = (view: Locator, n: number) => view.locator('.cm-lineNumbers .cm-gutterElement').filter({ hasText: new RegExp(`^${n}$`) });

async function drag(page: Page, from: Locator, to: Locator) {
  const a = (await from.boundingBox())!;
  const b = (await to.boundingBox())!;
  await page.mouse.move(a.x + 40, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + 60, b.y + b.height / 2, { steps: 4 });
  await page.mouse.up();
}

test('diff_plus_quotes_one_line: the gutter + attaches one file:N chip and focuses the composer; a removed line has none', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  const diff = await openDiff(page);
  const plus = diff.getByRole('button', { name: 'Quote line 3', exact: true });
  await expect(plus).toHaveCSS('opacity', '0');
  await diffLine(diff, 3).hover();
  await expect(plus).toHaveCSS('opacity', '1');
  await shot(page, 'diff-plus');
  // Small, and left of the code.
  const [b, code] = [(await plus.boundingBox())!, (await diffLine(diff, 3).locator('.sh').first().boundingBox())!];
  expect(b.width).toBeLessThanOrEqual(16);
  expect(b.x + b.width).toBeLessThanOrEqual(code.x);
  await plus.click();
  await expect(chip(page, '3')).toHaveText('a.ts:3×');
  await expect(chip(page, '3').locator('svg.fi')).toHaveCount(1);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue('');
  // The same line twice stays one chip.
  await diffLine(diff, 3).hover();
  await plus.click();
  await expect(chips(page)).toHaveCount(1);
  await expect(diff.locator('tr.del').getByRole('button', { name: /^Quote line/ })).toHaveCount(0);
  // Split view: the new side carries the +.
  await page.getByRole('region', { name: 'Diff view' }).getByRole('button', { name: 'Split' }).click();
  await diffLine(diff, 1).last().hover();
  await diff.getByRole('button', { name: 'Quote line 1', exact: true }).click();
  await expect(chip(page, '1')).toBeVisible();
  await expect(diff.getByRole('button', { name: 'Quote line 1', exact: true })).toHaveCount(1);
});

test('diff_range_quote_and_send: drag or Shift+click picks a range, Esc clears it, the send carries the chip and × drops one', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const sent = await spy(page);
  await openChat(page, s.id);
  const diff = await openDiff(page);
  await drag(page, diffLine(diff, 2), diffLine(diff, 4));
  await expect(rangeButton(page)).toHaveText('+ Quote L2–L4');
  await expect(diff.locator('tr.qsel')).toHaveCount(3);
  // The drag also selected the text, so Cmd+C still copies it.
  expect(await page.evaluate(() => String(window.getSelection()))).toContain('l3 = 3');
  // The button floats: the line it sits on stays one line high.
  const heights = await diff.locator('tr.add').evaluateAll((rows) => rows.map((r) => r.getBoundingClientRect().height));
  expect(new Set(heights).size).toBe(1);
  await shot(page, 'diff-range');
  await rangeButton(page).click();
  await expect(chip(page, '2-4')).toHaveText('a.ts:2-4×');
  await expect(rangeButton(page)).toHaveCount(0);
  await expect(diff.locator('tr.qsel')).toHaveCount(0);
  await expect(composer(page)).toBeFocused();

  // A click on a line number, then Shift+click: a range from the gutter. Esc clears it and attaches nothing.
  await diffLine(diff, 5).locator('xpath=preceding-sibling::td[1]').click();
  await expect(rangeButton(page)).toHaveCount(0);
  await diffLine(diff, 7).click({ modifiers: ['Shift'] });
  await expect(rangeButton(page)).toHaveText('+ Quote L5–L7');
  await page.keyboard.press('Escape');
  await expect(rangeButton(page)).toHaveCount(0);
  await expect(diff.locator('tr.qsel')).toHaveCount(0);
  await expect(chips(page)).toHaveCount(1);

  // Keyboard: Shift+Enter on two + buttons picks the range between them.
  await diff.getByRole('button', { name: 'Quote line 6', exact: true }).focus();
  await page.keyboard.press('Shift+Enter');
  await diff.getByRole('button', { name: 'Quote line 8', exact: true }).focus();
  await page.keyboard.press('Shift+Enter');
  await expect(rangeButton(page)).toHaveText('+ Quote L6–L8');
  await expect(rangeButton(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(chip(page, '6-8')).toBeVisible();

  await chip(page, '6-8').getByRole('button', { name: 'Remove a.ts:6-8' }).click();
  await expect(chips(page)).toHaveCount(1);
  await composer(page).pressSequentially('why this?');
  await composer(page).press('Enter');
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text).toBe(`why this? @${FILE}:2-4`);
  await expect(chips(page)).toHaveCount(0);
});

test('preview_plus_and_range: the file viewer quotes a line and a range, and brings the composer forward', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  let view = await openFile(page, s.id);
  const plus = view.getByRole('button', { name: 'Quote line 3', exact: true });
  await expect(plus).toHaveCSS('opacity', '0');
  await fileLine(view, 3).hover();
  await expect(plus).toHaveCSS('opacity', '1');
  await shot(page, 'preview-plus');
  await plus.click();
  // A file tab hides the composer: the session's tab comes forward with the chip.
  await expect(chip(page, '3')).toBeVisible();
  await expect(composer(page)).toBeFocused();

  view = await openFile(page, s.id);
  await drag(page, fileLine(view, 2), fileLine(view, 5));
  await expect(rangeButton(page)).toHaveText('+ Quote L2–L5');
  await expect(view.locator('.cm-line.cm-qsel')).toHaveCount(4);
  // The focus stays in the text, where Cmd+C copies the dragged selection.
  await expect(view.locator('.cm-content')).toBeFocused();
  await shot(page, 'preview-range');
  await page.keyboard.press('Escape');
  await expect(rangeButton(page)).toHaveCount(0);
  await expect(view.locator('.cm-line.cm-qsel')).toHaveCount(0);

  await lineNumber(view, 4).click();
  await lineNumber(view, 6).click({ modifiers: ['Shift'] });
  await expect(rangeButton(page)).toHaveText('+ Quote L4–L6');
  await rangeButton(page).click();
  await expect(chip(page, '4-6')).toBeVisible();
  await expect(composer(page)).toBeFocused();

  // Edit: the text may differ from the file on disk, so no line can be quoted.
  view = await openFile(page, s.id);
  await view.getByRole('button', { name: 'Edit', exact: true }).click();
  await expect(view.getByRole('button', { name: /^Quote line/ })).toHaveCount(0);
});

test('preview_keyboard: one tab stop in the gutter, arrows move it, Enter quotes', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  const view = await openFile(page, s.id);
  await expect(view.locator('.cm-qgutter button[tabindex="0"]')).toHaveCount(1);
  await view.getByRole('button', { name: 'Quote line 1', exact: true }).focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(view.getByRole('button', { name: 'Quote line 3', exact: true })).toBeFocused();
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Shift+Enter');
  await expect(rangeButton(page)).toHaveText('+ Quote L3–L4');
  await page.keyboard.press('Escape');
  await view.getByRole('button', { name: 'Quote line 4', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(chip(page, '4')).toBeVisible();
});

test('quick_look_quotes_and_closes: the + works inside Quick Look, which closes for the composer', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  await page.getByRole('button', { name: 'Files', exact: true }).click();
  // The tree's own keys: focus the first row, open the folder, step into it.
  await page.locator('.frow[data-path="src"]').focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator(`.frow[data-path="${FILE}"]`)).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await expect(page.locator(`.frow[data-path="${FILE}"]`)).toBeFocused();
  await page.keyboard.press('Space');
  const card = page.getByRole('dialog', { name: /^Quick Look / });
  await expect(card.locator('.cm-content')).toContainText('const l8');
  // Esc drops a picked range first; the card stays.
  await lineNumber(card, 3).click();
  await lineNumber(card, 5).click({ modifiers: ['Shift'] });
  await expect(rangeButton(page)).toHaveText('+ Quote L3–L5');
  await expect(rangeButton(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(rangeButton(page)).toHaveCount(0);
  await expect(card).toBeVisible();
  await drag(page, fileLine(card, 2), fileLine(card, 4));
  await expect(rangeButton(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(rangeButton(page)).toHaveCount(0);
  await expect(card).toBeVisible();
  await fileLine(card, 2).hover();
  await card.getByRole('button', { name: 'Quote line 2', exact: true }).click();
  await expect(card).toHaveCount(0);
  await expect(chip(page, '2')).toBeVisible();
  await expect(composer(page)).toBeFocused();
});

test('no_writable_session_no_quote: with the agent ended, neither view offers a quote', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  chatCore.cli('session', 'close', s.id);
  const diff = await openDiff(page);
  // LandingComposer stays enabled when no live session is active (#591/#619), while Diff still offers no quote buttons.
  await expect(page.locator(`.tab[data-tab="${s.id}"]`)).toHaveCount(0);
  await expect(page.locator('[data-landing] textarea')).toBeEnabled();
  await expect(diff.getByRole('button', { name: /^Quote line/ })).toHaveCount(0);
  await drag(page, diffLine(diff, 2), diffLine(diff, 4));
  await expect(rangeButton(page)).toHaveCount(0);
});

test('quote_target_and_words: only a session that names the same file takes the quote; an identical range stays one chip', () => {
  const s = (id: string, cwd: string, more: Partial<Session> = {}) => ({ id, cwd, kind: 'claude', state: 'running', ...more }) as Session;
  const all = [s('a', '/p'), s('same', '/p'), s('other', '/q'), s('far', '/p', { machine: 'box' }), s('sh', '/p', { kind: 'shell' }), s('done', '/p', { state: 'exited' })];
  const to = (current: string | null) => quoteTarget(all, all.find((x) => x.id === current) ?? null, 'a', () => true);
  expect([null, 'a', 'same', 'other', 'far', 'sh', 'done'].map(to)).toEqual(['a', 'a', 'same', null, null, null, null]);
  expect(quoteTarget(all, null, 'a', () => false)).toBeNull();

  const range = { kind: 'file', path: 'src/a.ts', lines: [42, 61] } as const;
  addRef('w', { ...range, lines: [42, 61] });
  addRef('w', { ...range, lines: [42, 61] });
  addRef('w', { ...range, lines: [42, 42] });
  addRef('w', { kind: 'file', path: 'src/a.ts' });
  expect(withRefs('look', refsOf('w'))).toBe('look @src/a.ts:42-61 @src/a.ts:42 @src/a.ts');
});

/** Mouse drag from one spot to another, each a point. */
async function sweep(page: Page, a: { x: number; y: number }, b: { x: number; y: number }) {
  await page.mouse.move(a.x, a.y);
  await page.mouse.down();
  await page.mouse.move(b.x, b.y, { steps: 4 });
  await page.mouse.up();
}
const at = async (l: Locator, dx = 40) => {
  const b = (await l.boundingBox())!;
  return { x: b.x + dx, y: b.y + b.height / 2 };
};
/** What Esc on the page body does: true when a listener took it. */
const bodyEsc = (page: Page) => page.evaluate(() => !document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })));

test('esc_stays_with_the_modal_and_the_hidden_tab: a picked range never takes another surface\'s Esc', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  const diff = await openDiff(page);
  await drag(page, diffLine(diff, 2), diffLine(diff, 4));
  await expect(rangeButton(page)).toHaveCount(1);
  await page.keyboard.press('ControlOrMeta+Comma');
  const settings = page.locator('.ovl[data-overlay="settings"]');
  await expect(settings).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(settings).toHaveCount(0);
  await expect(rangeButton(page)).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(rangeButton(page)).toHaveCount(0);

  const view = await openFile(page, s.id);
  await lineNumber(view, 3).click();
  await lineNumber(view, 5).click({ modifiers: ['Shift'] });
  await expect(rangeButton(page)).toHaveText('+ Quote L3–L5');
  // Back to the session's tab: the file tab stays mounted, hidden.
  await page.getByRole('tab', { name: /demo/ }).first().click();
  await expect(view).toBeHidden();
  expect(await bodyEsc(page)).toBe(false);
});

test('drag_ends_off_a_line: upward, across a removed line, onto a hunk header, below the last row or outside, one ordered range', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  const diff = await openDiff(page);
  const one = async (label: string) => {
    await expect(rangeButton(page)).toHaveCount(1);
    await expect(rangeButton(page)).toHaveText(label);
    await page.keyboard.press('Escape');
    await expect(rangeButton(page)).toHaveCount(0);
    await page.evaluate(() => window.getSelection()?.removeAllRanges());
  };
  const code = (n: number) => at(diffLine(diff, n));
  // Upward.
  await sweep(page, await code(4), await code(2));
  await one('+ Quote L2–L4');
  // Upward onto the removed line: it ends at the last line the pointer passed.
  await sweep(page, await code(4), await at(diff.locator('tr.del td.c')));
  await one('+ Quote L2–L4');
  // Across the removed line, and onto the hunk header above the first line.
  await sweep(page, await code(3), await at(diff.locator('tr.hunk td').first()));
  await one('+ Quote L1–L3');
  // Below the last row, inside the Diff.
  const box = (await diff.locator('.dcode').boundingBox())!;
  await sweep(page, await code(6), { x: box.x + 80, y: box.y + box.height - 4 });
  await one('+ Quote L6–L8');
  // Outside the Diff, on the composer below or beside it.
  await sweep(page, await code(6), await at(composer(page)));
  await one('+ Quote L6–L8');
  // Shift+click above the first pick.
  await diffLine(diff, 7).locator('xpath=preceding-sibling::td[1]').click();
  await diffLine(diff, 5).click({ modifiers: ['Shift'] });
  await one('+ Quote L5–L7');

  // The file viewer: below the last line, and above the editor.
  const view = await openFile(page, s.id);
  const editor = (await view.locator('.cm-scroller').boundingBox())!;
  await sweep(page, await at(fileLine(view, 3)), { x: editor.x + 80, y: editor.y + editor.height - 4 });
  // The file has 8 lines: the empty one CodeMirror shows after the last newline is not one of them.
  await one('+ Quote L3–L8');
  await sweep(page, await at(fileLine(view, 3)), await at(lineNumber(view, 9).last(), 4));
  await one('+ Quote L3–L8');
  await sweep(page, await at(fileLine(view, 3)), { x: editor.x + 80, y: editor.y - 6 });
  await one('+ Quote L1–L3');
});

test('shift_click_in_the_note_field_selects_text: only a press on a code line is taken', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  const diff = await openDiff(page);
  await diffLine(diff, 2).hover();
  await diff.locator('tr.add').first().locator('.dplus').click();
  const note = diff.locator('.dnotebox input');
  await note.fill('select part of this note');
  const box = (await note.boundingBox())!;
  await page.mouse.click(box.x + 4, box.y + box.height / 2);
  await page.keyboard.down('Shift');
  await page.mouse.click(box.x + 90, box.y + box.height / 2);
  await page.keyboard.up('Shift');
  expect(await note.evaluate((i: HTMLInputElement) => i.selectionEnd! - i.selectionStart!)).toBeGreaterThan(3);
});

test('quoted_path_with_spaces: the words keep a spaced path in one piece', () => {
  addRef('sp', { kind: 'file', path: 'my dir/a b.ts', lines: [2, 4] });
  addRef('sp', { kind: 'file', path: 'my dir/c.ts' });
  addRef('sp', { kind: 'file', path: 'src/a.ts', lines: [3, 3] });
  expect(withRefs('look', refsOf('sp'))).toBe('look @"my dir/a b.ts:2-4" @"my dir/c.ts" @src/a.ts:3');
});

test('range_button_stays_in_view: a long line and a sideways scroll never push it off screen', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const long = LINES.replace('const l4 = 4;', `const l4 = 4; // ${'long '.repeat(120)}`);
  fs.writeFileSync(path.join(s.cwd, FILE), long);
  await openChat(page, s.id);
  /** The button lies inside its scroller's box, scrolled left and scrolled right, level with the range's last line. */
  const stays = async (scroller: Locator, last: Locator) => {
    for (const left of [0, 100_000]) {
      await scroller.evaluate((el, x) => (el.scrollLeft = x), left);
      await expect
        .poll(async () => {
          const [b, o] = [(await rangeButton(page).boundingBox())!, (await scroller.boundingBox())!];
          const l = (await last.boundingBox())!;
          return b.x >= o.x && b.x + b.width <= o.x + o.width && Math.abs(b.y + b.height / 2 - (l.y + l.height / 2)) < 4;
        })
        .toBe(true);
      await shot(page, `long-${await rangeButton(page).textContent()}-${await scroller.getAttribute('class').then((c) => c!.split(' ')[0])}-${left ? 'right' : 'left'}`);
    }
  };
  const diff = await openDiff(page);
  for (const [from, to] of [[2, 4], [3, 5]]) {
    // Line 4 is the long one: it ends one range and sits inside the other.
    await diffLine(diff, from).locator('xpath=preceding-sibling::td[1]').click();
    await diff.locator('td.c').filter({ hasText: `const l${to} = ${to};` }).locator('xpath=preceding-sibling::td[1]').click({ modifiers: ['Shift'] });
    await stays(diff.locator('.dcode'), diff.locator('td.c').filter({ hasText: `const l${to} = ${to};` }));
    await page.keyboard.press('Escape');
  }
  // A line's + scrolls with its line.
  const gap = (x: number) =>
    diff.locator('.dcode').evaluate((el, left) => {
      el.scrollLeft = left;
      const b = el.querySelector('td.c .qadd')!;
      return b.getBoundingClientRect().x - b.closest('td')!.getBoundingClientRect().x;
    }, x);
  expect(await gap(100_000)).toBeCloseTo(await gap(0), 0);
  /** Wrapped, the last line of a range is several lines high: the button is on its last one, inside the scroller. */
  const onLastRow = async (scroller: Locator, last: Locator) => {
    const [b, o, l] = [(await rangeButton(page).boundingBox())!, (await scroller.boundingBox())!, (await last.boundingBox())!];
    expect(b.x).toBeGreaterThanOrEqual(o.x);
    expect(b.x + b.width).toBeLessThanOrEqual(o.x + o.width);
    expect(Math.abs(b.y + b.height - (l.y + l.height))).toBeLessThan(5);
  };
  await diff.locator('.dcode').evaluate((el) => (el.scrollLeft = 0));
  for (const name of ['Wrap', 'Split']) {
    await page.getByRole('region', { name: 'Diff view' }).getByRole('button', { name }).click();
    await diffLine(diff, 2).last().locator('xpath=preceding-sibling::td[1]').click();
    await diff.locator('td.c').filter({ hasText: 'const l4 = 4;' }).last().locator('xpath=preceding-sibling::td[1]').click({ modifiers: ['Shift'] });
    await onLastRow(diff.locator('.dcode'), diff.locator('td.c').filter({ hasText: 'const l4 = 4;' }).last());
    await page.keyboard.press('Escape');
  }
  const view = await openFile(page, s.id);
  for (const [from, to] of [[2, 4], [3, 5]]) {
    await lineNumber(view, from).click();
    await lineNumber(view, to).click({ modifiers: ['Shift'] });
    await stays(view.locator('.cm-scroller'), fileLine(view, to));
    await page.keyboard.press('Escape');
  }
  await view.getByRole('button', { name: 'Wrap', exact: true }).click();
  await view.locator('.cm-scroller').evaluate((el) => (el.scrollLeft = 0));
  await lineNumber(view, 2).click();
  await lineNumber(view, 4).click({ modifiers: ['Shift'] });
  await onLastRow(view.locator('.cm-scroller'), fileLine(view, 4));
});

test('press_across_a_reload: a press held while the file shrinks picks nothing out of range', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  await openChat(page, s.id);
  const view = await openFile(page, s.id);
  const last = (await lineNumber(view, 8).boundingBox())!;
  fs.writeFileSync(path.join(s.cwd, FILE), 'const l1 = 1;\nconst l2 = 2;\n');
  const reload = view.getByRole('button', { name: 'Reload' });
  await expect(reload).toBeVisible({ timeout: 10_000 });
  await page.mouse.move(last.x + 4, last.y + last.height / 2);
  await page.mouse.down();
  await reload.evaluate((b: HTMLButtonElement) => b.click());
  await expect(view.locator('.cm-content')).not.toContainText('const l8');
  // Released on a line that is still there: the press named a line that is not.
  const second = await at(lineNumber(view, 2), 4);
  await page.mouse.move(second.x, second.y);
  await page.mouse.up();
  await expect(rangeButton(page)).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('diff_keyboard: one tab stop in the Diff, arrows move it, Esc from the range button keeps the focus', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  const diff = await openDiff(page);
  await expect(diff.locator('.qadd[tabindex="0"]')).toHaveCount(1);
  const plus = (n: number) => diff.getByRole('button', { name: `Quote line ${n}`, exact: true });
  await plus(1).focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(plus(3)).toBeFocused();
  await expect(plus(3)).toHaveAttribute('tabindex', '0');
  await expect(diff.locator('.qadd[tabindex="0"]')).toHaveCount(1);
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Shift+Enter');
  await expect(rangeButton(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(rangeButton(page)).toHaveCount(0);
  await expect(plus(4)).toBeFocused();
});

test('center_preview_quotes: the Preview split opened from Files quotes into the composer beside it', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  await composer(page).fill('keep me');
  await page.getByRole('button', { name: 'Files', exact: true }).click();
  await page.locator('.frow[data-path="src"]').click();
  await page.locator(`.frow[data-path="${FILE}"]`).click();
  const view = page.locator(`[data-center-preview] .fview[data-file="${FILE}"]`);
  await expect(view.locator('.cm-content')).toContainText('const l8');
  await fileLine(view, 3).hover();
  await view.getByRole('button', { name: 'Quote line 3', exact: true }).click();
  await expect(chip(page, '3')).toBeVisible();
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue('keep me');
  await expect(view).toBeVisible();
});

test('markdown_source_and_draft: the Source view quotes, and the draft is still there on the session tab', async ({ page, chatCore }) => {
  const s = session(chatCore);
  fs.writeFileSync(path.join(s.cwd, 'notes.md'), '# Title\n\nbody line\n');
  await openChat(page, s.id);
  await composer(page).fill('half a sentence');
  await page.evaluate((r) => window.dispatchEvent(new CustomEvent('nunchiro:files.open', { detail: { root: r, path: 'notes.md' } })), s.id);
  const view = page.locator('.fview[data-file="notes.md"]');
  await view.getByRole('button', { name: 'Source', exact: true }).click();
  await expect(view.locator('.cm-content')).toContainText('body line');
  await expect(composer(page)).toBeHidden();
  await view.locator('.cm-line').nth(2).hover();
  await view.getByRole('button', { name: 'Quote line 3', exact: true }).click();
  await expect(page.locator('.cbox .cchip[data-ref="file:notes.md:3"]')).toBeVisible();
  await expect(composer(page)).toHaveValue('half a sentence');
  await expect(composer(page)).toBeFocused();
});

test('ime_diff_note: the Enter and Escape that commit a syllable leave the note field as it is', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await openChat(page, s.id);
  const diff = await openDiff(page);
  await diffLine(diff, 2).hover();
  await diff.locator('tr.add').first().locator('.dplus').click();
  const note = diff.locator('.dnotebox input');
  await note.fill('이 줄 확인');
  await imeKeydown(note, 'Enter');
  await imeKeydown(note, 'Escape');
  await expect(note).toHaveValue('이 줄 확인');
  await expect(composer(page)).not.toHaveValue(/이 줄 확인/);
  await note.press('Enter');
  await expect(note).toHaveCount(0);
  await expect(diff.locator('.notecard > span')).toHaveText('이 줄 확인');
  await expect(composer(page)).toHaveValue('');
});
