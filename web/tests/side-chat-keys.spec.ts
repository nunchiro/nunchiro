// Who answers a card by keys. In a split only keys inside the card do; the main chat keeps its shortcuts; one press answers once.
import fs from 'node:fs';
import type { Page } from '@playwright/test';
import { layoutFile } from './d5b';
import { expect, test } from './fixtures';
import { OPTIONS, permission, question, setup, TRAY } from './side-chat';

const TYPE = [...OPTIONS, 'Type something.'];
const box = (at: ReturnType<Page['locator']>) => at.locator('.composer textarea:not(.hoff-edit)');
const command = async (app: Page, words: string, id: string) => {
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette [role="combobox"]').fill(words);
  await app.locator(`.palette [data-command="${id}"]`).click();
};

test('split_box_never_answers: a number, Enter and Ctrl+Enter in the box of a split leave its card alone', async ({ app, core }) => {
  const { side, st, split } = await setup(app, core);
  st.items[side] = [permission(side, 'p1')];
  st.push();
  await expect(split.locator('.deccard.docked')).toBeVisible();
  await box(split).click();
  await app.keyboard.press('1');
  await expect(box(split)).toHaveValue('1');
  await box(split).fill(''); // a card that arrives while the user types waits until the box is empty or left
  st.items[side] = [question(side, 'q1', 'Which one?', TYPE)];
  st.push();
  await expect(split.locator('.deccard.docked')).toContainText('Which one?');
  await expect(box(split)).not.toHaveAttribute('placeholder', /number/);
  await box(split).fill('my words');
  await box(split).press('Control+Enter');
  await app.waitForTimeout(300); // long enough for a wrong answer
  expect(st.answers).toEqual([]);
  await expect(split).toContainText('my words'); // they wait, or are still in the box
  await box(split).fill('more words');
  await box(split).press('Enter');
  await app.waitForTimeout(300);
  expect(st.answers).toEqual([]);
  // Inside the card the keys answer.
  await box(split).press('Shift+Tab');
  await app.keyboard.press('2');
  await expect.poll(() => st.answers).toEqual([{ item: 'q1', answer: { type: 'choose', index: 1 } }]);
});

test('card_keys_stay_in_the_card: Ctrl+Enter in the answer field of a card never sends the draft of the main chat', async ({ app, core }) => {
  const { side, st, split, sview } = await setup(app, core);
  await box(sview).fill('my draft');
  st.items[side] = [question(side, 'q1', 'Which one?', TYPE)];
  st.push();
  const card = split.locator('.deccard.docked');
  await card.getByRole('button', { name: /Type something/ }).click();
  await card.locator('input').fill('blue');
  await card.locator('input').press('Control+Enter');
  await expect.poll(() => st.answers).toEqual([{ item: 'q1', answer: { type: 'choose_with', index: 3, text: 'blue' } }]);
  expect(st.sent).toEqual([]);
  await expect(box(sview)).toHaveValue('my draft');
});

for (const at of ['box', 'card'] as const)
  test(`held_key_answers_once_${at}: a number that stays down answers one request, not the next one too`, async ({ app, core }) => {
    const { main, st, sview } = await setup(app, core);
    st.items[main] = [permission(main, 'p1')];
    st.push();
    await expect(sview.locator('[data-item="p1"]')).toBeVisible();
    await box(sview).click();
    if (at === 'card') await box(sview).press('Shift+Tab');
    await app.keyboard.down('1');
    await expect.poll(() => st.answers.length).toBe(1);
    st.items[main] = [permission(main, 'p2')];
    st.push();
    await expect(sview.locator('[data-item="p2"]')).toBeVisible();
    if (at === 'card') await sview.locator('[data-item="p2"] [data-act="allow"]').focus();
    await app.keyboard.down('1'); // the same press goes on: the browser repeats it
    await app.keyboard.down('1');
    await app.keyboard.up('1');
    await app.waitForTimeout(300);
    expect(st.answers.map((a) => a.item)).toEqual(['p1']);
  });

test('split_finds_its_session_by_id: a session named like the id of another one never lends its card', async ({ app, core }) => {
  const other = core.agent(core.project('agents'), 'other', 'never-created').id;
  const { side, st, split } = await setup(app, core);
  st.labels[other] = side;
  st.items[other] = [question(other, 'o1', 'Other question?')];
  st.items[side] = [question(side, 's1', 'Side question?')];
  st.push();
  await expect(split.locator('.deccard.docked')).toContainText('Side question?');
  await expect(split).not.toContainText('Other question?');
});

test('shell_words_never_answer: "!1" and Enter is a command, not the free text of a question', async ({ app, core }) => {
  const { main, st, sview } = await setup(app, core);
  st.items[main] = [question(main, 'q1', 'Which one?', TYPE)];
  st.push();
  await expect(sview.locator('.deccard.docked')).toBeVisible();
  await box(sview).click();
  await app.keyboard.press('Shift+Digit1');
  await app.keyboard.press('1');
  await app.keyboard.press('Enter');
  await app.waitForTimeout(300);
  expect(st.answers).toEqual([]);
});

test('shell_mode_comes_back: a draft that comes back after a request keeps its shell mode', async ({ app, core }) => {
  fs.writeFileSync(layoutFile(core), TRAY);
  const { main, st, sview } = await setup(app, core);
  await box(sview).click();
  await app.keyboard.press('Shift+Digit1');
  await expect(sview.locator('.cbox')).toHaveAttribute('data-shell', '');
  st.items[main] = [permission(main, 'p1')];
  st.push();
  await app.locator('.qcard[data-item="p1"] .qopen').click();
  await expect.poll(() => sview.locator('[data-item="p1"]').last().evaluate(() => !!document.activeElement?.closest('.deccard'))).toBe(true);
  await app.keyboard.press('Escape');
  await expect(box(sview)).toBeFocused();
  // The draft is put back a second time in the next frame: no hand types before that.
  await app.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await expect(sview.locator('.cbox')).toHaveAttribute('data-shell', '');
  await app.keyboard.press('1');
  await expect(box(sview)).toHaveValue('1');
  expect(st.answers).toEqual([]);
});

test('tray_opens_the_item: the requested item takes the focus, not the first one of its session', async ({ app, core }) => {
  fs.writeFileSync(layoutFile(core), TRAY);
  const { main, st, sview } = await setup(app, core);
  st.items[main] = [question(main, 'new', 'New question?'), { ...question(main, 'old', 'Old question?'), observed_at: Date.now() - 5000 }];
  st.push();
  await app.locator('.qcard[data-item="old"] .qopen').click();
  await expect.poll(() => app.evaluate(() => document.activeElement?.closest<HTMLElement>('.dc-item')?.dataset.item)).toBe('old');
  await app.keyboard.press('2');
  await expect.poll(() => st.answers).toEqual([{ item: 'old', answer: { type: 'choose', index: 1 } }]);
  await expect(sview.locator('[data-item="new"]')).toBeVisible();
});

test('hidden_box_split_card: without the message box a split still shows its card; the main chat works as before', async ({ app, core }) => {
  const { main, side, st, split, sview } = await setup(app, core);
  await command(app, 'show the composer', 'composer.toggle');
  await expect(app.locator('.composer textarea')).toHaveCount(0);
  st.items = { [main]: [permission(main, 'm1')], [side]: [permission(side, 's1')] };
  st.push();
  const allow = split.locator('[data-item="s1"] [data-act="allow"]');
  await expect(allow).toBeVisible();
  await expect(sview.locator('.deccard')).toHaveCount(0); // its request stands in Decisions
  // Escape leaves the card, also with no box to go to: the next Enter answers nothing.
  await allow.focus();
  await app.keyboard.press('Escape');
  await expect(split.locator('.deccard :focus')).toHaveCount(0);
  await app.keyboard.press('Enter');
  await app.waitForTimeout(300);
  expect(st.answers).toEqual([]);
  // The box that comes back knows its shell mode.
  await command(app, 'show the composer', 'composer.toggle');
  await box(split).click();
  await app.keyboard.press('Shift+Digit1');
  await expect(split.locator('.cbox')).toHaveAttribute('data-shell', '');
  await app.keyboard.press('Backspace');
  await expect(split.locator('.cbox')).not.toHaveAttribute('data-shell', '');
  await allow.click();
  await expect.poll(() => st.answers.map((a) => a.item)).toEqual(['s1']);
});

test('refused_answer_goes_home: words that a question refused go back to their own chat, not into the box of the tab in front', async ({ app, core }) => {
  const other = core.agent(core.project('agents'), 'other', 'never-created').id;
  const { main, st, sview } = await setup(app, core);
  st.items[main] = [question(main, 'q1', 'Which one?', TYPE)];
  st.push();
  await expect(sview.locator('.deccard.docked')).toBeVisible();
  let refuse = () => {};
  st.refuse = new Promise((done) => (refuse = done));
  await box(sview).fill('blue');
  await box(sview).press('Enter');
  await expect.poll(() => st.answers).toEqual([{ item: 'q1', answer: { type: 'choose_with', index: 3, text: 'blue' } }]);
  await app.locator(`.tab[data-tab="${other}"]`).click();
  await expect(app.locator(`textarea[data-draft-for="${other}"]`)).toBeVisible();
  refuse();
  await app.waitForTimeout(300); // long enough for the words to land in the wrong box
  await expect(box(sview)).toHaveValue('');
  await app.locator(`.tab[data-tab="${main}"]`).click();
  await expect(box(sview)).toHaveValue('blue');
});

const zones = (first: string, second: string) => `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n${[first, second].map((w) => `\n[[root.children]]\nid = "${w.split('@')[0]}"\nwidgets = ["${w}"]\n`).join('')}`;

test('split_escape_comes_back: Escape in the card of a split goes to the box of that split, not to a pinned one of the same session', async ({ app, core }) => {
  const { side, st, split } = await setup(app, core);
  fs.writeFileSync(layoutFile(core), zones(`composer@${side}`, 'terminal'));
  await app.reload();
  await expect(app.locator('.composer[data-pinned] textarea')).toHaveCount(2); // the pinned one and the one of the split
  st.items[side] = [question(side, 'q1', 'Which one?')];
  st.push();
  await expect(split.locator('.deccard.docked')).toBeVisible();
  await box(split).click();
  await app.keyboard.press('Shift+Tab');
  await expect(split.locator('.deccard :focus')).toHaveCount(1);
  await app.keyboard.press('Escape');
  await expect(box(split)).toBeFocused();
});

test('shell_hint: in shell mode the box does not say that a number answers', async ({ app, core }) => {
  const { main, st, sview } = await setup(app, core);
  st.items[main] = [question(main, 'q1', 'Which one?', TYPE)];
  st.push();
  await expect(box(sview)).toHaveAttribute('placeholder', /number/);
  const answers = await box(sview).getAttribute('placeholder');
  await box(sview).click();
  await app.keyboard.press('Shift+Digit1');
  await expect(box(sview)).not.toHaveAttribute('placeholder', /number/);
  expect((await box(sview).getAttribute('placeholder'))!.slice(0, 20)).not.toBe(answers!.slice(0, 20));
});

test('dock_room_stays_home: a card of the main box in a zone of its own takes no room from a split', async ({ app, core }) => {
  fs.writeFileSync(layoutFile(core), zones('composer', 'terminal'));
  const { main, st, split, sview } = await setup(app, core, 1280, 'left');
  st.items[main] = [question(main, 'q1', 'Which one?')];
  st.push();
  await expect(app.locator('[data-item="q1"]').first()).toBeAttached();
  const room = (at: typeof split) => at.locator('.chat:not([data-off]) .cscroll').evaluate((e) => parseFloat(getComputedStyle(e).paddingBottom));
  await expect.poll(() => room(sview)).toBeGreaterThan(60);
  expect(await room(split)).toBeLessThan(60);
});

test('held_ctrl_enter: Ctrl+Enter that stays down after an answer never sends the draft of the main chat', async ({ app, core }) => {
  const { side, st, split, sview } = await setup(app, core);
  await box(sview).fill('my draft');
  st.items[side] = [question(side, 'q1', 'Which one?', TYPE)];
  st.push();
  const card = split.locator('.deccard.docked');
  await card.getByRole('button', { name: /Type something/ }).click();
  await card.locator('input').fill('blue');
  await app.keyboard.down('Control');
  await app.keyboard.down('Enter');
  await expect.poll(() => st.answers.length).toBe(1);
  st.items[side] = [];
  st.push();
  await expect(card).toHaveCount(0);
  await app.keyboard.down('Enter'); // the same press goes on
  await app.keyboard.down('Enter');
  await app.keyboard.up('Enter');
  await app.keyboard.up('Control');
  await app.waitForTimeout(300);
  expect(st.sent).toEqual([]);
  await expect(box(sview)).toHaveValue('my draft');
});

test('refused_card_words: words typed in the card of a split come back when the refusal arrives after a change of the tab', async ({ app, core }) => {
  const other = core.agent(core.project('agents'), 'other', 'never-created').id;
  const { main, side, st, split } = await setup(app, core);
  st.items[side] = [question(side, 'q1', 'Which one?', TYPE)];
  st.push();
  const card = split.locator('.deccard.docked');
  await card.getByRole('button', { name: /Type something/ }).click();
  await card.locator('input').fill('blue');
  let refuse = () => {};
  st.refuse = new Promise((done) => (refuse = done));
  await card.locator('input').press('Enter');
  await expect.poll(() => st.answers.length).toBe(1);
  await app.locator(`.tab[data-tab="${other}"]`).click();
  await expect(split).toHaveCount(0);
  refuse();
  await app.waitForTimeout(300);
  await app.locator(`.tab[data-tab="${main}"]`).click();
  await expect(box(split)).toHaveValue('blue');
});

test('hidden_box_never_types: a card that arrives after the box was hidden with words in it shows at once', async ({ app, core }) => {
  // A direct key: the focus goes nowhere else before the box is hidden.
  await app.addInitScript(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ bindings: { 'composer.toggle': ['Meta+KeyY'] } })));
  const { side, st, split } = await setup(app, core);
  st.items[side] = [permission(side, 'p1')];
  st.push();
  await expect(split.locator('[data-item="p1"]')).toBeVisible();
  await box(split).fill('half a sentence');
  await app.keyboard.press('Meta+KeyY');
  await expect(app.locator('.composer textarea')).toHaveCount(0);
  st.items[side] = [permission(side, 'p2')];
  st.push();
  await expect(split.locator('[data-item="p2"]')).toBeVisible();
});

test('mail_card_leaves_the_focus: a mail opened from Needs you is as before, and Escape brings the draft back', async ({ app, core }) => {
  fs.writeFileSync(layoutFile(core), TRAY);
  const { main, st, sview } = await setup(app, core);
  await box(sview).fill('my draft');
  st.owner = [{ id: 'mail', session_id: main, scope: 'owner', kind: 'owner', text: 'Mail to dana@example.com', choices: [], observed_at: Date.now() - 5000, actionable: true, owner: { type: 'outward', tool: 'mcp__gmail__send_message', args: { to: ['dana@example.com'], subject: 'Hello', body: 'Text' }, from: 'main', hash: 'h' } }];
  st.push();
  await app.locator('.qcard[data-item="mail"] .qopen').click();
  await expect(sview.locator('.dock [data-item="mail"]')).toBeVisible();
  await app.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await expect(app.locator('.deccard:focus, .deccard :focus')).toHaveCount(0);
  await app.keyboard.press('Escape');
  await expect(box(sview)).toBeFocused();
  await expect(box(sview)).toHaveValue('my draft');
});

test('shell_words_have_no_promise: with "!ls" in the box no line says that Enter answers', async ({ app, core }) => {
  const { main, st, sview } = await setup(app, core);
  st.items[main] = [question(main, 'q1', 'Which one?', TYPE)];
  st.push();
  await expect(sview.locator('.deccard.docked')).toBeVisible();
  const line = sview.locator('.composer p.chint').filter({ hasText: 'Type something' });
  await box(sview).fill('ls');
  await expect(line).toHaveCount(1);
  await box(sview).fill('');
  await app.keyboard.press('Shift+Digit1');
  await box(sview).pressSequentially('ls');
  await expect(sview.locator('.cbox')).toHaveAttribute('data-shell', '');
  await expect(line).toHaveCount(0);
});

for (const where of ['main', 'split'] as const)
  test(`risky_hold_${where}: "Hold to allow" on a risky permission reaches the core as confirmed`, async ({ app, core }) => {
    const { main, side, st, split, sview } = await setup(app, core);
    const [id, at] = where === 'main' ? [main, sview] : [side, split];
    st.items[id] = [{ ...permission(id, 'r1'), risky: true }];
    st.push();
    await at.locator('[data-item="r1"].risky [data-act="allow"]').click({ delay: 600 });
    await expect.poll(() => st.answers).toEqual([{ item: 'r1', answer: { type: 'allow_once' } }]);
    expect(st.confirmed).toEqual([true]);
  });

for (const chord of ['Control', ''] as const)
  test(`held_${chord || 'plain'}_enter_after_review: a key that stays down never sends the draft that comes back after the answer`, async ({ app, core }) => {
    fs.writeFileSync(layoutFile(core), TRAY);
    const other = core.agent(core.project('agents'), 'other', 'never-created').id;
    const { st, sview } = await setup(app, core);
    await box(sview).fill('my draft');
    st.items[other] = [question(other, 'q1', 'Which one?', TYPE)];
    st.push();
    await app.locator('.qcard[data-item="q1"] .qopen').click();
    const card = sview.locator('.deccard.docked');
    await card.getByRole('button', { name: /Type something/ }).click();
    await card.locator('input').fill('blue');
    if (chord) await app.keyboard.down(chord);
    await app.keyboard.down('Enter');
    await expect.poll(() => st.answers.length).toBe(1);
    await expect(box(sview)).toHaveValue('my draft');
    await expect(box(sview)).toBeFocused();
    await app.keyboard.down('Enter'); // the same press goes on
    await app.keyboard.down('Enter');
    await app.keyboard.up('Enter');
    if (chord) await app.keyboard.up(chord);
    await app.waitForTimeout(300);
    expect(st.sent).toEqual([]);
    await expect(box(sview)).toHaveValue('my draft');
  });
