// The composer's popover for a running session: the models with their digits, the levels with Claude's Ultracode and Fast
// mode under them, and what the one chip draws. Fake agents only (crates/nunchiro/tests/fixtures).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

const FIXTURES = path.join(REPO, 'crates/nunchiro/tests/fixtures');
function fakeAgents(core: Core) {
  fs.copyFileSync(path.join(FIXTURES, 'claude-picker'), path.join(core.home, 'bin/claude'));
  fs.copyFileSync(path.join(FIXTURES, 'codex-picker'), path.join(core.home, 'bin/codex'));
}
const start = (core: Core, kind: string, ...flags: string[]) =>
  core.cli('session', 'start', '--kind', kind, '--project', core.project('demo'), '--label', kind, ...flags).session as { id: string };
const chip = (page: Page) => page.locator('.composer [data-picker="model"]');
const pop = (page: Page) => page.locator('.pk-pop');
const menu = (page: Page, which: 'model' | 'effort') => page.locator(`[data-menu="${which}"]`);
/** What the chip draws (the agent word is in its tooltip only). */
const drawn = (page: Page) => chip(page).evaluate((e) => (e as HTMLElement).innerText.replace(/\s+/g, ' ').trim());
const rows = (page: Page, which: 'model' | 'effort') =>
  menu(page, which).locator('[role="menuitemradio"]').evaluateAll((els) => els.map((e) => (e as HTMLElement).innerText.replace(/\s+/g, ' ').trim()));
/** Picks wait for the popover to close; this closes it and sends them. */
const done = (page: Page) => page.keyboard.press('Escape');
const note = (page: Page, text: string | RegExp) => menu(page, 'effort').locator('.pk-help').filter({ hasText: text });
/** Fable SHOULD 7: a shot of the composer with whatever menu is open, for the mockup comparison. */
const shot = async (page: Page, name: string) => {
  const out = path.join(REPO, '.scratch/shots');
  fs.mkdirSync(out, { recursive: true });
  const box = (await page.locator('.composer').boundingBox())!;
  await page.screenshot({ path: path.join(out, `picker-modes-${name}.png`), clip: { x: Math.max(0, box.x + box.width - 760), y: Math.max(0, box.y - 380), width: Math.min(760, box.x + box.width), height: box.height + 380 } });
};
/** One finished turn as Claude's hooks report it (fast mode waits for the first reply). */
const HOOK = `const net = require('net'), fs = require('fs'), path = require('path'); const [h, id, event] = process.argv.slice(1);
const s = net.connect(path.join(h, 'core.sock')); let b = '';
s.on('connect', () => s.write(JSON.stringify({ token: fs.readFileSync(path.join(h, 'core.token'), 'utf8').trim(), request: { op: 'hook', id, event, payload: {} } }) + '\\n'));
s.on('data', (d) => { b += d; if (b.includes('\\n')) { process.stdout.write(b); s.destroy(); } });`;
const firstReply = (core: Core, id: string) => {
  for (const event of ['UserPromptSubmit', 'Stop']) execFileSync(process.execPath, ['-e', HOOK, core.home, id, event]);
};
const watch = (page: Page) => {
  const sent: Record<string, unknown>[] = [];
  page.on('websocket', (ws) => ws.on('framesent', (f) => typeof f.payload === 'string' && f.payload.includes('switch_model') && sent.push(JSON.parse(f.payload).request)));
  return sent;
};

test('picker_modes_claude: chips, menus, digits, fast mode per session by a restart, ultracode typed', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude', '--model', 'opus', '--effort', 'high', '--', '--fixture-footer'); // the footer names the mode a fast restart keeps
  const sent = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  // The model and the level, no agent or "effort" word drawn.
  await expect.poll(() => drawn(app)).toBe('Opus High');
  await expect(chip(app)).toHaveAttribute('title', /Claude · Opus/);
  // Four aliases with digits, Opus first; the levels, Ultracode and Fast mode beside them.
  await chip(app).click();
  expect(await rows(app, 'model')).toEqual(['Opus ✓', 'Fable', 'Sonnet', 'Haiku']);
  await expect(menu(app, 'model').locator('.pk-kbd')).toHaveText(['⌘1', '⌘2', '⌘3', '⌘4']);
  const fast = menu(app, 'effort').locator('[data-toggle="fast"]');
  await expect(fast).toHaveAttribute('aria-checked', 'false');
  // Codex round-6 MUST: before the first reply there is no conversation to resume.
  await expect(fast).toHaveAttribute('aria-disabled', 'true');
  await expect(note(app, 'Fast mode is available after the first reply.')).toHaveCount(1);
  firstReply(core, s.id);
  await expect(fast).not.toHaveAttribute('aria-disabled', 'true');
  // Help, five levels with max flagged, Ultracode off as Claude's settings start it (no longer "not read yet").
  await expect(note(app, 'uses your limits faster')).toHaveCount(1);
  expect((await rows(app, 'effort')).map((r) => r.trim())).toEqual(['Low', 'Medium', 'High ✓', 'Extra', 'Max ⚠ uses limits fastest']);
  const ultra = menu(app, 'effort').locator('[data-toggle="ultracode"]');
  await expect(ultra).toHaveAttribute('aria-checked', 'false');
  await expect(ultra).not.toContainText('not read yet');
  // A pick sets it: one /effort ultracode on, typed as a send row; the chip then says so.
  await ultra.click();
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0]).toEqual({ op: 'switch_model', id: s.id, model: 'opus', effort: 'high', ultracode: true });
  await expect.poll(() => core.read(s.id)).toContain('SUBMIT:/effort ultracode on');
  await expect.poll(() => drawn(app)).toBe('Opus High · ultracode');
  await expect(chip(app)).toHaveAttribute('title', /High · ultracode/); // the tooltip says it too
  await chip(app).click();
  await shot(app, 'ultracode-on');
  // Fast mode: the row says it restarts before the click; Claude restarts into this conversation with ↯ (nothing typed into it).
  await expect(note(app, 'Restarts Claude and resumes this conversation, for this session only.')).toHaveCount(1);
  await fast.click();
  await expect.poll(() => sent.length).toBe(2);
  expect(sent[1]).toEqual({ op: 'switch_model', id: s.id, model: 'opus', effort: 'high', fast: true });
  await expect.poll(() => drawn(app)).toBe('Opus ↯ High · ultracode');
  await chip(app).click();
  await expect(fast).toHaveAttribute('aria-checked', 'true');
  await expect(fast.locator('.pk-pill')).toHaveText('usage credits');
  await expect(chip(app)).toHaveAttribute('title', /fast mode on/);
  await shot(app, 'model-fast-on');
  // A digit picks its row at once: 3 is Sonnet. It goes when the popover closes.
  await done(app);
  await chip(app).focus();
  await app.keyboard.press('ArrowDown');
  await expect(menu(app, 'model').getByRole('menuitemradio', { name: 'Opus' })).toBeFocused();
  await app.keyboard.press('Digit3');
  await done(app);
  await expect.poll(() => sent.length).toBe(3);
  expect(sent[2]).toMatchObject({ op: 'switch_model', model: 'sonnet' });
});

test('picker_modes_fast_draft_confirm: a draft in the box asks once before the restart', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude', '--model', 'opus', '--', '--fixture-footer'); // the footer names the mode a fast restart keeps
  const sent = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  firstReply(core, s.id);
  await app.locator('#composer').fill('half a thought');
  await chip(app).click();
  await menu(app, 'effort').locator('[data-toggle="fast"]').click();
  await expect(note(app, 'A draft is in the box.')).toHaveText('A draft is in the box. Restart Claude and resume this conversation anyway?');
  await app.waitForTimeout(300);
  expect(sent).toEqual([]);
  await menu(app, 'effort').locator('[data-item="fast-restart"]').click();
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0]).toMatchObject({ op: 'switch_model', fast: true });
  // The draft follows the restarted session's tab.
  await expect(app.locator('.tab[aria-selected="true"]')).not.toHaveAttribute('data-tab', s.id);
  await app.waitForTimeout(500); // the box has met the new id
  await expect(app.locator('#composer')).toHaveValue('half a thought');
});

test('picker_modes_default_pill: on the model the user\'s own settings name, none when they name none', async ({ app, core }) => {
  // W35-picker2 S3: the user's default, read with the versions (usage_detail), not the session's launch model.
  fakeAgents(core);
  start(core, 'claude', '--model', 'sonnet');
  await openWindow(app);
  await chip(app).click();
  await expect(menu(app, 'model').locator('.pk-pill')).toHaveCount(0); // the settings name no model: unknown
  await done(app);
  fs.mkdirSync(path.join(core.home, 'claude-home'), { recursive: true });
  fs.writeFileSync(path.join(core.home, 'claude-home/settings.json'), JSON.stringify({ model: 'fable' }));
  await app.reload();
  await chip(app).click();
  await expect.poll(() => rows(app, 'model')).toEqual(['Opus', 'Fable Default', 'Sonnet ✓', 'Haiku']);
});

test('picker_modes_launch_model_and_reported_effort: the chip names a launch --model before any reply; the menu ticks the reported level', async ({ app, core }) => {
  // W35-picker2 S3: `agent start -- --model haiku` (the CLI passthrough) and an effort the agent reported, none picked.
  fakeAgents(core);
  const s = start(core, 'claude', '--', '--model', 'haiku', '--fixture-transcript');
  await openWindow(app);
  await expect.poll(() => drawn(app)).toBe('Haiku');
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await app.locator('#composer').fill('hi');
  await app.keyboard.press('Enter');
  await expect.poll(() => core.read(s.id)).toContain('SUBMIT:hi');
  const ctx = path.join(core.home, 'claude-home/projects');
  await expect.poll(() => fs.existsSync(ctx) && fs.readdirSync(ctx).length).toBeTruthy();
  await app.reload(); // the fake writes the turn's records at once; the window reads the context as it opens
  await expect.poll(() => drawn(app), { timeout: 15000 }).toBe('Haiku Medium');
  await chip(app).click();
  await expect(menu(app, 'effort').locator('[role="menuitemradio"][aria-checked="true"]')).toHaveText(/Medium/);
});

test('picker_modes_popover_stays_inside_a_narrow_window', async ({ app, core }) => {
  fakeAgents(core);
  start(core, 'claude', '--model', 'opus');
  await openWindow(app);
  for (const width of [680, 560]) {
    await app.setViewportSize({ width, height: 800 });
    // By keys: the tree's sidebar lies over part of the composer at this width.
    await chip(app).focus();
    await app.keyboard.press('ArrowDown');
    await expect(menu(app, 'model').getByRole('menuitemradio', { name: 'Opus' })).toBeFocused();
    await expect
      .poll(async () => {
        const box = (await pop(app).boundingBox())!;
        return box.x >= 0 && box.x + box.width <= width && box.y >= 0 && box.y + box.height <= 800;
      })
      .toBe(true);
    await done(app);
    await expect(pop(app)).toHaveCount(0);
  }
});

test('picker_modes_popover_by_keys: arrows stay in their column, Left reaches the agents, a digit in the search box types', async ({ app, core }) => {
  fakeAgents(core);
  core.turn(start(core, 'claude', '--model', 'opus').id);
  const sent = watch(app);
  await openWindow(app);
  await chip(app).focus();
  await app.keyboard.press('ArrowDown');
  const names = menu(app, 'model').getByRole('menuitemradio');
  await expect(names.nth(0)).toBeFocused();
  for (let i = 1; i < 4; i++) {
    await app.keyboard.press('ArrowDown');
    await expect(names.nth(i)).toBeFocused();
  }
  await app.keyboard.press('ArrowDown'); // wraps inside the column
  await expect(names.nth(0)).toBeFocused();
  await app.keyboard.press('End');
  await expect(names.nth(3)).toBeFocused();
  await app.keyboard.press('Home');
  await app.keyboard.press('ArrowLeft');
  await expect(pop(app).getByRole('tab', { name: 'Claude' })).toBeFocused();
  await app.keyboard.press('ArrowDown');
  await expect(pop(app).getByRole('tab', { name: 'Codex' })).toBeFocused();
  await expect(menu(app, 'model').locator('[data-item="handoff-codex"]')).toBeVisible();
  const box = pop(app).getByRole('textbox', { name: 'Search models' });
  await box.focus();
  await app.keyboard.press('Digit2');
  await expect(box).toHaveValue('2');
  await app.keyboard.press('Tab'); // Tab stays in the popover
  await expect.poll(() => pop(app).evaluate((e) => e.contains(document.activeElement))).toBe(true);
  await done(app);
  await app.waitForTimeout(300);
  expect(sent).toEqual([]);
});

test('picker_modes_ultracode_refused: Claude\'s own sentence, the switch never reads on', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude', '--model', 'opus', '--', '--fixture-no-workflows');
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await chip(app).click();
  await menu(app, 'effort').locator('[data-toggle="ultracode"]').click();
  await expect(app.locator('.pk-msg[data-error]')).toContainText('Ultracode needs dynamic workflows turned on');
  await expect.poll(() => drawn(app)).toBe('Opus');
  await chip(app).click();
  await expect(menu(app, 'effort').locator('[data-toggle="ultracode"]')).toHaveAttribute('aria-checked', 'false'); // as it started (ticket 1018)
  await expect(note(app, 'Ultracode needs dynamic workflows')).toHaveCount(1);
});

for (const on of [true, false])
  test(`picker_modes_ultracode_read_from_settings: after a reply and idle the row reads ${on ? 'on' : 'off'}`, async ({ app, core }) => {
    // Ticket 1018 (look v24 h S3-1): "not read yet" stayed after the first reply and 15 s idle. The row reads Ultracode as
    // Claude's own settings start the session (the account's settings.json here).
    fakeAgents(core);
    fs.mkdirSync(path.join(core.home, 'claude-home'), { recursive: true });
    fs.writeFileSync(path.join(core.home, 'claude-home/settings.json'), JSON.stringify({ ultracode: on }));
    const s = start(core, 'claude', '--model', 'opus');
    await openWindow(app);
    await expect.poll(() => core.read(s.id)).toContain('❯');
    firstReply(core, s.id);
    await expect.poll(() => drawn(app)).toBe(on ? 'Opus · ultracode' : 'Opus');
    await chip(app).click();
    const ultra = menu(app, 'effort').locator('[data-toggle="ultracode"]');
    await expect(ultra).toHaveAttribute('aria-checked', String(on));
    await expect(ultra).not.toContainText('not read yet');
  });

// Ticket 1010 (mockup 2, notes "Fast, cooldown" and "Fast, account refuses"): the fake Claude draws 2.1.330's own notices
// under its box. A pause: the switch stays on, the ↯ turns grey and says "cooling down", the row says why and until when.
// A refusal: the switch is off, with Claude's sentence under it and in the chip's message.
test('picker_modes_fast_cooldown_and_refusal: a pause greys the ↯ and names its end; a refusal turns the switch off with the reason', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude', '--model', 'opus', '--', '--fixture-footer');
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  firstReply(core, s.id);
  await chip(app).click();
  await menu(app, 'effort').locator('[data-toggle="fast"]').click();
  await expect.poll(() => drawn(app)).toBe('Opus ↯');
  const fast = menu(app, 'effort').locator('[data-toggle="fast"]');
  const mark = chip(app).locator('.pk-fast');
  await expect(mark).toHaveAttribute('title', 'fast mode on');
  const onColour = await mark.evaluate((e) => getComputedStyle(e).color);
  // The restart made a new session: the fake reads its notice from fast-<that session>, once it runs (the chip's ↯ comes
  // with the restart's reply, before Claude draws).
  const other = () => fs.readdirSync(core.home).flatMap((f) => /^stdin-(.+)\.log$/.exec(f)?.[1] ?? []).find((id) => id !== s.id);
  await expect.poll(other).toBeTruthy();
  const restarted = other()!;
  await expect.poll(() => core.read(restarted)).toContain('↯');
  const say = (notice: string) => fs.writeFileSync(path.join(core.home, `fast-${restarted}`), notice);

  say('Fast limit reached, fast mode paused · resets in 5m');
  await expect(mark).toHaveAttribute('title', 'fast mode cooling down');
  await expect(mark).toHaveAttribute('aria-label', 'fast mode cooling down');
  await expect(chip(app)).toHaveAttribute('title', /Opus · fast mode cooling down ·/);
  await expect(chip(app)).not.toHaveAttribute('title', /fast mode on/); // a paused mark never reads as on
  await expect(chip(app)).toHaveAccessibleName('Model: Claude · Opus · fast mode cooling down');
  expect(await mark.evaluate((e) => getComputedStyle(e).color)).not.toBe(onColour);
  await chip(app).click();
  await expect(fast).toHaveAttribute('aria-checked', 'true');
  await expect(fast.locator('.pk-pill')).toHaveText('usage credits');
  const why = menu(app, 'effort').locator('.pk-help').filter({ hasText: 'Fast limit reached' });
  await expect(why).toHaveText(/^Fast limit reached, fast mode paused · until .*\d:\d\d/); // Claude's words and a clock time
  expect(await mark.evaluate((e) => getComputedStyle(e).color)).toBe(await why.evaluate((e) => getComputedStyle(e).color)); // the grey of the menu's notes
  // The mockup's `.why`: the sentence sits right under its switch row.
  const [row, note] = [(await fast.boundingBox())!, (await why.boundingBox())!];
  expect(Math.abs(note.y - (row.y + row.height))).toBeLessThanOrEqual(1);
  expect(await why.evaluate((e) => getComputedStyle(e).paddingTop)).toBe('0px');
  await shot(app, 'model-fast-cooldown');

  say('Fast limit reset · now using fast mode');
  await expect(mark).toHaveAttribute('title', 'fast mode on');
  await expect(why).toHaveCount(0);

  say('Fast mode disabled · Out of usage credits');
  await expect(fast).toHaveAttribute('aria-checked', 'false');
  await expect(mark).toHaveCount(0);
  await expect(menu(app, 'effort').locator('.pk-help').filter({ hasText: 'Fast mode disabled' })).toHaveText('Fast mode disabled · Out of usage credits');
  await expect(app.locator('.pk-msg[data-error]')).toHaveText('Fast mode disabled · Out of usage credits');
  await shot(app, 'model-fast-refused');
});

test('picker_modes_fast_off_a_fast_model: disabled with the reason', async ({ app, core }) => {
  fakeAgents(core);
  start(core, 'claude', '--model', 'sonnet');
  await openWindow(app);
  await chip(app).click();
  const fast = menu(app, 'effort').locator('[data-toggle="fast"]');
  await expect(fast).toHaveAttribute('aria-disabled', 'true');
  await expect(note(app, 'Fast mode runs on')).toHaveText('Fast mode runs on Opus 5.5 or Fable 5.2. Pick one above first.');
  await shot(app, 'model-sonnet-fast-disabled');
  await fast.click({ force: true }); // a disabled row does nothing
  await expect(menu(app, 'effort').locator('[data-item="fast-restart"]')).toHaveCount(0);
});

for (const model of ['gpt-6.1-sol', '']) {
  test(`Codex without a model flag draws ${model || 'Default'} when the catalogue has no match`, async ({ app, core }) => {
    fakeAgents(core);
    start(core, 'codex');
    await app.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      ws.onMessage((m) => {
        const frame = typeof m === 'string' ? JSON.parse(m) : null;
        const op = frame?.request?.op;
        if (op === 'agent_models' || op === 'session_context') {
          const result = op === 'agent_models'
            ? { type: 'agent_models', codex: [] }
            : model ? { type: 'session_model', model, effort: 'medium' } : { type: 'unknown' };
          return ws.send(JSON.stringify({ id: frame.id, response: { Ok: result } }));
        }
        server.send(m);
      });
      server.onMessage((m) => ws.send(m));
    });
    await openWindow(app);
    await expect.poll(() => drawn(app)).toBe(model ? 'gpt-6.1-sol Medium' : 'Default');
  });
}

test('picker_modes_codex: Default and the models behind Show more, reasoning levels, no fast or ultracode', async ({ app, core }) => {
  fakeAgents(core);
  start(core, 'codex', '--model', 'gpt-6.1-sol', '--effort', 'medium');
  await openWindow(app);
  await expect.poll(() => drawn(app)).toBe('GPT-6.1-Sol Medium'); // Codex's own name
  await chip(app).click();
  expect((await rows(app, 'model')).slice(0, 3)).toEqual(['Default', 'GPT-6.1 Terra', 'GPT-6.1-Sol ✓']);
  await expect(menu(app, 'model').locator('[role="menuitemradio"]')).toHaveCount(7);
  await menu(app, 'model').getByRole('menuitem', { name: 'Show more' }).click();
  expect((await rows(app, 'model')).length).toBeGreaterThanOrEqual(9);
  await expect(menu(app, 'effort').locator('.pk-kbd')).toHaveCount(0); // digits are the models' only
  await expect(pop(app).locator('[data-toggle]')).toHaveCount(0);
  await expect(menu(app, 'effort').locator('.pk-group')).toHaveText('Reasoning');
  expect(await rows(app, 'effort')).toEqual(['Default', 'Low', 'Medium ✓', 'High', 'Extra', 'Max', 'Ultra ⚠ uses limits fastest']);
  await shot(app, 'codex-reasoning');
});

test('picker_modes_shots: the composer and each menu, light and dark, for the mockup comparison', async ({ app, core }) => {
  fakeAgents(core);
  start(core, 'claude', '--model', 'opus', '--effort', 'high');
  await openWindow(app);
  const out = path.join(REPO, '.scratch/shots');
  fs.mkdirSync(out, { recursive: true });
  await expect.poll(() => drawn(app)).toBe('Opus High');
  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme });
    const c = (await app.locator('.composer').boundingBox())!;
    await app.screenshot({ path: path.join(out, `picker-modes-chips-${scheme}.png`), clip: { x: c.x + c.width - 420, y: c.y + c.height - 50, width: 420, height: 50 } });
    await chip(app).click();
    await expect(pop(app)).toBeVisible();
    await app.screenshot({ path: path.join(out, `picker-modes-popover-${scheme}.png`) });
    await done(app);
  }
});

test('picker_modes_ultracode_toggle_is_no_user_bubble: the picker\'s command reads as a quiet line, the same command typed by hand as a bubble', async ({ app, core }) => {
  // Ticket 1019 (look v24 h S3-2): every toggle added a user bubble. Claude records the picker's `/effort ultracode on` as a
  // typed command; it now reads as one quiet line. A command typed by hand stays the person's bubble.
  fakeAgents(core);
  const s = start(core, 'claude', '--model', 'opus') as { id: string; cwd: string; agent_session_id: string };
  const file = core.transcriptPath(s);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const user = (content: string) => JSON.stringify({ type: 'user', uuid: crypto.randomUUID(), message: { role: 'user', content } }) + '\n';
  const command = (args: string) => user(`<command-name>/effort</command-name>\n<command-message>effort</command-message>\n<command-args>${args}</command-args>`);
  const said = (text: string) => JSON.stringify({ type: 'assistant', uuid: crypto.randomUUID(), message: { role: 'assistant', content: [{ type: 'text', text }] } }) + '\n';
  // Round 2 (Fable review SHOULD 1): the same command typed by hand, before and after the toggle, stays a bubble.
  fs.writeFileSync(file, user('hello') + said('Hi.') + command('ultracode on'));
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  firstReply(core, s.id);
  const chat = app.locator(`.chat[data-session="${s.id}"]`);
  const typed = chat.locator('.msg.user').filter({ hasText: '/effort ultracode on' });
  await expect(typed).toHaveCount(1); // drawn before the toggle
  await chip(app).click();
  await menu(app, 'effort').locator('[data-toggle="ultracode"]').click();
  await expect.poll(() => core.read(s.id)).toContain('SUBMIT:/effort ultracode on');
  fs.appendFileSync(file, command('ultracode on') + user('<local-command-stdout>Ultracode on (this session only)</local-command-stdout>') + command('ultracode on') + command('max'));
  await expect(chat.locator('.msg.user').filter({ hasText: '/effort max' })).toHaveCount(1);
  await expect(chat.locator('.msg.wake[data-control]')).toHaveText('/effort ultracode on');
  await expect(typed).toHaveCount(2); // the hand-typed one before and the one after the picker's
  await expect(chat.locator('.message-row.message-wake')).toHaveCount(1);
});

test('picker_modes_control_command_never_given_back: Stop does not put a slash command record back in the box', async () => {
  // W35-picker2 S2-2: Claude records `/effort ultracode on` as markup; sent again from the box it would be a prompt.
  // promptHistory's `recallable` (Stop's give-back and the box's history) returns '' for these.
  const { isCommandRecord } = await import('../src/chat/commandRecord');
  expect(isCommandRecord('<command-name>/effort</command-name>\n<command-message>effort</command-message>\n<command-args>ultracode off</command-args>')).toBe(true);
  expect(isCommandRecord('  <command-name>/fast</command-name>')).toBe(true);
  expect(isCommandRecord('fix the bug')).toBe(false);
});
