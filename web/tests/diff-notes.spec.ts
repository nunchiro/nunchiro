// Notes on lines of the Diff: a note stays under its line until "Add to message" makes one chip of all of them. Before
// that press the files are read again, so the agent never gets a wrong line without a word. Real core, a fake Claude session.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { THEMES } from '../src/themes/catalog/catalog.gen';
import { parseGhostty } from '../src/themes/ghostty';
import { type ChatCore, expect, openChat, test } from './fixtures/chat/harness';
import { imeKeydown } from './fixtures';
import { lowContrast } from './contrast-scan';
import { colors } from './theme-harness';

const README = '# List\n\nA list.\n';
const README2 = '# List\n\nA small list with a lock.\n';
const RS = ['use std::fs;', '', 'fn save(entry: Entry) {', '    let mut list = read();', '    list.push(entry);', '}', ''].join('\n');
const RS2 = ['use std::fs;', '', 'fn save(entry: Entry) {', '    let mut list = lock.write();', '    if list.len() > 500 {', '        return;', '    }', '    list.push(entry);', '}', ''].join('\n');
const LIMIT = 'if list.len() > 500 {';

const git = (dir: string, ...args: string[]) => execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'gc.auto=0', ...args], { encoding: 'utf8' });
const put = (dir: string, files: Record<string, string>) => {
  for (const [p, body] of Object.entries(files)) fs.mkdirSync(path.dirname(path.join(dir, p)), { recursive: true }), fs.writeFileSync(path.join(dir, p), body);
};
function session(core: ChatCore, before: Record<string, string> = { 'README.md': README, 'src/list.rs': RS }, after: Record<string, string> = { 'README.md': README2, 'src/list.rs': RS2 }) {
  const dir = core.project('demo');
  git(dir, 'init', '-q');
  put(dir, before);
  git(dir, 'add', '-A');
  git(dir, 'commit', '-q', '-m', 'init');
  const s = core.chat('demo');
  put(s.cwd, after);
  return s;
}
const dock = (page: Page) => page.getByRole('complementary', { name: 'Diff' });
const file = (page: Page, p: string) => page.getByRole('region', { name: 'Diff of ' + p, exact: true });
const composer = (page: Page) => page.locator('.cbox textarea:not(.hoff-edit)').first();
const chips = (page: Page) => page.locator('.cbox .cchip');
const cards = (page: Page) => dock(page).locator('.notecard');
const words = (page: Page) => cards(page).locator('> span');
const bar = (page: Page) => dock(page).locator('.dnbar');
const count = (page: Page) => bar(page).locator('b');
const add = (page: Page) => bar(page).getByRole('button', { name: 'Add to message' });
const field = (page: Page, p: string, n: number, side = '') => page.getByRole('textbox', { name: 'Note on ' + p + ' line ' + n + side, exact: true });
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=', 'base64');
/** A promise and the call that ends it. */
const gate = () => {
  let go = () => {};
  const held = new Promise<void>((r) => (go = r));
  return { held, go: () => go() };
};
const reword = async (page: Page, words: string) => {
  await cards(page).last().getByRole('button', { name: 'Edit' }).click();
  await dock(page).locator('.dnotebox input').fill(words);
  await page.keyboard.press('Enter');
};
/** Attaches an image to the box and waits for its chip. */
const attach = async (page: Page) => {
  await page.locator('.composer input[type=file]').setInputFiles({ name: 'p.png', mimeType: 'image/png', buffer: PNG });
  await expect(page.locator('.composer img')).toHaveCount(1);
};
/** The Diff is on screen with its patches, also after a reload, which may bring it back by itself. */
async function diff(page: Page) {
  await expect(composer(page)).toBeVisible();
  if (!(await dock(page).count())) await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  await expect(dock(page).locator('tr.add').first()).toBeVisible();
}
const open = async (page: Page, id: string) => (await openChat(page, id), await diff(page));
async function pen(page: Page, p: string, n: number) {
  await file(page, p).getByRole('button', { name: 'Note on line ' + n, exact: true }).last().focus();
  await page.keyboard.press('Enter');
  await expect(field(page, p, n)).toBeFocused();
}
async function write(page: Page, p: string, n: number, text: string) {
  await pen(page, p, n);
  await field(page, p, n).fill(text);
  await page.keyboard.press('Enter');
  await expect(cards(page).filter({ hasText: text })).toHaveCount(1);
}
const three = async (page: Page) => {
  await write(page, 'README.md', 3, 'Say which lock.');
  await write(page, 'src/list.rs', 4, 'What if it is poisoned?');
  await write(page, 'src/list.rs', 5, 'Why 500?');
};
/** The row above the row of a card. */
const above = (card: Locator) => card.locator('xpath=ancestor::tr/preceding-sibling::tr[1]');
const refresh = (page: Page) => page.evaluate(() => window.dispatchEvent(new Event('focus')));

/** The requests of the window; "answer" may take one and answer it itself, "wait" may hold one back. */
async function wire(page: Page, answer: (r: Record<string, any>) => object | undefined = () => undefined, wait: (r: Record<string, any>) => Promise<void> | undefined = () => undefined) {
  const sent: Record<string, any>[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request) sent.push(msg.request);
      const own = msg?.request && answer(msg.request);
      if (own) return ws.send(JSON.stringify({ id: msg.id, response: own }));
      const held = msg?.request && wait(msg.request);
      if (held) void held.then(() => server.send(m));
      else server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}

test('note_stays_under_its_line: Enter keeps it there, Escape keeps nothing, the draft and the agent get no word', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const sent = await wire(page);
  await open(page, s.id);
  await pen(page, 'src/list.rs', 5);
  await page.keyboard.type('no');
  await page.keyboard.press('Escape');
  await expect(field(page, 'src/list.rs', 5)).toHaveCount(0);
  await expect(cards(page)).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
  // An empty note is none.
  await pen(page, 'src/list.rs', 5);
  await page.keyboard.press('Enter');
  await expect(field(page, 'src/list.rs', 5)).toBeFocused();
  await page.keyboard.type('Why 500?');
  await page.keyboard.press('Meta+Enter');
  await expect(above(cards(page))).toContainText(LIMIT);
  await expect(count(page)).toHaveText('1 note');
  await expect(file(page, 'src/list.rs').getByRole('button', { name: 'Note on line 5' })).toBeFocused();
  // A second note on the same line stands below the first.
  await write(page, 'src/list.rs', 5, 'And why here?');
  await expect(words(page)).toHaveText(['Why 500?', 'And why here?']);
  await expect(count(page)).toHaveText('2 notes');
  await expect(composer(page)).toHaveValue('');
  await expect(chips(page)).toHaveCount(0);
  expect(sent.filter((r) => /send|prompt/.test(r.op))).toEqual([]);
});

test('note_edit_and_delete: the field takes the place of the card; Escape keeps the old words; Delete all takes all', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await three(page);
  const edit = cards(page).filter({ hasText: 'Why 500?' }).getByRole('button', { name: 'Edit' });
  await edit.click();
  await expect(field(page, 'src/list.rs', 5)).toHaveValue('Why 500?');
  await expect(cards(page)).toHaveCount(2);
  await field(page, 'src/list.rs', 5).fill('something else');
  await page.keyboard.press('Escape');
  await expect(words(page).last()).toHaveText('Why 500?');
  await edit.click();
  await field(page, 'src/list.rs', 5).fill('Make it a constant.');
  await page.keyboard.press('Enter');
  await expect(words(page).last()).toHaveText('Make it a constant.');
  await cards(page).nth(1).getByRole('button', { name: 'Delete note' }).click();
  await expect(words(page)).toHaveText(['Say which lock.', 'Make it a constant.']);
  await bar(page).getByRole('button', { name: 'Delete all' }).click();
  await expect(cards(page)).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
  await page.reload();
  await diff(page);
  await expect(cards(page)).toHaveCount(0);
});

test('note_focus_goes_to_the_last_pencil: also when the browser runs the timers late', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await page.evaluate(() => {
    const real = window.setTimeout;
    window.setTimeout = ((f: TimerHandler, ms?: number, ...a: unknown[]) => real(f, ms || 400, ...a)) as typeof window.setTimeout;
  });
  await three(page);
  const pencil = (p: string, n: number) => file(page, p).getByRole('button', { name: 'Note on line ' + n, exact: true }).last();
  await expect(pencil('src/list.rs', 5)).toBeFocused();
  await page.waitForTimeout(500); // no timer of an earlier note comes after it
  await expect(pencil('src/list.rs', 5)).toBeFocused();
});

test('notes_become_one_chip_and_go: draft and caret stay, x gives the notes back, a second Add joins, the send takes them', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const sent = await wire(page);
  await open(page, s.id);
  await composer(page).fill('Please repair these.');
  await composer(page).evaluate((e: HTMLTextAreaElement) => e.setSelectionRange(6, 6));
  await three(page);
  await add(page).click();
  await expect(chips(page)).toHaveText(['3 notes · README.md, list.rs×']);
  await expect(cards(page)).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue('Please repair these.');
  expect(await composer(page).evaluate((e: HTMLTextAreaElement) => e.selectionStart)).toBe(6);
  await chips(page).getByRole('button', { name: 'Back to the diff' }).click();
  await expect(chips(page)).toHaveCount(0);
  await expect(cards(page)).toHaveCount(3);
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await write(page, 'src/list.rs', 7, 'One more.');
  await expect(count(page)).toHaveText('1 note');
  await add(page).click();
  await expect(chips(page)).toHaveText(['4 notes · README.md, list.rs×']);
  await composer(page).press('Enter');
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text).toBe(
    [
      'Please repair these.', '', '4 notes on lines of the diff:',
      '> File: README.md', '> Line 3 (added): A small list with a lock.', '> Note: Say which lock.', '>',
      '> File: src/list.rs', '> Line 4 (added): let mut list = lock.write();', '> Note: What if it is poisoned?', '>',
      '> File: src/list.rs', '> Line 5 (added): ' + LIMIT, '> Note: Why 500?', '>',
      '> File: src/list.rs', '> Line 7 (added): }', '> Note: One more.',
    ].join('\n'),
  );
  await expect(chips(page)).toHaveCount(0);
  await expect(cards(page)).toHaveCount(0);
  await page.reload();
  await diff(page);
  await expect(cards(page)).toHaveCount(0); // sent: not kept for a second time
});

test('notes_refused_send_gives_the_chip_back: the words, the chip and, behind its x, the notes', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await wire(page, (r) => (r.op === 'send_text' ? { Ok: { type: 'ack' } } : r.op === 'send_keys' ? { Err: 'a request you have not seen is pending' } : undefined));
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await composer(page).fill('look');
  await composer(page).press('Enter');
  await expect(composer(page)).toHaveValue('look');
  await expect(chips(page)).toHaveText(['1 note · list.rs×']);
  await chips(page).getByRole('button', { name: 'Back to the diff' }).click();
  await expect(words(page)).toHaveText(['Why 500?']);
});

test('notes_background_send_takes_them: the new session gets them and they do not come back', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const sent = await wire(page, (r) => (r.op === 'start' ? { Ok: { type: 'started', session: { ...s, id: 'new-one', kind: 'claude', project: s.cwd } } } : r.op === 'agent_prompt' ? { Ok: { type: 'ack' } } : undefined));
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await composer(page).fill('look');
  await composer(page).press('Meta+Enter');
  await expect.poll(() => sent.find((r) => r.op === 'agent_prompt')).toMatchObject({ id: 'new-one', text: 'look\n\n1 note on lines of the diff:\n> File: src/list.rs\n> Line 5 (added): ' + LIMIT + '\n> Note: Why 500?' });
  await expect(chips(page)).toHaveCount(0);
  await expect(cards(page)).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
});

test('notes_survive: another session and a reload; those in the chip are in the Diff again', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const other = chatCore.chat('other', true, false, 'demo');
  await open(page, s.id);
  await three(page);
  await page.locator('.tab[data-tab="' + other.id + '"]').click();
  await expect(bar(page)).toHaveCount(0);
  await page.locator('.tab[data-tab="' + s.id + '"]').click();
  await expect(count(page)).toHaveText('3 notes');
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await page.reload();
  await diff(page);
  await expect(cards(page)).toHaveCount(3);
  await expect(chips(page)).toHaveCount(0);
  await expect(above(cards(page).last())).toContainText(LIMIT);
});

test('notes_in_two_windows: both show the same notes, and none is written over', async ({ page, chatCore, context }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await write(page, 'src/list.rs', 4, 'from one');
  const two = await context.newPage();
  await two.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, chatCore.boot());
  await open(two, s.id);
  await expect(cards(two)).toHaveCount(1);
  await write(two, 'src/list.rs', 5, 'from two');
  await expect(words(page)).toHaveText(['from one', 'from two']);
  await write(page, 'README.md', 3, 'from one again');
  await expect(cards(two)).toHaveCount(3);
});

test('one_note_in_two_windows: a field nobody typed in saves nothing, words typed in both stay, and a chip that comes back keeps newer words', async ({ page, chatCore, context }) => {
  const s = session(chatCore);
  const other = chatCore.chat('other', true, false, 'demo');
  await wire(page, (r) => (r.op === 'send_text' ? { Ok: { type: 'ack' } } : r.op === 'send_keys' ? { Err: 'a request you have not seen is pending' } : undefined));
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  const two = await context.newPage();
  await two.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, chatCore.boot());
  await open(two, s.id);
  await cards(page).getByRole('button', { name: 'Edit' }).click();
  await expect(field(page, 'src/list.rs', 5)).toBeFocused();
  await reword(two, 'newer');
  await expect(words(two)).toHaveText(['newer']);
  await page.locator('.tab[data-tab="' + other.id + '"]').click();
  await expect(bar(page)).toHaveCount(0);
  await page.locator('.tab[data-tab="' + s.id + '"]').click();
  await expect(words(page)).toHaveText(['newer']);
  await expect(words(two)).toHaveText(['newer']);
  // Typed in both.
  await cards(page).getByRole('button', { name: 'Edit' }).click();
  await field(page, 'src/list.rs', 5).fill('typed in one');
  await reword(two, 'typed in two');
  await expect(words(two)).toHaveText(['typed in two']);
  await field(page, 'src/list.rs', 5).press('Enter');
  await expect(words(page)).toHaveText(['typed in two', 'typed in one']);
  // The chip holds the words of its press; the other window writes newer ones, and the send is refused.
  await add(page).click();
  await expect(chips(page)).toHaveText(['2 notes · list.rs×']);
  await reword(two, 'newest');
  await expect(words(two)).toHaveText(['typed in two', 'newest']);
  await composer(page).fill('look');
  await composer(page).press('Enter');
  await expect(composer(page)).toHaveValue('look');
  await expect(chips(page)).toHaveText(['2 notes · list.rs×']);
  await chips(page).getByRole('button', { name: 'Back to the diff' }).click();
  await expect(cards(page).filter({ hasText: 'newest' })).toHaveCount(1);
  await expect(cards(page).filter({ hasText: 'typed in one' })).toHaveCount(0);
  await expect(cards(two).filter({ hasText: 'newest' })).toHaveCount(1);
});

test('notes_added_during_a_send_wait_for_the_next: a send takes the chips of its press', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const { held, go } = gate();
  const sent = await wire(page, undefined, (r) => (r.op === 'image_put' ? held : undefined));
  await open(page, s.id);
  await write(page, 'README.md', 3, 'Say which lock.');
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await attach(page);
  await composer(page).fill('look');
  await composer(page).press('Enter');
  await expect.poll(() => sent.some((r) => r.op === 'image_put')).toBe(true);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await add(page).click();
  await expect(chips(page)).toHaveText(['2 notes · README.md, list.rs×']);
  go();
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text).toContain('> Note: Say which lock.');
  expect(sent.find((r) => r.op === 'send_text')!.text).not.toContain('Why 500?');
  await expect(chips(page)).toHaveText(['1 note · list.rs×']);
  await expect(cards(page)).toHaveCount(0);
  await chips(page).getByRole('button', { name: 'Back to the diff' }).click();
  await expect(words(page)).toHaveText(['Why 500?']);
});

test('notes_chip_taken_away_during_a_send: it does not go, and its notes are in the Diff', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const { held, go } = gate();
  const sent = await wire(page, undefined, (r) => (r.op === 'image_put' ? held : undefined));
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await attach(page);
  await composer(page).fill('look');
  await composer(page).press('Enter');
  await expect.poll(() => sent.some((r) => r.op === 'image_put')).toBe(true);
  await chips(page).getByRole('button', { name: 'Back to the diff' }).click();
  go();
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text).toContain('look');
  expect(sent.find((r) => r.op === 'send_text')!.text).not.toContain('Why 500?');
  await expect(words(page)).toHaveText(['Why 500?']);
});

test('notes_slow_add_leaves_the_focus: the chip comes, and the words go on in the field where the user is', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const { held, go } = gate();
  let slow = false;
  await wire(page, undefined, (r) => (slow && r.op === 'diff_file' ? held : undefined));
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  slow = true;
  await add(page).click();
  await pen(page, 'README.md', 3);
  await page.keyboard.type('Say');
  go();
  await expect(chips(page)).toHaveText(['1 note · list.rs×']);
  await page.waitForTimeout(200); // the focus moves in a timer
  await page.keyboard.type(' which');
  await expect(field(page, 'README.md', 3)).toHaveValue('Say which');
  await expect(composer(page)).toHaveValue('');
});

test('note_open_in_a_slow_add_stays: its field keeps the words and the focus, the other notes go into the chip', async ({ page, chatCore }) => {
  const s = session(chatCore);
  const { held, go } = gate();
  let slow = false;
  await wire(page, undefined, (r) => (slow && r.op === 'diff_file' ? held : undefined));
  await open(page, s.id);
  await write(page, 'README.md', 3, 'Say which lock.');
  await write(page, 'src/list.rs', 5, 'Why 500?');
  slow = true;
  await add(page).click();
  await cards(page).filter({ hasText: 'Why 500?' }).getByRole('button', { name: 'Edit' }).click();
  await field(page, 'src/list.rs', 5).fill('Make it');
  go();
  await expect(chips(page)).toHaveText(['1 note · README.md×']);
  await page.waitForTimeout(200); // the focus moves in a timer
  await page.keyboard.type(' a constant.');
  await expect(field(page, 'src/list.rs', 5)).toHaveValue('Make it a constant.');
  await page.keyboard.press('Enter');
  await expect(words(page)).toHaveText(['Make it a constant.']);
  await expect(count(page)).toHaveText('1 note');
});

test('note_changed_before_the_other_window_hears: both texts stay', async ({ page, chatCore, context }) => {
  const s = session(chatCore);
  // This window never hears that the other one wrote.
  await page.addInitScript(() => window.addEventListener('storage', (e) => e.stopImmediatePropagation()));
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  const two = await context.newPage();
  await two.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, chatCore.boot());
  await open(two, s.id);
  await cards(page).getByRole('button', { name: 'Edit' }).click();
  await field(page, 'src/list.rs', 5).fill('typed in one');
  await reword(two, 'typed in two');
  await expect(words(two)).toHaveText(['typed in two']);
  await field(page, 'src/list.rs', 5).press('Enter');
  await expect(words(page)).toHaveText(['typed in two', 'typed in one']);
  await expect(words(two)).toHaveText(['typed in two', 'typed in one']);
});

test('notes_not_saved_says_so: while the browser storage takes no write, the notes stay in the window and the bar says it', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await page.addInitScript(() => {
    const real = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key: string, value: string) {
      if ((window as any).full && key.startsWith('nunchiro.diff.notes')) throw new DOMException('full', 'QuotaExceededError');
      real.call(this, key, value);
    };
  });
  await open(page, s.id);
  await page.evaluate(() => void ((window as any).full = true));
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await expect(bar(page).getByRole('alert')).toContainText('Not saved:');
  await write(page, 'src/list.rs', 7, 'Else what?');
  await expect(words(page)).toHaveText(['Why 500?', 'Else what?']);
  await page.evaluate(() => void ((window as any).full = false));
  await write(page, 'README.md', 3, 'Say which lock.');
  await expect(bar(page).getByRole('alert')).toHaveCount(0);
  await page.reload();
  await diff(page);
  await expect(count(page)).toHaveText('3 notes');
});

test('note_pencils_have_their_own_names: a removed and an added line with one number', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  const pencil = (name: string) => file(page, 'README.md').getByRole('button', { name, exact: true });
  await expect(pencil('Note on line 3')).toHaveCount(1);
  await pencil('Note on line 3 · removed').focus();
  await page.keyboard.press('Enter');
  await expect(field(page, 'README.md', 3, ' · removed')).toBeFocused();
});

test('notes_follow_a_resumed_session: they move with the draft to the new id, and so do the words in an open field', async ({ page, chatCore }) => {
  const s = session(chatCore);
  let resumed = false;
  const shows: (() => void)[] = []; // the window has a second link, for the chat, which gets no snapshot
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    // The core knows only the first id: the Diff of the resumed session is read with it.
    ws.onMessage((m) => server.send(typeof m === 'string' ? m.replaceAll(s.id + '-2', s.id) : m));
    let last = '';
    const show = () => {
      if (!last) return;
      const snap = JSON.parse(last);
      ws.send(resumed ? JSON.stringify({ ...snap, sessions: snap.sessions.map((x: any) => (x.id === s.id ? { ...x, id: s.id + '-2', resumed_from: [s.id] } : x)) }) : last);
    };
    shows.push(show);
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      last = m;
      show();
    });
  });
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await pen(page, 'src/list.rs', 4);
  await page.keyboard.type('Poisoned?');
  resumed = true;
  shows.forEach((show) => show());
  await expect(page.locator('.tab[data-tab="' + s.id + '-2"]')).toBeVisible();
  await expect(count(page)).toHaveText('2 notes');
  await expect(words(page)).toHaveText(['Poisoned?', 'Why 500?']);
});

test('open_field_becomes_a_note: another pencil, a line that is gone, a scroll, the Add button and a reload keep its words', async ({ page, chatCore }) => {
  const names = Array.from({ length: 20 }, (_, i) => 'src/z' + String(i).padStart(2, '0') + '.ts');
  const each = (body: string) => Object.fromEntries(names.map((p) => [p, body]));
  const s = session(chatCore, { 'README.md': README, 'src/list.rs': RS, ...each('export const a = 1;\n') }, { 'README.md': README2, 'src/list.rs': RS2, ...each('export const a = 1;\n' + 'export const b = 2;\n'.repeat(12)) });
  await open(page, s.id);
  await pen(page, 'src/list.rs', 7);
  await page.keyboard.type('one');
  await pen(page, 'src/list.rs', 5);
  await expect(words(page)).toHaveText(['one']);
  await page.keyboard.type('two');
  // The line of the open field goes: the words are a note at the top of the file.
  put(s.cwd, { 'src/list.rs': RS2.replace('500', '400') });
  await refresh(page);
  await expect(file(page, 'src/list.rs').locator('.dgone .notecard')).toContainText('two');
  await expect(field(page, 'src/list.rs', 5)).toHaveCount(0);
  // The field scrolls out of the view.
  await pen(page, 'README.md', 3);
  await page.keyboard.type('three');
  const stack = dock(page).locator('.dstack');
  await stack.hover();
  await page.mouse.wheel(0, 20_000);
  await expect(field(page, 'README.md', 3)).toHaveCount(0);
  await expect(count(page)).toHaveText('3 notes');
  await page.mouse.wheel(0, -20_000);
  await expect(file(page, 'README.md').locator('.notecard')).toContainText('three');
  // The Add button takes the open field too.
  await pen(page, 'src/list.rs', 7);
  await page.keyboard.type('four');
  await add(page).click();
  await expect(chips(page)).toHaveText(['4 notes · README.md, list.rs×']);
  await pen(page, 'src/list.rs', 7);
  await page.keyboard.type('five');
  await page.reload();
  await expect(count(page)).toHaveText('5 notes');
});

test('note_line_changed_goes_to_the_top: with the old line; it returns when the line is back', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  // Moved by two lines: the note goes with its line.
  put(s.cwd, { 'src/list.rs': 'use std::io;\nuse std::env;\n' + RS2 });
  await refresh(page);
  await expect(file(page, 'src/list.rs').getByRole('button', { name: 'Note on line 7' })).toHaveCount(1);
  await expect(above(cards(page))).toContainText(LIMIT);
  put(s.cwd, { 'src/list.rs': RS2.replace('500', '400') });
  await refresh(page);
  const top = file(page, 'src/list.rs').locator('.dgone .notecard');
  await expect(top).toContainText('Line 5 has changed since this note: ' + LIMIT);
  await expect(top.locator('code')).toHaveText(LIMIT);
  put(s.cwd, { 'src/list.rs': RS2 });
  await refresh(page);
  await expect(above(cards(page))).toContainText(LIMIT);
  await expect(top).toHaveCount(0);
});

test('note_file_left_the_diff: the note stands at the top of the Diff with its file, also when no file is left', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  put(s.cwd, { 'src/list.rs': RS });
  await refresh(page);
  const top = dock(page).locator('.dgone .notecard');
  await expect(top).toContainText('src/list.rs');
  await expect(top).toContainText('Line 5 has changed since this note: ' + LIMIT);
  put(s.cwd, { 'README.md': README });
  await refresh(page);
  await expect(file(page, 'README.md')).toHaveCount(0);
  await top.getByRole('button', { name: 'Edit' }).click();
  await field(page, 'src/list.rs', 5).fill('Why was it 500?');
  await page.keyboard.press('Enter');
  await expect(top).toContainText('Why was it 500?');
  await add(page).click();
  await expect(chips(page)).toHaveText(['1 note · list.rs×']);
});

test('note_after_a_commit: the Diff compares with the start of the session, so the note stays at its line', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  git(s.cwd, 'commit', '-qam', 'work');
  await dock(page).getByRole('button', { name: 'Refresh Diff' }).click();
  await expect(above(cards(page))).toContainText(LIMIT);
  await expect(dock(page).locator('.dgone')).toHaveCount(0);
});

test('notes_add_reads_again: the message has the line of now with no refresh before; a failed read keeps the notes', async ({ page, chatCore }) => {
  const s = session(chatCore);
  let broken = false;
  const sent = await wire(page, (r) => (broken && r.op === 'diff_file' ? { Err: 'the disk is away' } : undefined));
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await write(page, 'src/list.rs', 7, 'Else what?');
  put(s.cwd, { 'src/list.rs': 'use std::io;\n' + RS2.replace('500', '400') });
  broken = true;
  await add(page).click();
  await expect(bar(page).getByRole('alert')).toBeVisible();
  await expect(chips(page)).toHaveCount(0);
  await expect(count(page)).toHaveText('2 notes');
  broken = false;
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await composer(page).press('Enter');
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text).toBe(
    [
      '2 notes on lines of the diff:',
      '> File: src/list.rs', '> Line 5 (number in the new file) has changed since this note. It was: ' + LIMIT, '> Note: Why 500?', '>',
      '> File: src/list.rs', '> Line 8 (added): }', '> Note: Else what?',
    ].join('\n'),
  );
});

test('notes_split_fold_and_whitespace: a removed line in Split and Unified; Hide whitespace and a closed file lose no note', async ({ page, chatCore }) => {
  const s = session(chatCore, { 'a.ts': 'const a = 1;\nconst b = 1;\n' }, { 'a.ts': '  const a = 1;\nconst b = 2;\n' });
  const sent = await wire(page);
  await open(page, s.id);
  const view = page.getByRole('region', { name: 'Diff view' });
  await view.getByRole('button', { name: 'Split' }).click();
  await file(page, 'a.ts').locator('td.del.n').last().getByRole('button').focus();
  await page.keyboard.press('Enter');
  await page.keyboard.type('old one');
  await page.keyboard.press('Enter');
  await expect(above(cards(page)).locator('td.del.c')).toContainText('const b = 1;');
  await view.getByRole('button', { name: 'Unified' }).click();
  await expect(above(cards(page))).toContainText('const b = 1;');
  await write(page, 'a.ts', 1, 'spaces');
  // Hide whitespace keeps line 1 as an unchanged line: the note stays there.
  await view.getByRole('button', { name: 'Hide whitespace changes' }).click();
  await expect(above(cards(page).filter({ hasText: 'spaces' }))).toContainText('const a = 1;');
  await file(page, 'a.ts').getByRole('button', { name: 'Collapse a.ts' }).click();
  await expect(count(page)).toHaveText('2 notes');
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await composer(page).press('Enter');
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text).toContain('> Line 2 (removed, number in the old file): const b = 1;');
});

test('notes_ended_agent_cannot_add: notes can be written and stay, the button says why it is off', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await write(page, 'src/list.rs', 5, 'Why 500?');
  await expect(add(page)).not.toHaveAttribute('aria-disabled', 'true');
  chatCore.cli('session', 'send-text', s.id, 'EXIT\r');
  await expect(add(page)).toHaveAttribute('aria-disabled', 'true');
  await expect(add(page)).toHaveAttribute('data-tip', 'Notes can be added only while the agent is running.');
  await add(page).click({ force: true });
  await expect(chips(page)).toHaveCount(0);
  await write(page, 'src/list.rs', 4, 'later');
  await expect(count(page)).toHaveText('2 notes');
});

test('notes_keyboard_only: write, edit, delete, add and take back without a mouse', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await three(page);
  await cards(page).first().getByRole('button', { name: 'Edit' }).focus();
  await page.keyboard.press('Enter');
  await expect(field(page, 'README.md', 3)).toBeFocused();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type('Which one?');
  await page.keyboard.press('Enter');
  await expect(file(page, 'README.md').getByRole('button', { name: 'Note on line 3' }).last()).toBeFocused();
  for (const left of [2, 1]) {
    await cards(page).first().getByRole('button', { name: 'Delete note' }).focus();
    await page.keyboard.press('Enter');
    await expect(cards(page)).toHaveCount(left);
    await expect(cards(page).first().getByRole('button', { name: 'Delete note' })).toBeFocused();
  }
  await add(page).focus();
  await page.keyboard.press('Enter');
  await expect(composer(page)).toBeFocused();
  await chips(page).getByRole('button', { name: 'Back to the diff' }).focus();
  await page.keyboard.press('Enter');
  await expect(words(page)).toHaveText(['Why 500?']);
});

test('notes_ime: the Enter and Escape that end a syllable change nothing', async ({ page, chatCore }) => {
  const s = session(chatCore);
  await open(page, s.id);
  await pen(page, 'src/list.rs', 5);
  const f = field(page, 'src/list.rs', 5);
  await f.fill('이 줄 확인');
  await imeKeydown(f, 'Enter');
  await imeKeydown(f, 'Escape');
  await expect(f).toHaveValue('이 줄 확인');
  await expect(cards(page)).toHaveCount(0);
  await f.press('Enter');
  await expect(words(page)).toHaveText(['이 줄 확인']);
});

test('notes_on_other_machines: the chats of a second and a third Mac keep their own notes, read and sent over there', async ({ page, chatCore }) => {
  const a = session(chatCore);
  const b = chatCore.chat('other', true, false, 'demo');
  const on: Record<string, string> = { [a.id]: 'mac2', [b.id]: 'mac3' };
  const seen: { machine?: string; op: string; session?: string; text?: string }[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request;
      const inner = r?.op === 'remote' ? r.request : r;
      if (inner) seen.push({ machine: r.machine, op: inner.op, session: inner.session ?? inner.id, text: inner.text });
      server.send(r?.op === 'remote' ? JSON.stringify({ ...msg, request: inner }) : m);
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      ws.send(msg?.event === 'snapshot' ? JSON.stringify({ ...msg, sessions: msg.sessions.map((x: any) => ({ ...x, machine: on[x.id] })) }) : m);
    });
  });
  await open(page, a.id);
  await write(page, 'src/list.rs', 5, 'on the second');
  await open(page, b.id);
  await expect(cards(page)).toHaveCount(0);
  await write(page, 'src/list.rs', 5, 'on the third');
  seen.length = 0;
  await add(page).click();
  await expect(chips(page)).toHaveCount(1);
  await composer(page).press('Enter');
  await expect.poll(() => seen.find((r) => r.op === 'send_text')?.text).toContain('> Note: on the third');
  const mine = seen.filter((r) => /^diff_/.test(r.op) || r.op === 'send_text');
  expect(mine.filter((r) => r.session !== b.id || (/^diff_/.test(r.op) && r.machine !== 'mac3'))).toEqual([]);
  expect(mine.find((r) => r.op === 'send_text')!.text).not.toMatch(/mac3|\/demo/);
  await open(page, a.id);
  await expect(words(page)).toHaveText(['on the second']);
});

const catalog = (name: string, text: string) => ({ id: 'catalog:' + name, name, colors: parseGhostty(text) });
const LOOKS: [string, 'light' | 'dark', object?][] = [
  ['light', 'light'],
  ['dark', 'dark'],
  ['Catppuccin Latte', 'light', catalog('Catppuccin Latte', THEMES['Catppuccin Latte'])],
  ['Catppuccin Mocha', 'dark', catalog('Catppuccin Mocha', THEMES['Catppuccin Mocha'])],
  ['an imported theme', 'dark', { id: 'imported:Fake Dusk', name: 'Fake Dusk', colors: colors('#2a1b3d', '#e8e3f0') }],
];
for (const [name, colorScheme, theme] of LOOKS)
  test('notes_read_in_' + name.replace(/\W+/g, '_') + ': card, old line, bar and chip have a contrast of 4.5:1', async ({ page, chatCore }) => {
    await page.emulateMedia({ colorScheme });
    if (theme) await page.addInitScript((t) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: t })), theme);
    const s = session(chatCore);
    await open(page, s.id);
    await write(page, 'README.md', 3, 'chip words');
    await add(page).click();
    await expect(chips(page)).toHaveCount(1);
    await write(page, 'src/list.rs', 7, 'card words' + ' that go on and on'.repeat(12));
    await write(page, 'src/list.rs', 5, 'changed words');
    put(s.cwd, { 'src/list.rs': RS2.replace('500', '400') });
    await refresh(page);
    await expect(dock(page).locator('.dgone .notecard')).toBeVisible();
    const own = (l: string) => /card words|changed words|has changed since|list\.len\(\) > 500|^2 notes$|^1 note · |^(Edit|Delete all|Add to message|×)$/.test(l.split('\t')[3]);
    expect((await page.evaluate(lowContrast)).filter(own)).toEqual([]);
    // Each card is in the view, also when the code is wider, and a long note wraps inside it.
    const d = (await dock(page).locator('.dstack').boundingBox())!;
    for (const card of await cards(page).all()) {
      const c = (await card.boundingBox())!;
      expect(c.x).toBeGreaterThanOrEqual(d.x);
      expect(c.x + c.width).toBeLessThanOrEqual(d.x + d.width);
      expect(await card.locator('> span').evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
    }
  });
