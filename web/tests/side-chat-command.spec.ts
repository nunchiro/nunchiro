// The first message of a side chat carries what the main chat did. A command is read only at the start of a message, so it
// goes out alone, and the context goes with the next real message, once. Real core, fake agents.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page, WebSocketRoute } from '@playwright/test';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, REPO, test, type Core } from './fixtures';

const CONTEXT = 'what-the-main-chat-did';

/** Every text that the window writes to a session. The preview of the main chat is answered here: the fake wrote no transcript. */
async function wire(app: Page) {
  const st = { items: {} as Record<string, unknown[]>, refuse: false, preview: null as null | Promise<void>, steer: null as null | Promise<void>, image: null as null | Promise<void>, refuseEnter: false, push: () => {} };
  const sockets = new Set<WebSocketRoute>();
  let last = '';
  const patch = (raw: string) => {
    const msg = JSON.parse(raw);
    for (const s of msg.sessions ?? []) if (st.items[s.id]) s.pending = st.items[s.id];
    return JSON.stringify(msg);
  };
  st.push = () => {
    if (last) for (const ws of sockets) ws.send(patch(last));
  };
  const sent: { op: string; id: string; text: string }[] = [];
  const enters = new Set<number>(); // the Enter after a text, until the core answered it
  await app.routeWebSocket(/\/ws$/, (ws) => {
    sockets.add(ws);
    ws.onClose(() => sockets.delete(ws));
    const server = ws.connectToServer();
    server.onMessage((m) => {
      ws.send(typeof m === 'string' && m.includes('"event":"snapshot"') ? patch((last = m)) : m);
      if (typeof m === 'string' && enters.size) enters.delete(JSON.parse(m).id);
    });
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'handoff_preview') return void Promise.resolve(st.preview).then(() => ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'handoff_preview', text: `${CONTEXT}-${f.request.id}`, prompts: 1, files: 0, bytes: CONTEXT.length } } })));
      if (f?.request?.op === 'send_text' && st.refuse) {
        st.refuse = false;
        return ws.send(JSON.stringify({ id: f.id, response: { Err: 'the terminal is busy' } }));
      }
      if (f?.request?.op === 'send_text' || f?.request?.op === 'steer_now') sent.push({ op: f.request.op, id: f.request.id, text: f.request.text.replace(/\x1b\[20[01]~/g, '') });
      if (f?.request?.op === 'send_text') enters.add(-1);
      if (f?.request?.op === 'image_put' && st.image) return void st.image.then(() => ws.send(JSON.stringify({ id: f.id, response: { Err: 'the disk is full' } })));
      if (f?.request?.op === 'send_keys' && st.refuseEnter) {
        st.refuseEnter = false;
        enters.delete(-1);
        return ws.send(JSON.stringify({ id: f.id, response: { Err: 'a question is open; current line not cleared: the terminal changed' } }));
      }
      if (f?.request?.op === 'send_keys') (enters.delete(-1), enters.add(f.id));
      if (f?.request?.op === 'steer_now') enters.add(f.id);
      if (f?.request?.op === 'steer_now' && st.steer) return void st.steer.then(() => server.send(m));
      server.send(m);
    });
  });
  return { st, sent, going: () => enters.size };
}

function start(core: Core, kind: 'claude' | 'codex' | 'acp') {
  if (kind === 'acp') {
    fs.writeFileSync(agentsToml(core), tomlEntry('talker', fakeAcp(core, 'talker', 'talker 1.0', ['modes:request-review,accept-edits,plan'])));
    const hash = ownerOk(core, { op: 'acp_agent_status', name: 'talker' }).view.hash as string;
    ownerOk(core, { op: 'acp_agent_grant', name: 'talker', hash });
    return ownerOk(core, { op: 'start', session: { kind, project: core.project('demo'), args: ['talker'], model: null, effort: null, resume: null } }).session.id as string;
  }
  fs.writeFileSync(path.join(core.home, 'bin', kind), fs.readFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode')), { mode: 0o700 });
  return (core.cli('session', 'start', '--kind', kind, '--project', core.project('demo'), '--label', 'main').session as { id: string }).id;
}

async function sideChat(app: Page, core: Core, kind: 'claude' | 'codex' | 'acp') {
  const main = start(core, kind);
  const { st, sent, going } = await wire(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${main}"]`).click();
  await app.getByRole('button', { name: 'Side chat' }).click();
  await expect(app.locator('.split [data-handoff-chip]')).toBeVisible();
  const side = (await app.locator('.split [data-side-chat]').getAttribute('data-side-chat'))!;
  const box = app.locator(`textarea[data-draft-for="${side}"]:visible`).first();
  const say = async (text: string, key = 'Enter') => {
    await expect.poll(going).toBe(0); // the box takes no Enter while the message before is on its way
    await box.fill(text);
    if (/^\/\w+$/.test(text)) {
      // The menu of commands is open and takes the first Enter.
      await expect(app.getByRole('option', { name: new RegExp(`^${text}\\b`) }).first()).toBeVisible();
      await box.press('Enter');
      await expect(box).toHaveValue(`${text} `);
    }
    await box.press(key);
  };
  const texts = () => sent.filter((s) => s.id === side).map((s) => s.text);
  return { main, side, box, say, texts, sent, st, going };
}

for (const [kind, commands] of [
  ['claude', ['/compact keep the names', '!ls -la']],
  ['codex', ['/compact', '!ls -la']],
] as const)
  test(`side_chat_command_${kind}: a command goes out alone, and the context goes once with the next message`, async ({ app, core }) => {
    const { say, texts } = await sideChat(app, core, kind);
    for (const [i, command] of commands.entries()) {
      await say(command);
      await expect.poll(texts).toHaveLength(i + 1);
      expect(texts()[i]).toBe(command);
      await expect(app.locator('[data-handoff-chip]')).toBeVisible();
    }
    await say('say:one');
    await expect.poll(texts).toHaveLength(commands.length + 1);
    expect(texts().at(-1)).toContain(CONTEXT);
    expect(texts().at(-1)).toMatch(/say:one$/);
    await expect(app.locator('[data-handoff-chip]')).toHaveCount(0);
    await say('say:two');
    await expect.poll(texts).toHaveLength(commands.length + 2);
    expect(texts().at(-1)).toBe('say:two');
  });

for (const kind of ['claude', 'codex'] as const)
  test(`side_chat_panel_${kind}: /config as the first message opens the terminal of the side chat`, async ({ app, core }) => {
    const { side, say, texts } = await sideChat(app, core, kind);
    await say('/config');
    await expect.poll(texts).toEqual(['/config']);
    // The side slot shows the terminal of the chat in front, so the side chat comes to the front.
    await expect(app.locator(`.tab[data-tab="${side}"]`)).toHaveAttribute('aria-selected', 'true');
    await expect(app.locator('[data-side-pane]:not([hidden])')).toBeVisible();
    await expect(app.locator('[data-handoff-chip]')).toBeVisible();
    await say('hello');
    await expect.poll(texts).toHaveLength(2);
    expect(texts()[1]).toContain(CONTEXT);
    expect(texts()[1]).toMatch(/hello$/);
  });



const startup = (id: string) => ({ id: 'start-1', session_id: id, scope: 'x', kind: 'question', text: 'Import the settings?\n\n❯ 1. Yes\n  2. No', choices: ['Yes', 'No'].map((label, i) => ({ label, keys: [String(i + 1)] })), sources: ['screen'], observed_at: Date.now(), actionable: true, reconciled: true });
test('side_chat_held_command: a command that waited for the first question opens its terminal when it goes in', async ({ app, core }) => {
  const { side, say, texts, st } = await sideChat(app, core, 'claude');
  st.items[side] = [startup(side)];
  st.push();
  await expect(app.locator('.split .deccard.docked')).toBeVisible();
  await say('/config');
  await expect(app.locator('.split .queued.held')).toContainText('/config');
  expect(texts()).toEqual([]);
  st.items[side] = [];
  st.push();
  await expect.poll(texts).toEqual(['/config']);
  await expect(app.locator(`.tab[data-tab="${side}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('[data-side-pane]:not([hidden])')).toBeVisible();
  await expect(app.locator('[data-handoff-chip]')).toBeVisible();
});

test('side_chat_codex_permissions: a command that the menu marks "Opens terminal" opens it', async ({ app, core }) => {
  const { side, say, texts } = await sideChat(app, core, 'codex');
  await say('/permissions');
  await expect.poll(texts).toEqual(['/permissions']);
  await expect(app.locator(`.tab[data-tab="${side}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('[data-side-pane]:not([hidden])')).toBeVisible();
});


test('side_chat_two: each side chat keeps its own context, also after a refused send', async ({ app, core }) => {
  const a = await sideChat(app, core, 'claude');
  await a.say('!ls');
  await expect.poll(a.texts).toEqual(['!ls']);
  const b = (core.cli('session', 'start', '--kind', 'claude', '--project', core.project('demo'), '--label', 'second').session as { id: string }).id;
  await app.locator(`.tab[data-tab="${b}"]`).click();
  await app.getByRole('button', { name: 'Side chat' }).click();
  await expect(app.locator('.split [data-handoff-chip]')).toBeVisible();
  const bSide = (await app.locator('.split [data-side-chat]').getAttribute('data-side-chat'))!;
  expect(bSide).not.toBe(a.side);
  await app.locator(`.tab[data-tab="${a.main}"]`).click();
  await expect(app.locator('.split [data-side-chat]')).toHaveAttribute('data-side-chat', a.side);
  await expect(app.locator('.split [data-handoff-chip]')).toBeVisible();
  // Refused before a byte was written: the words are back in the box, and each context is where it was.
  a.st.refuse = true;
  await a.say('hello');
  await expect(a.box).toHaveValue('hello');
  await expect(app.locator('.split [data-handoff-chip]')).toBeVisible();
  await a.box.press('Enter');
  await expect.poll(a.texts).toHaveLength(2);
  expect(a.texts()[1]).toContain(`${CONTEXT}-${a.main}`);
  await app.locator(`.tab[data-tab="${b}"]`).click();
  const box = app.locator(`textarea[data-draft-for="${bSide}"]:visible`).first();
  await box.fill('hi');
  await box.press('Enter');
  const toB = () => a.sent.filter((s) => s.id === bSide).map((s) => s.text);
  await expect.poll(toB).toHaveLength(1);
  expect(toB()[0]).toContain(`${CONTEXT}-${b}`);
});

for (const words of ['/Users/me/notes.md is new', '/tmp is full', '/my-skill do it'])
  test(`side_chat_ordinary_words: "${words}" is no command of the list and carries the context`, async ({ app, core }) => {
    const { say, texts } = await sideChat(app, core, 'claude');
    await say(words);
    await expect.poll(texts).toHaveLength(1);
    expect(texts()[0]).toContain(CONTEXT);
    expect(texts()[0].endsWith(words)).toBe(true);
  });

test('side_chat_acp: a message to an ACP agent carries the context, as before', async ({ app, core }) => {
  const { say, texts } = await sideChat(app, core, 'acp');
  await say('/help me');
  await expect.poll(texts).toHaveLength(1);
  expect(texts()[0]).toContain(CONTEXT);
});

test('side_chat_attachment: a command with a file goes as before, with the context', async ({ app, core }) => {
  execFileSync('git', ['init', '-q'], { cwd: core.project('demo') });
  fs.writeFileSync(path.join(core.project('demo'), 'notes.txt'), 'x');
  const { box, texts } = await sideChat(app, core, 'claude');
  await box.click();
  await app.keyboard.type('@notes');
  await app.getByRole('option', { name: /notes\.txt/ }).first().click();
  await expect(app.locator('.split .cchip')).toHaveCount(1);
  await box.fill('/compact keep the names');
  await box.press('Enter');
  await expect.poll(texts).toHaveLength(1);
  expect(texts()[0]).toContain(CONTEXT);
  expect(texts()[0]).toContain('notes.txt');
});

test('side_chat_second_press: a second quick Enter after a command sends nothing, and the context stays', async ({ app, core }) => {
  const { box, texts, going } = await sideChat(app, core, 'claude');
  await box.fill('!ls');
  await box.press('Enter');
  await box.press('Enter');
  await expect.poll(() => texts().length > 0 && going() === 0).toBe(true);
  await app.waitForTimeout(400); // long enough for a wrong send
  expect(texts()).toEqual(['!ls']);
  await expect(app.locator('[data-handoff-chip]')).toBeVisible();
});

test('side_chat_ctrl_enter: a command goes alone as "send now", words go with the context', async ({ app, core }) => {
  const { side, say, sent } = await sideChat(app, core, 'claude');
  const ops = () => sent.filter((s) => s.id === side).map((s) => s.op);
  await say('!ls', 'Control+Enter');
  await expect.poll(ops).toEqual(['steer_now']);
  expect(sent[0].text).toBe('!ls');
  await expect(app.locator('[data-handoff-chip]')).toBeVisible();
  await say('hello', 'Control+Enter');
  await expect.poll(ops).toEqual(['steer_now', 'send_text']);
  expect(sent[1].text).toContain(CONTEXT);
  expect(sent[1].text).toMatch(/hello$/);
});

test('side_chat_no_overtaking: Ctrl+Enter waits while the message with the context is on its way', async ({ app, core }) => {
  const { box, say, texts, st } = await sideChat(app, core, 'claude');
  let go = () => {};
  st.preview = new Promise((done) => (go = done));
  await say('first');
  await box.fill('second');
  await box.press('Control+Enter');
  await app.waitForTimeout(400); // long enough to overtake
  expect(texts()).toEqual([]);
  await expect(box).toHaveValue('second');
  go();
  await expect.poll(texts).toHaveLength(1);
  expect(texts()[0]).toContain(CONTEXT);
  expect(texts()[0]).toMatch(/first$/);
});

test('side_chat_held_is_not_lost: a command that waits stays while the message with the context is on its way', async ({ app, core }) => {
  const { side, box, say, texts, st } = await sideChat(app, core, 'claude');
  st.items[side] = [startup(side)];
  st.push();
  await expect(app.locator('.split .deccard.docked')).toBeVisible();
  await say('/config');
  await expect(app.locator('.split .queued.held')).toContainText('/config');
  let go = () => {};
  st.preview = new Promise((done) => (go = done));
  await box.fill('hello');
  await box.press('Enter');
  st.items[side] = [];
  st.push(); // the question is answered while the context is still being read
  await app.waitForTimeout(400);
  expect(texts()).toEqual([]);
  go();
  await expect.poll(texts).toHaveLength(2);
  expect(texts()[0]).toMatch(/hello$/);
  expect(texts()[1]).toBe('/config');
});

test('side_chat_ctrl_enter_counts: a command sent with Ctrl+Enter is on its way too, so the next one waits', async ({ app, core }) => {
  const { box, say, texts, st } = await sideChat(app, core, 'claude');
  let go = () => {};
  st.steer = new Promise((done) => (go = done));
  await say('!ls', 'Control+Enter');
  await expect.poll(texts).toEqual(['!ls']);
  await box.fill('/compact keep the names');
  await box.press('Enter');
  await app.waitForTimeout(400); // long enough to overtake
  expect(texts()).toEqual(['!ls']);
  await expect(box).toHaveValue('/compact keep the names');
  go();
  await expect(async () => {
    await box.press('Enter');
    expect(texts()).toHaveLength(2);
  }).toPass();
  expect(texts()[1]).toBe('/compact keep the names');
});

test('side_chat_held_after_a_failed_image: a held command goes when the message before it stops at its image', async ({ app, core }) => {
  const { side, box, say, texts, st } = await sideChat(app, core, 'claude');
  st.items[side] = [startup(side)];
  st.push();
  await expect(app.locator('.split .deccard.docked')).toBeVisible();
  await say('/config');
  await expect(app.locator('.split .queued.held')).toContainText('/config');
  let fail = () => {};
  st.image = new Promise((done) => (fail = done));
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
  await app.locator('.split .composer input[type=file]').setInputFiles({ name: 'p.png', mimeType: 'image/png', buffer: png });
  await expect(app.locator('.split .ichip')).toHaveCount(1);
  await box.fill('look at this');
  await box.press('Enter');
  st.items[side] = [];
  st.push(); // the question is answered while the image is on its way
  await app.waitForTimeout(400);
  expect(texts()).toEqual([]);
  fail();
  await expect.poll(texts).toEqual(['/config']);
  // The command brought the side chat to the front, and its box with it.
  await expect(box).toHaveValue('look at this');
  await expect(app.locator('[data-handoff-chip]:visible')).toHaveCount(1);
});

test('side_chat_held_behind_an_enter: a held command waits while the message before it still needs its Enter', async ({ app, core }) => {
  const { side, box, say, texts, st } = await sideChat(app, core, 'claude');
  st.items[side] = [startup(side)];
  st.push();
  await expect(app.locator('.split .deccard.docked')).toBeVisible();
  await say('/config');
  await expect(app.locator('.split .queued.held')).toContainText('/config');
  let go = () => {};
  st.preview = new Promise((done) => (go = done));
  st.refuseEnter = true;
  await box.fill('hello');
  await box.press('Enter');
  st.items[side] = [];
  st.push();
  go();
  await expect.poll(texts).toHaveLength(1);
  await app.waitForTimeout(600); // long enough for the command to go in front of the Enter
  expect(texts()).toHaveLength(1);
  await expect(app.locator('.split .queued.held')).toContainText('/config');
  await box.press('Enter'); // only the Enter goes again
  await expect.poll(texts).toHaveLength(2);
  expect(texts()[0]).toMatch(/hello$/);
  expect(texts()[1]).toBe('/config');
});
