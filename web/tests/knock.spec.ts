// The knock: messages of other senders that wait for a gap show as one quiet line above the input box of their chat. A press
// opens the list: each message whole, with why it waits, and Send now, Attach to my next prompt and Later. The composer
// shows an attached message as a chip, and tells the core when the owner types (at most every 2 s). The rows are written into
// the core's snapshots here (the fake agent cannot make another sender's row wait); the choices are read off the window's
// socket and answered there.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { apply, row, setup } from './knock-seed';
import { lowContrast } from './contrast-scan';

const line = (app: Page) => app.locator('.composer .wm-line');
const items = (app: Page) => app.locator('.composer .wm-i');
const WORDS = ['Tests are green. Next step?', 'No must-fix.', 'The red test shows the fault.', 'Two small notes.', 'Ready.', 'Correct.'];
type Scene = Awaited<ReturnType<typeof setup>>;
/** `n` messages wait on the worker, whose chat is in front; `waits` gives the reason of each. */
async function waiting({ w, lead, worker }: Scene, n: number, waits: (string | undefined)[] = []) {
  w.edit = (s) => {
    if (s.id === lead.id) s.teammate = 'ada';
    if (s.id !== worker.id) return;
    s.send_queue = WORDS.slice(0, n).map((words, i) => row(`k${i}`, i ? 'core' : lead.id, words));
    s.send_waits = Object.fromEntries(s.send_queue.flatMap((r, i) => (waits[i] ? [[r.id, waits[i]!]] : [])));
  };
  w.again();
}
const front = (app: Page, id: string) => app.locator(`.tab[data-tab="${id}"]`).click();

test('waiting_line_counts: no line at 0, one at 1, one line for 6; it stands above the box, and no row or tab has a mark', async ({ app, core }) => {
  const s = await setup(app, core);
  await front(app, s.worker.id);
  await waiting(s, 0);
  await expect(app.locator('.composer textarea')).toBeVisible();
  await expect(line(app)).toHaveCount(0);
  await waiting(s, 1, ['typing']);
  await expect(line(app)).toHaveAccessibleName('1 message waiting Goes in when you pause typing.');
  await waiting(s, 6, ['later', 'turn', 'turn', 'turn', 'turn', 'turn']);
  await expect(line(app)).toHaveCount(1);
  await expect(line(app)).toHaveAccessibleName('6 messages waiting Goes in when this turn ends.'); // the first that is not "Later"
  const [l, b] = [(await line(app).boundingBox())!, (await app.locator('.composer .cbox').boundingBox())!];
  expect(l.y + l.height).toBeLessThanOrEqual(b.y);
  expect(Math.abs(l.width - b.width)).toBeLessThanOrEqual(1);
  await expect(app.locator('.knock, .knocks, .kmore')).toHaveCount(0);
  // In a narrow chat the reason is cut, never the number.
  await app.locator('.composer').evaluate((e: HTMLElement) => (e.style.width = '240px'));
  expect(await line(app).locator('b').evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  expect(await line(app).evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
  await waiting(s, 0);
  await expect(line(app)).toHaveCount(0);
});

test('waiting_line_reasons: each reason in its words, and none that is not true', async ({ app, core }) => {
  const s = await setup(app, core);
  await front(app, s.worker.id);
  for (const [why, words] of [
    ['typing', 'Goes in when you pause typing.'],
    ['turn', 'Goes in when this turn ends.'],
    ['direct', 'Waiting: you are typing in the terminal.'],
    ['terminal_text', 'Waiting: your text is in the terminal.'],
    ['later', 'Later: after your next prompt.'],
    ['switch', 'Waiting for the model change.'],
    ['dialog', 'The agent waits for an answer.'],
    ['stopping', 'Stopping the turn. This goes in next.'],
    ['stop_slow', 'Stopping the turn. This goes in next.'],
    ['stuck', 'Not delivered: the agent is stuck. It goes when the agent runs again.'],
  ]) {
    await waiting(s, 1, [why]);
    await expect(line(app).locator('.wm-why')).toHaveText(words);
  }
});

test('a_reason_of_the_core_without_words_is_shown_as_it_is: in the line and, whole, in the list', async ({ app, core }) => {
  const s = await setup(app, core);
  await front(app, s.worker.id);
  const why = 'this message is too long together with the skills of role Builder: 65 KiB, the limit is 64 KiB. Shorten the message.'; // role_skills_tests.rs
  await waiting(s, 1, [why]);
  await expect(line(app).locator('.wm-why')).toHaveText(why);
  await line(app).click();
  await expect(items(app).getByText(why)).toBeVisible();
});

test('attached_message_stays_in_the_list: with its reason, Send now and Later', async ({ app, core }) => {
  const s = await setup(app, core);
  await front(app, s.worker.id);
  await waiting(s, 2, ['attached', 'turn']);
  await expect(line(app)).toHaveAccessibleName('2 messages waiting Goes in when this turn ends.');
  await line(app).click();
  const first = items(app).first();
  await expect(first).toContainText('Attached to your next prompt.');
  await expect(first.getByRole('button')).toHaveText(['Send now', 'Later']);
  await expect(app.locator('.composer .kchip')).toHaveCount(1);
});

test('question_stays_on_screen_with_the_list_open: a tall question in a low window keeps its place under the top of the output', async ({ app, core }) => {
  await app.setViewportSize({ width: 1280, height: 560 });
  const s = await setup(app, core);
  await front(app, s.worker.id);
  WORDS[0] = 'A long line of words.\n'.repeat(30);
  await waiting(s, 6, ['dialog']);
  const queue = s.w.edit!;
  s.w.edit = (x) => {
    queue(x);
    if (x.id === s.worker.id) Object.assign(x, { pending: [{ id: 'd-tall', session_id: x.id, scope: 'turn', kind: 'question', text: `Which way?\n${'One more line of the question.\n'.repeat(40)}`, choices: [], observed_at: Date.now() - 60_000, actionable: true }] });
  };
  s.w.again();
  const dock = app.locator('.composer > .dock');
  await expect(dock.locator('.deccard')).toBeVisible();
  const over = () => app.evaluate(() => document.querySelector('.composer > .dock')!.getBoundingClientRect().top - document.querySelector('.chat:not([data-off]) .cscroll')!.getBoundingClientRect().top);
  await expect.poll(over).toBeGreaterThanOrEqual(0);
  await line(app).click();
  await expect(items(app)).toHaveCount(6);
  await expect.poll(over).toBeGreaterThanOrEqual(0);
  const b = (await dock.boundingBox())!;
  expect(b.height).toBeGreaterThanOrEqual(80); // still a card to read and answer
});

for (const [what, n, why] of [['six long messages', 6, 'dialog'], ['one attached message', 1, 'attached']] as const)
  test(`question_keeps_its_room_over_a_tall_draft: ${what}`, async ({ app, core }) => {
    await app.setViewportSize({ width: 1280, height: 560 });
    const s = await setup(app, core);
    await front(app, s.worker.id);
    WORDS[0] = 'A long line of words.\n'.repeat(30);
    await waiting(s, n, [why]);
    const queue = s.w.edit!;
    s.w.edit = (x) => {
      queue(x);
      if (x.id === s.worker.id) Object.assign(x, { pending: [{ id: 'd-tall', session_id: x.id, scope: 'turn', kind: 'question', text: `Which way?\n${'One more line of the question.\n'.repeat(40)}`, choices: [], observed_at: Date.now() - 60_000, actionable: true }] });
    };
    s.w.again();
    await expect(app.locator('.composer > .dock .deccard')).toBeVisible();
    /** The card's top under the top of the output, its height, and the room between the output's top and the composer. */
    const at = () => app.evaluate(() => {
      const dock = document.querySelector('.composer > .dock')!.getBoundingClientRect();
      const top = document.querySelector('.chat:not([data-off]) .cscroll')!.getBoundingClientRect().top;
      return { under: dock.top - top, high: dock.height, room: dock.bottom - top };
    });
    const whole = async () => {
      await expect.poll(async () => (await at()).under).toBeGreaterThanOrEqual(0);
      expect((await at()).high).toBeGreaterThanOrEqual(80); // still a card to read and answer
      await expect(line(app)).toBeInViewport({ ratio: 1 });
    };
    const draft = app.locator('.composer textarea[data-draft-for]');
    const type = (lines: number) => draft.fill(Array(lines).fill('A line of the draft.').join('\n'));
    let lines = 1;
    while (lines < 14 && (await at()).room > 180) await type(++lines);
    const { room } = await at();
    expect(room).toBeGreaterThanOrEqual(150); // the card has its place while the list is closed
    expect(room).toBeLessThanOrEqual(220); // and an open list of 112 px would take it
    await whole();
    await line(app).click();
    await expect(line(app)).toHaveAttribute('aria-expanded', 'true');
    await whole();
    // The draft changes while the list is open.
    await type(1);
    await expect(items(app).first()).toBeVisible();
    await type(lines);
    await whole();
    // Next to nothing is left: the line stays and the list takes no room.
    await app.setViewportSize({ width: 1280, height: 560 - Math.floor(room - 130) });
    await whole();
    await expect(app.locator('.composer .wm-list')).toBeHidden();
    await expect(draft).toHaveValue(/^A line of the draft\./);
  });

test('waiting_list: a press shows every message, each can be read whole, and each choice sends its one request', async ({ app, core }) => {
  const s = await setup(app, core);
  await front(app, s.worker.id);
  WORDS[1] = `No must-fix. ${'x'.repeat(400)}`;
  await waiting(s, 6, ['typing', 'later']);
  await line(app).click();
  await expect(line(app)).toHaveAttribute('aria-expanded', 'true');
  await expect(items(app)).toHaveCount(6);
  const first = items(app).first();
  await expect(first.locator('.wm-t')).toBeVisible();
  await expect(first.locator('summary')).toContainText('Ada');
  await items(app).nth(1).locator('summary').click();
  await expect(items(app).nth(1).locator('.wm-t')).toHaveText(WORDS[1]);
  await expect(first.locator('.wm-t')).toBeHidden(); // one at a time
  await expect(items(app).nth(1).getByRole('button', { name: 'Later' })).toHaveCount(0); // it is "Later" already
  await first.locator('summary').click();
  // Who sent it, as in the tree: a bot's own face, the app's glyph for the core.
  await expect(first.locator('summary .face')).toBeVisible();
  await expect(items(app).nth(1).locator('summary .kglyph')).toHaveText('N');
  // The small lines (its time, its reason) are text: 4.5:1 or more, as the rest of the list.
  const smalls = (await app.locator('.wm-list small').allInnerTexts()).map((x) => x.trim()).filter(Boolean);
  expect(smalls).toContain('Goes in when you pause typing.');
  const faint = await app.evaluate(lowContrast);
  expect(faint.filter((l) => /wm-/.test(l) || (l.split('\t')[2] === 'small.' && smalls.includes(l.split('\t').at(-1)!.trim())))).toEqual([]);
  for (const [name, op] of [['Send now', 'send_now'], ['Attach to my next prompt', 'send_attach'], ['Later', 'send_later']] as const) {
    await first.getByRole('button', { name }).click();
    await expect.poll(() => s.w.sent.filter((r) => r.op === op)).toEqual([{ op, id: s.worker.id, send: 'k0' }]);
    await expect(items(app)).toHaveCount(6); // the list stays for the next one
  }
  // The list is part of the composer: it scrolls in itself and never leaves the window.
  const list = (await app.locator('.composer .wm-list').boundingBox())!;
  expect(list.y).toBeGreaterThanOrEqual(0);
});

test('waiting_list_by_keyboard: Enter opens it, Tab reaches a message and its choices, Escape closes it and returns to the line', async ({ app, core, browserName }) => {
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab'; // WebKit's Tab skips buttons, as Safari's does
  const s = await setup(app, core);
  await front(app, s.worker.id);
  await waiting(s, 2, ['typing', 'turn']);
  await line(app).focus();
  await app.keyboard.press('Enter');
  await expect(app.getByRole('group', { name: '2 messages waiting' })).toBeVisible();
  await app.keyboard.press(tab);
  await expect(items(app).first().locator('summary')).toBeFocused();
  await app.keyboard.press(tab);
  await expect(items(app).first().getByRole('button', { name: 'Send now' })).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(items(app)).toHaveCount(0);
  await expect(line(app)).toBeFocused();
  // The last message goes: so does the line, and the focus goes to the box.
  await app.keyboard.press('Enter');
  await waiting(s, 1, ['typing']);
  await expect(items(app)).toHaveCount(1);
  await items(app).getByRole('button', { name: 'Send now' }).click();
  await expect(app.locator('.composer textarea')).toBeFocused();
  // Another message later does not open the list by itself.
  await waiting(s, 0);
  await expect(line(app)).toHaveCount(0);
  await waiting(s, 1, ['turn']);
  await expect(line(app)).toHaveAttribute('aria-expanded', 'false');
});

const layoutOf = (core: Core, ...widgets: string[]) => fs.writeFileSync(path.join(core.home, 'layout.toml'), `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n${widgets.map((w, i) => `\n[[root.children]]\nid = "z${i}"\nwidgets = ["${w}"]\n`).join('')}`);
for (const at of ['chat', 'Schedules', 'hidden composer', 'no composer zone', 'another chat\'s pinned composer', 'its own pinned composer'] as const)
  test(`knock_open_always_shows_the_list: the command opens it with ${at} in front`, async ({ app, core }) => {
    if (at === 'no composer zone') layoutOf(core, 'terminal', 'files'); // a split has two zones or more
    if (at.endsWith('pinned composer')) layoutOf(core, 'terminal', at.startsWith('its') ? 'composer@lead' : 'composer@parser-fix');
    const s = await setup(app, core);
    // An ordinary session of the main folder: it has a tab and no row in the tree.
    await front(app, s.lead.id);
    s.w.edit = (x) => {
      if (x.id !== s.lead.id) return;
      x.send_queue = [row('k0', 'core', 'one'), row('k1', 'core', 'two')];
      x.send_waits = { k0: 'turn', k1: 'turn' };
    };
    s.w.again();
    const boxed = at === 'chat' || at === 'Schedules' || at === 'its own pinned composer';
    const run = async (id: string) => {
      await app.keyboard.press('Meta+KeyK');
      await app.locator('.palette [role="combobox"]').fill(id === 'knock.open' ? 'waiting message' : id === 'composer.toggle' ? 'show the composer' : 'schedules');
      await app.locator(`.palette [data-command="${id}"]`).click();
    };
    if (boxed || at === 'hidden composer') await expect(line(app)).toBeVisible();
    if (at === 'Schedules') {
      await run('schedules.open');
      await app.locator('.sbar[data-widget="schedules"] .schedv').getByRole('button', { name: 'Open as a tab', exact: true }).click(); // the tab has no composer
    }
    if (at === 'hidden composer') await run('composer.toggle');
    if (!boxed || at === 'Schedules') await expect(line(app)).toHaveCount(0);
    await run('knock.open');
    const list = boxed ? app.locator('.composer .wm-list') : app.getByRole('dialog', { name: '2 messages waiting' });
    await expect(list.locator('.wm-i')).toHaveCount(2);
    if (boxed) return expect(line(app)).toBeFocused();
    await expect(list.locator('summary').first()).toBeFocused();
    const b = (await list.boundingBox())!;
    const view = app.viewportSize()!;
    expect(b.x >= 0 && b.y >= 0 && b.x + b.width <= view.width && b.y + b.height <= view.height).toBe(true);
    await app.keyboard.press('Escape');
    await expect(list).toHaveCount(0);
    await expect(app.locator(`.tab[data-tab="${s.lead.id}"]`)).toBeFocused();
  });

for (const hides of ['Files in front of it', 'a zoomed chat'] as const)
  test(`command_never_opens_a_hidden_list: a composer hidden by ${hides}: the list opens where it can be seen`, async ({ app, core }) => {
    layoutOf(core, 'terminal', hides.startsWith('Files') ? 'composer@lead", "files' : 'composer@lead');
    const s = await setup(app, core);
    await front(app, s.lead.id);
    s.w.edit = (x) => {
      if (x.id === s.lead.id) Object.assign(x, { send_queue: [row('k0', 'core', 'one'), row('k1', 'core', 'two')], send_waits: { k0: 'turn', k1: 'turn' } });
    };
    s.w.again();
    await expect(line(app)).toBeVisible();
    const run = async (id: string, words: string) => {
      await app.keyboard.press('Meta+KeyK');
      await app.locator('.palette [role="combobox"]').fill(words);
      await app.locator(`.palette [data-command="${id}"]`).click();
    };
    if (hides.startsWith('Files')) await app.locator('.ztabs').getByRole('tab', { name: 'Files' }).click();
    else {
      await app.locator('.lz[data-zone-id="z0"]').click();
      await run('zone.zoom', 'zoom');
    }
    await expect(line(app)).toBeHidden();
    await run('knock.open', 'waiting message');
    const list = app.getByRole('dialog', { name: '2 messages waiting' });
    await expect(list.locator('.wm-i')).toHaveCount(2);
    await expect(list.locator('summary').first()).toBeFocused();
    await expect(list.locator('summary').first()).toBeInViewport();
  });

test('bot_envelope_opens_the_list: with the composer hidden the list opens at the bot\'s row', async ({ app, core }) => {
  const s = await setup(app, core, '/bots');
  await front(app, s.lead.id);
  s.w.edit = (x) => {
    if (x.id !== s.lead.id) return;
    Object.assign(x, { teammate: 'ada', attention: { working: false, waiting: false, failed: false, stale: false, input_blocked: false, last_activity: 1 }, send_queue: [{ ...row('k0', 'core', 'one'), at: Date.now() - 11 * 60_000 }] });
  };
  s.w.again();
  const bot = app.locator('.tree .home-mate[data-mate="ada"] .row.wt2').first();
  const envelope = bot.locator('.wmail');
  await expect(envelope).toHaveText('1');
  const list = app.getByRole('dialog', { name: '1 message waiting' });
  await expect(line(app)).toBeVisible();
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette [role="combobox"]').fill('show the composer');
  await app.locator('.palette [data-command="composer.toggle"]').click();
  await expect(line(app)).toHaveCount(0);
  await envelope.click();
  await expect(list.locator('.wm-i')).toHaveCount(1);
  await app.keyboard.press('Escape');
  await expect(list).toHaveCount(0);
  await expect(bot).toBeFocused();
});

test('chip_and_detach: an attached message shows over the composer; its × detaches it', async ({ app, core }) => {
  const { w, lead, worker } = await setup(app, core);
  w.edit = (s) => {
    if (s.id === lead.id) s.teammate = 'ada';
    if (s.id !== worker.id) return;
    s.send_queue = [row('k1', lead.id, 'Run the tests')];
    s.send_waits = { k1: 'attached' };
  };
  await app.locator(`.tab[data-tab="${worker.id}"]`).click();
  await apply(app, w, '.composer .kchip');
  await expect(line(app)).toHaveAccessibleName('1 message waiting Attached to your next prompt.');
  const chip = app.locator('.composer .kchip');
  await expect(chip).toContainText('Attached: message from Ada');
  await app.screenshot({ path: `../.scratch/shots/knock-chip-${test.info().project.name}.png` });
  await chip.getByRole('button', { name: 'Detach the message from Ada' }).click();
  await expect.poll(() => w.sent.filter((r) => r.op === 'send_detach' && r.send === 'k1').length).toBe(1);
});

test('typing_throttle: the composer says the owner types at most once every 2 s, with no text', async ({ app, core }) => {
  const { w, worker } = await setup(app, core);
  await app.locator(`.tab[data-tab="${worker.id}"]`).click();
  const box = app.locator('.composer textarea');
  await box.click();
  await box.pressSequentially('hello there', { delay: 20 });
  const typing = () => w.sent.filter((r) => r.op === 'typing');
  await expect.poll(() => typing().length).toBe(1);
  expect(typing()[0]).toEqual({ op: 'typing', id: worker.id });
  await app.waitForTimeout(2100);
  await box.pressSequentially(' again', { delay: 20 });
  await expect.poll(() => typing().length).toBe(2);
});

// Pictures on request (PW_OPT_IN=shots ... --project shots): SHOTS_OUT names the folder.
for (const scheme of ['light', 'dark'] as const)
  test(`waiting_message_pictures ${scheme} @shots`, async ({ app, core }) => {
    const out = process.env.SHOTS_OUT ?? path.resolve(import.meta.dirname, '../../.scratch/shots-waiting-messages');
    await app.emulateMedia({ colorScheme: scheme });
    const s = await setup(app, core);
    await front(app, s.worker.id);
    await waiting(s, 6, WORDS.map(() => 'turn'));
    const edit = s.w.edit!;
    let working = true;
    s.w.edit = (x) => (edit(x), x.id === s.worker.id && Object.assign((x as unknown as { attention: object }).attention, { working, waiting: false, failed: false, stale: false, working_since: working ? Date.now() - 4 * 60_000 : 0, last_activity: Date.now() - 12 * 60_000 }));
    s.w.again();
    const shot = async (part: string, name: string) => (await app.waitForTimeout(700), app.locator(part).first().screenshot({ path: path.join(out, `${scheme}-${name}.png`) }));
    const r = app.locator('.tree .row.wt2', { hasText: 'parser-fix' });
    await expect(line(app)).toBeVisible();
    await shot('.composer', 'line');
    await shot('.tree', 'tree-working');
    await r.hover();
    await shot('.tree', 'tree-tooltip');
    await line(app).click();
    await shot('.composer', 'list');
    await app.locator('.composer').evaluate((e: HTMLElement) => (e.style.width = '320px'));
    await shot('.composer', 'list-narrow');
    await line(app).click();
    await shot('.composer', 'line-narrow');
    working = false;
    s.w.again();
    await expect(r.locator('.wmail')).toHaveText('6');
    await shot('.tree', 'tree-envelope');
    await app.evaluate(() => document.querySelectorAll<HTMLElement>('aside.sbar.l').forEach((e) => (e.style.width = '240px')));
    await shot('.tree', 'tree-envelope-240');
  });
