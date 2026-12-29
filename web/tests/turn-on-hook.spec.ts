// The question before a hook, a skill or an agent plugin is turned on: its commands in groups by event, and above the
// answers one line that says "All" only when nothing is left out. Real core, the test's own home.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { extTab, goPage } from './settings-nav';

type Hook = Record<string, unknown>;
const cmd = (command: string, more: Hook = {}): Hook => ({ type: 'command', command, ...more });
const many = (n: number) => Array.from({ length: n }, (_, i) => cmd(`./check.sh --rule ${i}`));
function put(core: Core, file: string, value: unknown) {
  const at = path.join(core.home, 'extensions/guard', file);
  fs.mkdirSync(path.dirname(at), { recursive: true });
  fs.writeFileSync(at, typeof value === 'string' ? value : JSON.stringify(value));
}
const before = (hooks: Hook[]) => ({ hooks: { PreToolUse: [{ matcher: 'Bash', hooks }] } });

async function turnOn(app: Page, core: Core, tab: 'Hooks' | 'Agent plugins' = 'Hooks', name = 'guard') {
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'Extensions');
  await extTab(app, tab);
  return app.locator(`[data-row="ext:custom:${name}"]`).getByRole('switch');
}
async function ask(app: Page, core: Core, tab: 'Hooks' | 'Agent plugins' = 'Hooks') {
  await (await turnOn(app, core, tab)).click();
  const dlg = app.getByRole('alertdialog');
  await expect(dlg.getByRole('button').first()).toBeFocused();
  return dlg;
}
const note = (dlg: Locator) => dlg.locator('.tn-note');
const rows = (dlg: Locator) => dlg.locator('.tn-list li');
/** On screen and under nothing, scrolled into view by nobody. */
const inView = (el: Locator) =>
  el.evaluate((e) => {
    const r = e.getBoundingClientRect();
    const at = (x: number, y: number) => e.contains(document.elementFromPoint(x, y));
    return at(r.left + 4, r.top + 4) && at(r.right - 4, r.bottom - 4);
  });

/** The window's reads of the list: `refuse` answers with this error, `held` keeps them until each is called. `saves` counts
 *  what turns an item on, `heldSaves` keeps it. */
async function reads(app: Page) {
  const state: { refuse: string; held: (() => void)[] | null; saves: number; heldSaves: (() => void)[] | null } = { refuse: '', held: null, saves: 0, heldSaves: null };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      if (typeof m === 'string' && m.includes('"extensions_confirmed"')) {
        state.saves++;
        if (state.heldSaves) return void state.heldSaves.push(() => server.send(m));
      }
      if (typeof m !== 'string' || !m.includes('"extensions_list"')) return server.send(m);
      if (state.refuse) return ws.send(JSON.stringify({ id: JSON.parse(m).id, response: { Err: state.refuse } }));
      if (state.held) return void state.held.push(() => server.send(m));
      server.send(m);
    });
  });
  return state;
}
/** No read of the list is on its way: the row's buttons wait for it. */
const settled = (app: Page) => expect(app.locator('[data-row="ext:custom:guard"] button:disabled')).toHaveCount(0);
const stored = (core: Core) => () => {
  const file = path.join(core.home, 'settings.json');
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')).features?.['extensions.enabled'] : undefined;
};
async function drag(app: Page, edge: string, dx: number, dy: number) {
  const b = (await app.locator(`.rzf > .ovl-rz[data-edge="${edge}"]`).boundingBox())!;
  await app.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await app.mouse.down();
  await app.mouse.move(b.x + b.width / 2 + dx, b.y + b.height / 2 + dy, { steps: 4 });
  await app.mouse.up();
}
const width = async (dlg: Locator) => Math.round((await dlg.boundingBox())!.width);
const answer = (dlg: Locator, name: string) => dlg.getByRole('button', { name, exact: true });

test('turn_on_groups: the title names the kind, the commands stand in groups by event, each one whole', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', {
    hooks: {
      Stop: [{ hooks: [cmd('./done.sh')] }],
      PreCompact: [{ hooks: [cmd('./note.sh')] }],
      PostToolUse: [{ matcher: 'Edit', hooks: [cmd('./format.sh --quiet')] }],
      PreToolUse: [{ matcher: 'Bash', hooks: [cmd('./check.sh  --strict'), cmd('node', { args: ['wipe all.js', '--yes'] })] }],
    },
  });
  const dlg = await ask(app, core);
  await expect(dlg).toHaveAccessibleName('Turn on the hook “guard”?');
  await expect(dlg.locator('.tn-lede')).toHaveText('It runs 5 hook commands by itself, in every new session.');
  await expect(dlg.locator('.tn-list h3')).toHaveText([/^Before the agent uses a tool\s*Bash\s*PreToolUse\s*2$/, /^After a tool finishes\s*Edit\s*PostToolUse\s*1$/, /^When the agent finishes its turn\s*Stop\s*1$/, /^Before the conversation is compacted\s*PreCompact\s*1$/]);
  // The arguments that a hook keeps in a list of their own are part of the command, quoted as a shell needs them.
  expect(await rows(dlg).allTextContents()).toEqual(['./check.sh  --strict', "node 'wipe all.js' --yes", './format.sh --quiet', './done.sh', './note.sh']);
  expect(await rows(dlg).locator('b').allTextContents()).toEqual(['./check.sh', 'node', './format.sh', './done.sh', './note.sh']);
  await expect(note(dlg)).toHaveText('All 5 commands are shown. To see what a script does, open it with Edit.');
  await expect(dlg.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
  // The list is reached with Tab, so the keys scroll it, and Tab goes round.
  await app.keyboard.press('Shift+Tab');
  await expect(dlg.locator('.tn-list')).toBeFocused();
  await app.keyboard.press('Tab');
  await expect(dlg.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
});

test('turn_on_look: the title and the space around a group stay as approved', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', before(many(2)));
  const dlg = await ask(app, core);
  const look = (el: Locator) => el.evaluate((e) => [getComputedStyle(e).fontSize, getComputedStyle(e).margin]);
  expect(await look(dlg.locator('h2'))).toEqual(['13px', '0px 0px 2px']);
  expect(await look(dlg.locator('.tn-g h3'))).toEqual(['13px', '14px 0px 4px']);
});

test('turn_on_one_command', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', before(many(1)));
  const dlg = await ask(app, core);
  await expect(dlg.locator('.tn-lede')).toHaveText('It runs 1 hook command by itself, in every new session.');
  await expect(note(dlg)).toHaveText('Its one command is shown. To see what a script does, open it with Edit.');
});

test('turn_on_limit: 200 commands are all shown; of 201 and 214 the line gives the exact number that is not', async ({ app, core }) => {
  test.slow();
  for (const [n, says] of [
    [200, 'All 200 commands are shown. To see what a script does, open it with Edit.'],
    [201, '1 of 201 commands is not shown. Read all of them with Edit before you turn it on.'],
    [214, '14 of 214 commands are not shown. Read all of them with Edit before you turn it on.'],
  ] as const) {
    put(core, 'hooks/hooks.json', before(many(n)));
    const dlg = await ask(app, core);
    await expect(rows(dlg)).toHaveCount(200);
    await expect(dlg.locator('.tn-lede')).toContainText(`${n} hook commands`);
    await expect(note(dlg)).toHaveText(says);
    await expect(note(dlg)).toHaveClass(n > 200 ? /cut/ : /^tn-note$/);
    expect(await dlg.locator('.tn-list').evaluate((l) => l.scrollTop), 'it opens at the first command').toBe(0);
    expect(await inView(note(dlg))).toBe(true);
    await app.keyboard.press('Escape');
  }
});

test('turn_on_never_says_all: a cut command, another kind of hook and commands in other files are named', async ({ app, core }) => {
  test.slow();
  const READ = 'Read all of them with Edit before you turn it on.';
  const OWN = 'This is your own item. Its files can run commands (plugin hooks, MCP servers). Read them with Edit before turning it on.';
  const says = async (text: string, lines: number) => {
    const dlg = await ask(app, core);
    await expect(note(dlg)).toHaveText(text);
    await expect(note(dlg)).toHaveClass(/cut/);
    await expect(rows(dlg)).toHaveCount(lines);
    await expect(dlg).not.toContainText(/\bAll \d/);
    await app.keyboard.press('Escape');
  };
  put(core, 'hooks/hooks.json', before([cmd('./a.sh ' + 'x'.repeat(400)), cmd('./b.sh')]));
  await says(`1 command is cut at 300 characters. ${READ}`, 2);
  // The cut counts the arguments of the list too.
  put(core, 'hooks/hooks.json', before([cmd('node', { args: ['x'.repeat(400)] })]));
  await says(`1 command is cut at 300 characters. ${READ}`, 1);
  put(core, 'hooks/hooks.json', before([cmd('./b.sh'), { type: 'prompt', prompt: 'Is this safe?' }, { type: 'http', url: 'http://127.0.0.1:1/x', command: './not-run.sh' }]));
  await says(`2 hooks of another kind are not shown. ${READ}`, 1);
  put(core, 'hooks/hooks.json', before([{ type: 'agent', prompt: 'Look at it.' }]));
  await says(`1 hook of another kind is not shown. ${READ}`, 0);
  put(core, 'hooks/hooks.json', before([...many(201), { type: 'agent', prompt: 'Look at it.' }]));
  await says(`1 of 201 commands is not shown. 1 hook of another kind is not shown. ${READ}`, 200);
  // Hooks that the manifest adds are in no list of the core.
  put(core, 'hooks/hooks.json', before(many(2)));
  put(core, '.claude-plugin/plugin.json', { name: 'guard', hooks: './more-hooks.json' });
  await says(OWN, 2);
  put(core, '.claude-plugin/plugin.json', { name: 'guard', description: 'Only words.' });
  const dlg = await ask(app, core);
  await expect(note(dlg)).toHaveText('All 2 commands are shown. To see what a script does, open it with Edit.');
});

test('turn_on_without_a_list: hooks that cannot be read show no list and no number', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', '{ not json');
  const dlg = await ask(app, core);
  await expect(dlg).toHaveAccessibleName('Turn on the hook “guard”?');
  await expect(dlg).toContainText('Its files can run commands (plugin hooks, MCP servers). Read them with Edit before turning it on.');
  await expect(dlg.locator('.tn-list')).toHaveCount(0);
  await expect(dlg).not.toContainText(/\d/);
});

test('turn_on_agent_plugin: an item with skills and hooks is named as an agent plugin and never says all', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', before(many(2)));
  put(core, 'skills/guard/SKILL.md', '---\nname: guard\ndescription: Guards.\n---\n');
  const dlg = await ask(app, core, 'Agent plugins');
  await expect(dlg).toHaveAccessibleName('Turn on the agent plugin “guard”?');
  await expect(rows(dlg)).toHaveCount(2);
  await expect(note(dlg)).toContainText('Its files can run commands');
});

test('turn_on_older_core: without the full number the window keeps the sentence with the old limit', async ({ app, core }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => ws.send(typeof m === 'string' && m.includes('"hook_') ? JSON.stringify(JSON.parse(m, (k, v) => (/^hook_(total|cut|other|more)$/.test(k) ? undefined : v))) : m));
  });
  put(core, 'hooks/hooks.json', before(many(3)));
  const dlg = await ask(app, core);
  await expect(rows(dlg)).toHaveCount(3);
  await expect(dlg).toContainText('It runs these commands on agent events');
  await expect(note(dlg)).toHaveText('At most 32 commands are listed, each cut at 300 characters, and other hook kinds are not listed. Read its files with Edit before turning it on.');
  await expect(dlg).not.toContainText('All 3');
});

test('turn_on_wraps: a very long command is read down, never sideways', async ({ app, core }) => {
  const long = './check.sh ' + 'x'.repeat(280);
  put(core, 'hooks/hooks.json', before([cmd(long)]));
  const dlg = await ask(app, core);
  await expect(rows(dlg)).toHaveText([long]);
  expect(await rows(dlg).evaluate((l) => l.getClientRects()[0].height)).toBeGreaterThan(36);
  expect(await dlg.evaluate((d) => [d, ...d.querySelectorAll('*')].filter((e) => e.scrollWidth > e.clientWidth && getComputedStyle(e).display !== 'inline').map((e) => e.className))).toEqual([]);
});

for (const [language, missing] of Object.entries({ en: '14 of 214', ko: '214', ja: '214', 'zh-Hans': '214', 'zh-Hant': '214', es: '14 de 214', fr: '14', pt: '14 de 214' }))
  test(`turn_on_small_window_${language}: at 900 x 560 the line and both answers are in view`, async ({ app, core }) => {
    await app.setViewportSize({ width: 900, height: 560 });
    put(core, 'hooks/hooks.json', before([...many(212), cmd('./a.sh ' + 'x'.repeat(400)), cmd('./b.sh')].reverse()));
    await openWindow(app, {}, core);
    await openSettings(app);
    await app.evaluate((language) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ ...JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}'), language })), language);
    await app.reload(); // Settings stays open
    await goPage(app, 'extensions');
    await app.locator('#ext-tab-hooks').click();
    await app.locator('[data-row="ext:custom:guard"]').getByRole('switch').click();
    const dlg = app.getByRole('alertdialog');
    await expect(note(dlg)).toContainText(missing);
    await expect(note(dlg)).toContainText('300');
    if (language !== 'en') await expect(dlg).not.toContainText(/Turn on|commands|Read all|Before the agent/);
    for (const el of [note(dlg), dlg.getByRole('button').first(), dlg.getByRole('button').last(), rows(dlg).first()]) expect(await inView(el)).toBe(true);
    expect(await dlg.evaluate((d) => d.scrollHeight <= d.clientHeight), 'only the list scrolls').toBe(true);
  });

test('turn_on_reads_first: the question opens on the commands of this moment, and not at all when they cannot be read', async ({ app, core }) => {
  const list = await reads(app);
  put(core, 'hooks/hooks.json', before(many(1)));
  const on = await turnOn(app, core);
  await expect(on).not.toBeChecked();
  put(core, 'hooks/hooks.json', before([cmd('./new.sh')]));
  list.refuse = 'the list was refused';
  await on.click();
  await expect(app.locator('.ext-page')).toContainText('the list was refused');
  await expect(app.getByRole('alertdialog')).toHaveCount(0);
  list.refuse = '';
  await on.click();
  await expect(rows(app.getByRole('alertdialog'))).toHaveText(['./new.sh']);
});

test('turn_on_reads_again: a list that changed is asked about anew, and nothing is turned on', async ({ app, core }) => {
  const list = await reads(app);
  put(core, 'hooks/hooks.json', before(many(60)));
  const on = await turnOn(app, core);
  await on.click();
  const dlg = app.getByRole('alertdialog');
  await expect(rows(dlg)).toHaveCount(60);
  const first = await width(dlg);
  await drag(app, 'e', 40, 0);
  expect(await width(dlg)).toBe(first + 80);
  await dlg.locator('.tn-list').evaluate((l) => (l.scrollTop = l.scrollHeight));
  put(core, 'hooks/hooks.json', before([cmd('./other.sh'), ...many(60)]));
  await answer(dlg, 'Turn on').click();
  await expect(rows(dlg)).toHaveCount(61);
  expect(await inView(rows(dlg).first())).toBe(true);
  await expect(answer(dlg, 'Cancel')).toBeFocused();
  expect(await width(dlg), 'a new question has its own size').toBe(first);
  await expect(on).not.toBeChecked();

  // The read fails: the question stays, with the error.
  list.refuse = 'the list was refused';
  await answer(dlg, 'Turn on').click();
  await expect(dlg.getByRole('alert')).toContainText('the list was refused');
  await expect(on).not.toBeChecked();
  list.refuse = '';

  // Cancel while the list is read: nothing is turned on after it.
  list.held = [];
  await answer(dlg, 'Turn on').click();
  await expect.poll(() => list.held!.length).toBe(1);
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  list.held.forEach((go) => go());
  list.held = null;
  await settled(app);
  await on.click();
  await expect(rows(dlg)).toHaveCount(61);
  await expect(on).not.toBeChecked();
  await answer(dlg, 'Turn on').click();
  await expect(dlg).toHaveCount(0);
  await expect(on).toBeChecked();
});

test('turn_on_another_kind: an item that became an agent plugin is asked about in view', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', before(many(2)));
  const dlg = await ask(app, core);
  put(core, 'skills/guard/SKILL.md', '---\nname: guard\ndescription: Guards.\n---\n');
  await answer(dlg, 'Turn on').click();
  await expect(dlg).toHaveAccessibleName('Turn on the agent plugin “guard”?');
  await expect(answer(dlg, 'Cancel')).toBeFocused();
  for (const el of [rows(dlg).first(), note(dlg), answer(dlg, 'Cancel'), answer(dlg, 'Turn on')]) expect(await inView(el)).toBe(true);
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
});

test('turn_on_pressed_twice: of two slow reads the last one opens the question, and Cancel closes it for good', async ({ app, core }) => {
  const list = await reads(app);
  put(core, 'hooks/hooks.json', before(many(1)));
  const on = await turnOn(app, core);
  await settled(app);
  list.held = [];
  await on.click();
  await on.click();
  await expect.poll(() => list.held!.length).toBe(2);
  const dlg = app.getByRole('alertdialog');
  list.held.shift()!();
  await app.waitForTimeout(300);
  await expect(dlg).toHaveCount(0);
  list.held.shift()!();
  await expect(answer(dlg, 'Cancel')).toBeFocused();
  await app.keyboard.press('Escape');
  await app.waitForTimeout(300);
  await expect(dlg).toHaveCount(0);
  await expect(on).not.toBeChecked();
});

test('turn_on_cancelled_among_reads: a reload by a save lets no older press open the question after Cancel', async ({ app, core }) => {
  const list = await reads(app);
  put(core, 'hooks/hooks.json', before(many(1)));
  const on = await turnOn(app, core);
  await app.getByRole('button', { name: 'Edit the files of guard' }).click();
  await app.getByRole('textbox', { name: 'hooks/hooks.json' }).fill(JSON.stringify(before(many(2))));
  await settled(app);
  const dlg = app.getByRole('alertdialog');
  const held: (() => void)[] = (list.held = []);
  await on.click();
  await expect.poll(() => held.length).toBe(1);
  await app.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => held.length).toBe(2);
  held.shift()!(); // the first press
  await expect(answer(dlg, 'Cancel')).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  await on.click();
  await expect.poll(() => held.length).toBe(2);
  held.shift()!(); // the reload
  await app.waitForTimeout(300);
  await on.click();
  await expect.poll(() => held.length).toBe(2);
  held.shift()!(); // the second press, older than the third
  await app.waitForTimeout(300);
  await expect(dlg).toHaveCount(0);
  held.shift()!();
  await expect(rows(dlg)).toHaveCount(2);
  await app.keyboard.press('Escape');
  await app.waitForTimeout(300);
  await expect(dlg).toHaveCount(0);
  await expect(on).not.toBeChecked();
});

test('turn_on_answered_twice: two fast presses on "Turn on" turn the item on once', async ({ app, core }) => {
  const list = await reads(app);
  put(core, 'hooks/hooks.json', before(many(1)));
  const on = await turnOn(app, core);
  await on.click();
  const dlg = app.getByRole('alertdialog');
  await expect(answer(dlg, 'Cancel')).toBeFocused();
  await settled(app);
  const held: (() => void)[] = (list.held = []);
  await answer(dlg, 'Turn on').click();
  await answer(dlg, 'Turn on').click();
  await expect.poll(() => held.length).toBe(2);
  held.splice(0).forEach((go) => go());
  await expect(dlg).toHaveCount(0);
  await expect.poll(stored(core)).toEqual(['nunchiro', 'custom:guard']);
  await app.waitForTimeout(300);
  await expect(on).toBeChecked();
  await expect(dlg).toHaveCount(0);
  await expect(app.locator('.ext-page').getByRole('alert')).toHaveCount(0);
  expect(stored(core)()).toEqual(['nunchiro', 'custom:guard']);
  expect(list.saves).toBe(1);
});

for (const when of ['both reads are slow', 'the first press saves'])
  test(`turn_on_changed_between_presses: the new question stays when ${when}`, async ({ app, core }) => {
    const list = await reads(app);
    put(core, 'hooks/hooks.json', before([cmd('./a.sh')]));
    await (await turnOn(app, core)).click();
    const dlg = app.getByRole('alertdialog');
    await expect(answer(dlg, 'Cancel')).toBeFocused();
    await settled(app);
    const held: (() => void)[] = (list.held = []);
    const saves: (() => void)[] = (list.heldSaves = []);
    const saving = when === 'the first press saves';
    await answer(dlg, 'Turn on').click();
    await expect.poll(() => held.length).toBe(1);
    if (!saving) {
      await answer(dlg, 'Turn on').click();
      await expect.poll(() => held.length).toBe(2);
    }
    held.shift()!();
    if (saving) {
      await expect.poll(() => saves.length).toBe(1);
      await answer(dlg, 'Turn on').click();
      await expect.poll(() => held.length).toBe(1);
    } else await app.waitForTimeout(300);
    put(core, 'hooks/hooks.json', before([cmd('./b.sh')]));
    held.shift()!();
    await expect(rows(dlg)).toHaveText(['./b.sh']);
    saves.forEach((go) => go());
    await app.waitForTimeout(500);
    await expect(rows(dlg)).toHaveText(['./b.sh']);
    await expect(answer(dlg, 'Cancel')).toBeFocused();
    expect(list.saves, 'the new question waits for its own answer').toBe(saving ? 1 : 0);
  });

test('turn_off_while_the_list_is_read: the press acts at once', async ({ app, core }) => {
  const list = await reads(app);
  put(core, 'hooks/hooks.json', before(many(1)));
  put(core, '../other/hooks/hooks.json', before(many(1)));
  const on = await turnOn(app, core);
  await on.click();
  const dlg = app.getByRole('alertdialog');
  await answer(dlg, 'Turn on').click();
  await expect.poll(stored(core)).toEqual(['nunchiro', 'custom:guard']);
  await expect(dlg).toHaveCount(0);
  await settled(app);
  const held: (() => void)[] = (list.held = []);
  await app.locator('[data-row="ext:custom:other"]').getByRole('switch').click();
  await expect.poll(() => held.length).toBe(1);
  await on.click();
  await expect.poll(stored(core)).toEqual(['nunchiro']);
  await expect(on).not.toBeChecked();
  held.shift()!();
  await expect(dlg).toHaveAccessibleName('Turn on the hook “other”?');
});

test('turn_on_heading_sticks: only at the size of its own, in a high app window', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', before(many(60)));
  const dlg = await ask(app, core);
  const stays = async () => {
    await dlg.locator('.tn-list').evaluate((l) => (l.scrollTop = 400));
    return inView(dlg.locator('.tn-g h3'));
  };
  expect(await stays(), 'own size').toBe(true);
  await app.setViewportSize({ width: 900, height: 560 });
  expect(await stays(), 'a low app window').toBe(false);
  await app.setViewportSize({ width: 1440, height: 900 });
  await drag(app, 's', 0, -100);
  expect(await stays(), 'resized by hand').toBe(false);
});

test('turn_on_long_matcher: it wraps in its group, and its command and count stay in reach', async ({ app, core }) => {
  const matcher = 'mcp__garden__'.repeat(23).slice(0, 299);
  put(core, 'hooks/hooks.json', { hooks: { PreToolUse: [{ matcher, hooks: [cmd('./check.sh')] }], ['E'.repeat(299)]: [{ hooks: [cmd('./last.sh')] }] } });
  const dlg = await ask(app, core);
  await expect(dlg.locator('.tn-m')).toHaveText(matcher);
  await expect(note(dlg)).toContainText('All 2 commands are shown.');
  for (const size of ['as opened', 'smallest']) {
    if (size === 'smallest') await drag(app, 'se', -700, -860);
    for (const head of await dlg.locator('.tn-g h3').all()) {
      expect(await head.evaluate((h) => h.scrollWidth <= h.clientWidth), size).toBe(true);
      const [h, n] = [(await head.boundingBox())!, (await head.locator('.tn-n').boundingBox())!];
      expect(n.x + n.width, `the count, ${size}`).toBeLessThanOrEqual(h.x + h.width);
    }
    for (const row of await rows(dlg).all()) {
      await row.evaluate((r) => r.scrollIntoView({ block: 'end' }));
      expect(await inView(row), `a command, ${size}`).toBe(true);
    }
  }
});

test('turn_on_smallest_with_everything: a long name, all warnings and an error leave every sentence and both answers in reach', async ({ app, core }) => {
  const list = await reads(app);
  const name = `${'check-'.repeat(10)}last`;
  const folder = path.join(core.home, 'extensions', name);
  fs.mkdirSync(path.join(folder, 'hooks'), { recursive: true });
  fs.writeFileSync(path.join(folder, '.mcp.json'), '{}');
  fs.writeFileSync(path.join(folder, 'hooks/hooks.json'), JSON.stringify({
    hooks: {
      PermissionRequest: [{ matcher: 'Edit|Write|MultiEdit|NotebookEdit|Bash|WebFetch|WebSearch', hooks: [cmd('./b.sh'), cmd('./c.sh')] }],
      PreToolUse: [
        { matcher: 'W'.repeat(70), hooks: [cmd('./d.sh'), cmd('./e.sh')] },
        { matcher: 'Bash', hooks: [cmd('./a.sh ' + 'x'.repeat(400)), ...many(200), { type: 'prompt', prompt: 'Is this safe?' }] },
      ],
    },
  }));
  await (await turnOn(app, core, 'Hooks', name)).click();
  const dlg = app.getByRole('alertdialog');
  await expect(rows(dlg)).toHaveCount(200);
  await drag(app, 'se', -700, -860);
  list.refuse = 'the list of the extensions could not be read, because its folder was not there at that moment';
  await answer(dlg, 'Turn on').click();
  await expect(dlg.getByRole('alert')).toBeVisible();
  expect(await dlg.evaluate((d: HTMLElement) => [d.offsetWidth, d.offsetHeight])).toEqual([380, 340]);
  const short = ['./b.sh', './c.sh', './d.sh', './e.sh'].map((c) => rows(dlg).filter({ hasText: c }));
  for (const el of [dlg.locator('h2'), dlg.locator('.tn-lede'), ...short, note(dlg), dlg.getByRole('alert')]) {
    await el.evaluate((e) => e.scrollIntoView({ block: 'center' }));
    for (const seen of [el, answer(dlg, 'Cancel'), answer(dlg, 'Turn on')]) expect(await inView(seen), (await el.textContent())!).toBe(true);
  }
});

test('turn_on_taller_without_a_list: the answers stay at the bottom', async ({ app, core }) => {
  put(core, 'hooks/hooks.json', '{ not json');
  const dlg = await ask(app, core);
  await drag(app, 's', 0, 150);
  const [d, b] = [(await dlg.boundingBox())!, (await answer(dlg, 'Cancel').boundingBox())!];
  expect(d.height).toBeGreaterThan(400);
  expect(d.y + d.height - b.y - b.height).toBeLessThanOrEqual(18);
});
