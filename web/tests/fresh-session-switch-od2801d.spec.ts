// OD28-01d: a session with no user message yet switches agent and model from the composer's picker, with no hand-off.
// Real core, fake agents (crates/nunchiro/tests/fixtures and the fake ACP agent).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { keepMode } from '../src/picker/keep';
import type { AgentPermissions } from '../src/settings/accounts/sections';
import type { Session } from '../src/types';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

const FIXTURES = path.join(REPO, 'crates/nunchiro/tests/fixtures');
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
function fakeAgents(core: Core) {
  fs.copyFileSync(path.join(FIXTURES, 'claude-picker'), path.join(core.home, 'bin/claude'));
  fs.copyFileSync(path.join(FIXTURES, 'codex-picker'), path.join(core.home, 'bin/codex'));
}
function approved(core: Core) {
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', fakeAcp(core, 'acme', 'acme 0.9.1')));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });
}
type Row = { id: string; kind: string; state: string; model?: string; acp_agent?: string; cwd: string; permission_mode?: string };
const running = (core: Core) => (core.cli('snapshot', '--json').sessions as Row[]).filter((s) => s.state === 'running');
type Started = { id: string; agent_session_id: string; cwd: string };
/** A session started the way the window starts one: the owner's start, so it runs in the agent's stored permission. */
async function start(app: Page, core: Core, kind: string) {
  const reply = await app.evaluate(
    ([k, p]) =>
      new Promise<{ Ok?: { session: Started }; Err?: string }>((ok) => {
        const ws = new WebSocket(`ws://127.0.0.1:${window.__NUNCHIRO__!.port}/ws`, ['nunchiro.v1', `nunchiro.token.${window.__NUNCHIRO__!.token}`]);
        ws.onopen = () => ws.send(JSON.stringify({ id: 1, request: { op: 'start', session: { kind: k, project: p, model: null, effort: null, resume: null } } }));
        ws.onmessage = (e) => {
          const m = JSON.parse(e.data);
          if (m.id === 1) (ws.close(), ok(m.response));
        };
      }),
    [kind, core.project('demo')] as const,
  );
  if (!reply.Ok) throw new Error(`start ${kind}: ${reply.Err}`);
  await expect(app.locator(`.tab[data-tab="${reply.Ok.session.id}"]`)).toBeVisible();
  return reply.Ok.session;
}
/** A Claude session in `mode`, its footer drawn (`--fixture-footer`) so the core reads the mode as it reads Claude's. */
const claudeIn = (core: Core, mode: string) =>
  ownerOk(core, { op: 'start', session: { kind: 'claude', project: core.project('demo'), args: ['--permission-mode', mode, '--fixture-footer'], model: null, effort: null, resume: null } }).session as Started;
/** The owner's own model ids, written as the window writes them. */
function seed(app: Page, value: unknown) {
  return app.evaluate(
    (v) =>
      new Promise<void>((ok) => {
        const ws = new WebSocket(`ws://127.0.0.1:${window.__NUNCHIRO__!.port}/ws`, ['nunchiro.v1', `nunchiro.token.${window.__NUNCHIRO__!.token}`]);
        ws.onopen = () => ws.send(JSON.stringify({ id: 1, request: { op: 'quit_settings', patch: { features: { 'agents.custom_models': v } } } }));
        ws.onmessage = (e) => JSON.parse(e.data).id === 1 && (ws.close(), ok());
      }),
    value,
  );
}

/** Every request the window sends. */
function watch(app: Page) {
  const sent: { op: string; [k: string]: unknown }[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', (f) => {
      const r = typeof f.payload === 'string' ? JSON.parse(f.payload).request : undefined;
      if (r) sent.push(r);
    }),
  );
  return (op: string) => sent.filter((r) => r.op === op);
}

const chip = (app: Page) => app.locator('[data-picker="model"]');
const popover = (app: Page) => app.locator('.pk-pop');
const rows = (app: Page) => popover(app).locator('[data-menu="model"]').getByRole('menuitemradio');
async function openTab(app: Page, agent: string) {
  if (!(await popover(app).count())) await chip(app).click();
  await popover(app).getByRole('tab', { name: agent, exact: true }).click();
}

test('fresh session: another agent tab lists its models, and the pick replaces the session with that agent', async ({ app, core }) => {
  fakeAgents(core);
  const ops = watch(app);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await app.locator('#composer').fill('half a thought');
  await app.locator('.composer input[type=file]').setInputFiles({ name: 'p.png', mimeType: 'image/png', buffer: PNG });
  await expect(app.locator('.composer .ichip')).toHaveCount(1);

  await openTab(app, 'Codex');
  await expect(rows(app).nth(1)).toBeVisible();
  await expect(popover(app)).not.toContainText('hands this chat over');
  await expect(popover(app).locator('[data-item="handoff-codex"]')).toHaveCount(0);
  const picked = (await rows(app).nth(1).locator('.pk-lab').innerText()).trim();
  await rows(app).nth(1).click();
  await popover(app).locator('[data-menu="effort"]').getByRole('menuitemradio', { name: 'High', exact: true }).click();
  expect(running(core).map((x) => x.kind)).toEqual(['claude']); // the pick waits for the popover to close
  await app.keyboard.press('Escape');

  await expect.poll(() => running(core).map((x) => x.kind)).toEqual(['codex']);
  expect(running(core)[0].model).toBeTruthy();
  await expect(chip(app)).toContainText(picked);
  await expect(chip(app)).toContainText('High');
  await expect(app.locator('#composer')).toHaveValue('half a thought');
  await expect(app.locator('.composer .ichip')).toHaveCount(1); // the attached image moved with the words
  await expect(app.locator('.tab[data-tab]')).toHaveCount(1);
  // The empty session it replaced leaves no row behind.
  await expect(app.getByRole('navigation', { name: 'Projects' }).getByRole('button', { name: /New Claude session/ })).toHaveCount(0);
  expect(ops('handoff_send')).toHaveLength(0);
});

test('fresh session: an approved ACP agent and back to Claude, each with the picked model', async ({ app, core }) => {
  fakeAgents(core);
  approved(core);
  // The core lists an agent's models once it has run.
  const before = ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['acme'], model: null, effort: null, resume: null } }).session.id as string;
  await expect.poll(() => (ownerOk(core, { op: 'acp_agents' }).acp as { name: string; models?: unknown[] }[]).find((r) => r.name === 'acme')?.models?.length ?? 0).toBeGreaterThan(0);
  core.cli('session', 'close', before);
  // An ACP agent left to its own permission starts in a mode not known here: set, Claude's start can keep it.
  ownerOk(core, { op: 'agent_permission_set', agent: 'acp', acp_agent: 'acme', choice: 'ask' });
  const ops = watch(app);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'acme');
  await popover(app).getByRole('menuitemradio', { name: 'Smart' }).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => running(core).map((x) => [x.kind, x.acp_agent, x.model])).toEqual([['acp', 'acme', 'smart']]);

  await openTab(app, 'Claude');
  await popover(app).getByRole('menuitemradio', { name: /^Sonnet/ }).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => running(core).map((x) => [x.kind, x.model])).toEqual([['claude', 'sonnet']]);
  // Claude starts in the Ask the ACP session ran in, not in its own Full access.
  expect((ops('start').at(-1)!.session as { args: string[] }).args).toEqual(['--permission-mode', 'manual']);
});

test('fresh Codex session: its own model changes by a new start, as it has no conversation to resume', async ({ app, core }) => {
  fakeAgents(core);
  const ops = watch(app);
  await openWindow(app);
  const s = await start(app, core, 'codex');
  await expect.poll(() => core.read(s.id)).toContain('READY');

  await chip(app).click();
  await rows(app).nth(2).click();
  await app.keyboard.press('Escape');

  await expect.poll(() => running(core).map((x) => x.id)).not.toContain(s.id);
  expect(running(core).map((x) => [x.kind, !!x.model])).toEqual([['codex', true]]);
  expect(ops('switch_model')).toHaveLength(0);
});

test('fresh session: Enter with a pick waiting switches the agent and sends nothing to the old one', async ({ app, core }) => {
  fakeAgents(core);
  const ops = watch(app);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await app.locator('#composer').fill('for codex');
  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.locator('#composer').press('Enter');

  await expect.poll(() => running(core).map((x) => x.kind)).toEqual(['codex']);
  await expect(app.locator('#composer')).toHaveValue('for codex');
  expect([...ops('send'), ...ops('agent_prompt')]).toHaveLength(0);
});

for (const how of ['another agent', 'Restart'])
  test(`fresh session: after ${how}, Undo of a deleted waiting message brings its line back in the session that replaced it`, async ({ app, core }) => {
    fakeAgents(core);
    await openWindow(app);
    const s = await start(app, core, 'claude');
    await expect.poll(() => core.read(s.id)).toContain('❯');
    await app.evaluate((id) => {
      const key = 'nunchiro.composer.queue.v1';
      localStorage.setItem(key, JSON.stringify({ [id]: { rows: [{ id: 'r1', text: 'deleted words' }], paused: true } }));
      window.dispatchEvent(new StorageEvent('storage', { key }));
    }, s.id);
    await app.locator('.composer .qrow').getByRole('button', { name: '1 Delete' }).click();
    const undo = app.locator('.undoline').getByRole('button');
    await expect(undo).toBeVisible();
    await undo.hover(); // the offer stays while the pointer is on it
    if (how === 'Restart') {
      // The agent ends by itself, before its first turn: a session closed by a command would lose its tab.
      process.kill((core.cli('snapshot', '--json').sessions as { id: string; pid: number }[]).find((x) => x.id === s.id)!.pid, 'SIGKILL');
      await app.locator('.composer .whyline').getByRole('button').click();
    } else {
      await openTab(app, 'Codex');
      await rows(app).nth(1).click();
      await app.keyboard.press('Escape');
    }
    await expect(app.locator('#composer')).not.toHaveAttribute('data-draft-for', s.id);
    await undo.click();
    await expect(app.locator('.composer .qrow .qt')).toHaveText(['deleted words']);
    await expect(app.locator('.composer .qrow .qkept')).toHaveText('Not sent');
    await expect(app.locator('#composer')).toHaveValue('');
    expect((running(core)[0] as Row & { resumed_from?: string[] }).resumed_from ?? []).toEqual([]); // only the window knows where it went
  });

/** Holds the reply to the window's next `start` after `arm` until `release`, so a test can act while the new agent starts. */
async function holdStart(app: Page) {
  let armed = false;
  let id: number | undefined;
  let reply: (() => void) | undefined;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (armed && msg?.request?.op === 'start') id = msg.id;
      server.send(m);
    });
    server.onMessage((m) => {
      if (id !== undefined && typeof m === 'string' && JSON.parse(m).id === id) reply = () => ws.send(m);
      else ws.send(m);
    });
  });
  return { arm: () => void (armed = true), held: () => !!reply, release: () => reply!() };
}

test('fresh session: Send on a line that came back, while the other agent starts, keeps the line, and it moves along', async ({ app, core }) => {
  fakeAgents(core);
  const ops = watch(app);
  const gate = await holdStart(app);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');
  const list = (rows: object[], paused?: boolean) =>
    app.evaluate(([id, q]) => {
      const key = 'nunchiro.composer.queue.v1';
      localStorage.setItem(key, JSON.stringify({ [id]: JSON.parse(q) }));
      window.dispatchEvent(new StorageEvent('storage', { key }));
    }, [s.id, JSON.stringify({ rows, paused })] as const);
  await list([{ id: 'r1', text: 'came back' }], true);
  const line = app.locator('.composer .qrow');
  await line.getByRole('button', { name: '1 Delete' }).click();
  await app.locator('.undoline').getByRole('button').click();
  await expect(line.locator('.qkept')).toHaveText('Not sent');
  gate.arm();
  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');
  await expect.poll(gate.held).toBe(true);
  await line.getByRole('button', { name: '1 Send' }).click();
  await app.waitForTimeout(300);
  await expect(line.locator('.qt')).toHaveText(['came back']);
  // A row that goes by itself is not lost then either.
  const kept = { id: 'r1', text: 'came back', kept: true };
  await list([kept, { id: 'r2', text: 'goes by itself' }]);
  await app.waitForTimeout(300);
  await expect(line.locator('.qt')).toHaveText(['came back', 'goes by itself']);
  await list([kept]);
  gate.release();

  await expect.poll(() => running(core).map((x) => x.kind)).toEqual(['codex']);
  await expect(app.locator('#composer')).not.toHaveAttribute('data-draft-for', s.id);
  await expect(line.locator('.qt')).toHaveText(['came back']);
  await expect(line.locator('.qkept')).toHaveText('Not sent');
  expect([...ops('send_text'), ...ops('agent_prompt'), ...ops('steer_now')]).toHaveLength(0);
});

test('fresh session: Enter while the other agent starts sends nothing, and the words move with the draft', async ({ app, core }) => {
  fakeAgents(core);
  const ops = watch(app);
  const gate = await holdStart(app);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  gate.arm();
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await app.locator('#composer').fill('for codex');
  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');
  await expect.poll(gate.held).toBe(true);
  await app.locator('#composer').press('Enter');
  await expect(app.locator('#composer')).toHaveValue('for codex');
  gate.release();

  await expect.poll(() => running(core).map((x) => x.kind)).toEqual(['codex']);
  await expect(app.locator('#composer')).toHaveValue('for codex');
  expect(ops('send_text')).toHaveLength(0);
});

test('fresh session: a turn that starts another way while the new agent starts keeps the old session', async ({ app, core }) => {
  fakeAgents(core);
  const gate = await holdStart(app);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  gate.arm();
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');
  await expect.poll(gate.held).toBe(true);
  core.hook(s.id, 'UserPromptSubmit', { prompt: 'typed in the terminal' });
  gate.release();

  await expect(app.locator('.pk-msg')).toContainText('Not switched: this chat already has a message.');
  await expect.poll(() => running(core).map((x) => x.id)).toEqual([s.id]);
});

test('a session with a message keeps the hand-off in the other agent tab', async ({ app, core }) => {
  fakeAgents(core);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  core.said(s); // no finished-turn count: the transcript alone says a message was sent
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'Codex');
  await expect(popover(app).locator('[data-item="handoff-codex"]')).toBeVisible();
  await expect(popover(app)).toContainText('hands this chat over');
});

// R1 review 1: a pick never starts the new session looser than this one, nor looser than the agent's own setting.
test('fresh session: a Claude session in Plan stays in Plan on a model of its own', async ({ app, core }) => {
  fakeAgents(core);
  const s = claudeIn(core, 'plan');
  const ops = watch(app);
  await openWindow(app);
  await seed(app, { claude: [{ id: 'claude-x-preview', name: 'Mine' }] });
  await expect.poll(() => running(core)[0]?.permission_mode).toBe('plan');

  await chip(app).click();
  await popover(app).locator('[data-item="more"]').click();
  await app.locator('[data-menu="more"]').getByRole('menuitemradio', { name: 'Mine' }).click();

  await expect.poll(() => running(core).map((x) => [x.kind, x.model])).toEqual([['claude', 'claude-x-preview']]);
  expect(running(core)[0].id).not.toBe(s.id);
  expect((ops('start')[0].session as { args: string[] }).args).toEqual(['--permission-mode', 'plan']);
});

test('fresh session: Claude in Manual switches cleanly to Codex with typed permission_mode when Codex defaults looser', async ({ app, core }) => {
  fakeAgents(core);
  const s = claudeIn(core, 'manual');
  const ops = watch(app);
  await openWindow(app);
  await expect.poll(() => running(core)[0]?.permission_mode).toBe('manual');

  // Codex defaults to Full access (looser than manual), so the switch passes typed permission_mode instead of raw args.
  await openTab(app, 'Codex');
  await expect(popover(app).locator('[data-item="handoff-codex"]')).toHaveCount(0);
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => running(core).map((x) => [x.kind, x.permission_mode])).toEqual([['codex', 'ask']]);
  expect(running(core)[0].id).not.toBe(s.id);
  const started = ops('start').at(-1)!.session as { args?: string[]; permission_mode?: string };
  expect(started.args ?? []).toEqual([]);
  expect(started.permission_mode).toBe('manual');
  await expect(app.locator('[data-handoff-chip]')).toHaveCount(0);
});

test('fresh session: Claude in Plan switches cleanly to Codex with typed plan permission_mode', async ({ app, core }) => {
  fakeAgents(core);
  ownerOk(core, { op: 'agent_permission_set', agent: 'codex', choice: 'ask' });
  const s = claudeIn(core, 'plan');
  const ops = watch(app);
  await openWindow(app);
  await expect.poll(() => running(core)[0]?.permission_mode).toBe('plan');

  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => running(core).map((x) => [x.kind, x.permission_mode])).toEqual([['codex', 'plan']]);
  expect(running(core)[0].id).not.toBe(s.id);
  const started = ops('start').at(-1)!.session as { args?: string[]; permission_mode?: string };
  expect(started.args ?? []).toEqual([]);
  expect(started.permission_mode).toBe('plan');
  await expect(app.locator('[data-handoff-chip]')).toHaveCount(0);
});

test('fresh session: a target that cannot preserve the mode ceiling shows a wrapped inline error without a 0-message handoff', async ({ app, core }) => {
  fakeAgents(core);
  approved(core);
  // Seed acme models so its tab lists choices, then set its stored choice looser than manual.
  const seedAcp = ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['acme'], model: null, effort: null, resume: null } }).session.id as string;
  await expect.poll(() => (ownerOk(core, { op: 'acp_agents' }).acp as { name: string; models?: unknown[] }[]).find((r) => r.name === 'acme')?.models?.length ?? 0).toBeGreaterThan(0);
  core.cli('session', 'close', seedAcp);
  ownerOk(core, { op: 'agent_permission_set', agent: 'acp', acp_agent: 'acme', choice: 'auto' });

  const s = claudeIn(core, 'manual');
  const ops = watch(app);
  await openWindow(app);
  await expect.poll(() => running(core)[0]?.permission_mode).toBe('manual');

  await openTab(app, 'acme');
  await popover(app).getByRole('menuitemradio', { name: 'Smart' }).click();
  await app.keyboard.press('Escape');

  const msg = app.locator('.pk-msg[data-error]');
  await expect(msg).toBeVisible();
  await expect(msg).toContainText("acme can't start in this chat's permission mode or a stricter one, so nothing changed.");
  await expect(app.locator('[data-handoff-chip]')).toHaveCount(0);
  expect(running(core).map((x) => x.id)).toEqual([s.id]);
  expect(ops('start')).toHaveLength(0);

  // Wrapped cleanly inside viewport bounds without ellipsis truncation or horizontal page overflow.
  const layout = await msg.evaluate((el) => {
    const style = getComputedStyle(el);
    const rect = el.getBoundingClientRect();
    return {
      whiteSpace: style.whiteSpace,
      right: rect.right,
      left: rect.left,
      innerWidth: window.innerWidth,
      docOverflow: document.documentElement.scrollWidth - window.innerWidth,
      textTruncated: el.scrollWidth > el.clientWidth + 1,
    };
  });
  expect(layout.whiteSpace).toBe('normal');
  expect(layout.left).toBeGreaterThanOrEqual(0);
  expect(layout.right).toBeLessThanOrEqual(layout.innerWidth + 1);
  expect(layout.docOverflow).toBeLessThanOrEqual(1);
  expect(layout.textTruncated).toBe(false);
});

// R1 review 2: a message typed in the terminal while the popover is open leaves no send row; the transcript has it.
test('fresh session: a message that reaches the transcript while the popover is open keeps the session and hands over', async ({ app, core }) => {
  fakeAgents(core);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'Codex');
  await expect(popover(app).locator('[data-item="handoff-codex"]')).toHaveCount(0); // read as empty on opening
  core.said(s);
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as { id: string; attention?: { working?: boolean } }[]).find((x) => x.id === s.id)?.attention?.working).toBe(true);
  // The window has the news too, not only the core: the pick then meets a session no longer fresh in an open popover.
  await expect(app.locator(`.tab[data-tab="${s.id}"] .sdot`)).toHaveAttribute('data-s', 'working');
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');

  await expect(app.locator('[data-handoff-chip]')).toBeVisible();
  await expect(app.locator('.pk-msg')).toContainText('Not switched: this chat already has a message.');
  await expect.poll(() => running(core).map((x) => x.id)).toEqual([s.id]);
});

// R1 review 3: the attached image is on the new session in the same commit that moves the composer to it.
test('fresh session: the attached image is there the moment the composer moves to the new session', async ({ app, core }) => {
  fakeAgents(core);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await app.locator('.composer input[type=file]').setInputFiles({ name: 'p.png', mimeType: 'image/png', buffer: PNG });
  await expect(app.locator('.composer .ichip')).toHaveCount(1);
  const chips = app.evaluate(
    (old) =>
      new Promise<number>((ok) => {
        const moved = () => [...document.querySelectorAll('[data-chip-session]')].some((b) => b.getAttribute('data-chip-session') !== old);
        new MutationObserver((_, ob) => moved() && (ob.disconnect(), ok(document.querySelectorAll('.composer .ichip').length))).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-chip-session'] });
      }),
    s.id,
  );

  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');
  expect(await chips).toBe(1);
  await expect.poll(() => running(core).map((x) => x.kind)).toEqual(['codex']);
});

// R2 review: the moved image's stored copy leaves the old session only once the new session's copy is written.
// WebKit refuses Blobs in IndexedDB on an ephemeral context; the app's webview keeps a persistent one (draft-stash.spec.ts).
const persisted = test.extend({
  context: async ({ context, browserName, playwright, baseURL, viewport }, use, info) => {
    if (browserName !== 'webkit') return use(context);
    const persistent = await playwright.webkit.launchPersistentContext(info.outputPath('webkit-profile'), { baseURL, viewport });
    await use(persistent);
    await persistent.close();
  },
});
persisted('fresh session: a moved image whose new copy fails to store keeps the old copy', async ({ app, core }) => {
  fakeAgents(core);
  await app.addInitScript(() => {
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (this: IDBObjectStore, ...a: Parameters<typeof put>) {
      if ((window as { failPut?: boolean }).failPut) throw new DOMException('disk full', 'QuotaExceededError');
      return put.apply(this, a);
    };
  });
  const keys = () =>
    app.evaluate(
      () =>
        new Promise<string[]>((ok) => {
          const r = indexedDB.open('nunchiro-composer-blobs');
          r.onsuccess = () => {
            const q = r.result.transaction('blobs', 'readonly').objectStore('blobs').getAllKeys();
            q.onsuccess = () => (r.result.close(), ok(q.result.map(String)));
          };
        }),
    );
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await app.locator('.composer input[type=file]').setInputFiles({ name: 'p.png', mimeType: 'image/png', buffer: PNG });
  await expect.poll(keys).toEqual([expect.stringMatching(`^chip:${s.id}:`)]);
  await app.evaluate(() => ((window as { failPut?: boolean }).failPut = true));

  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => running(core).map((x) => x.kind)).toEqual(['codex']);
  await expect(app.locator('.composer .ichip')).toHaveCount(1);
  await app.waitForTimeout(500); // the store's remove, when it wrongly runs first, lands well within this
  expect(await keys()).toEqual([expect.stringMatching(`^chip:${s.id}:`)]);
});

// R1 review 4: the level column follows the agent tab being browsed, not the session's own agent.
test('fresh session: browsing another agent shows no levels or switches of this one until a model is picked', async ({ app, core }) => {
  fakeAgents(core);
  await openWindow(app);
  const s = await start(app, core, 'claude');
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await chip(app).click();
  await expect(popover(app).locator('[data-toggle="ultracode"]')).toHaveCount(1);

  await openTab(app, 'Codex');
  await expect(popover(app).locator('[data-toggle]')).toHaveCount(0);
  await expect(popover(app).locator('[data-menu="effort"]')).toHaveCount(0);
  await expect(popover(app).locator('.pk-eff')).toContainText('Pick a model to see its levels.');

  await rows(app).nth(1).click();
  await expect(popover(app).locator('[data-menu="effort"]').getByRole('menuitemradio', { name: 'High', exact: true })).toBeVisible();
  await expect(popover(app).locator('[data-toggle]')).toHaveCount(0);
});

// R2 review: keepMode alone, for the cases a real core does not reach on demand.
const sess = (kind: string, canonical_mode: string, permission_mode?: string) => ({ kind, canonical_mode, permission_mode }) as unknown as Session;
const perms = (p: Partial<AgentPermissions>) => ({ claude: 'full-access', codex: 'full-access', ...p }) as AgentPermissions;

test('keepMode: Codex left to its own setting with Full access locked hands over, as the core would start it in Auto', () => {
  const own = perms({ codex: 'own', allow_full_access: false });
  expect(keepMode(sess('codex', 'manual', 'own'), 'codex', own)).toBeNull();
  expect(keepMode(sess('codex', 'full-access', 'own'), 'codex', own)).toBeNull();
  // Unlocked, the core passes no flag: the same own setting starts the same way.
  expect(keepMode(sess('codex', 'manual', 'own'), 'codex', perms({ codex: 'own', allow_full_access: true }))).toEqual({});
});

test("keepMode: Claude left to its own setting switches only from Plan, as its own may be stricter than the mode passed", () => {
  const own = perms({ claude: 'own' });
  expect(keepMode(sess('claude', 'plan'), 'claude', own)).toEqual({ args: ['--permission-mode', 'plan'] });
  for (const m of ['manual', 'accept-edits', 'auto', 'full-access']) expect(keepMode(sess('claude', m), 'claude', own)).toBeNull();
});

test('keepMode: an unmigrated Claude default and the stored choice cap at the stricter of the two', () => {
  expect(keepMode(sess('claude', 'full-access'), 'claude', perms({ claude: 'ask' }), 'auto')).toEqual({ args: ['--permission-mode', 'manual'] });
  expect(keepMode(sess('claude', 'auto'), 'claude', perms({ claude: 'auto' }), 'plan')).toEqual({ args: ['--permission-mode', 'plan'] });
});

test('keepMode: a Claude mode not known here hands over rather than start with no mode', () => {
  expect(keepMode(sess('claude', 'dontAsk'), 'claude', perms({}))).toBeNull();
});

test('keepMode: Codex clamps full-access to auto when Allow Full access is locked, and maps stricter modes to typed permission_mode', () => {
  const locked = perms({ codex: 'full-access', allow_full_access: false });
  // Locked full-access steps down to typed auto, so explicit stored full-access never fails closed on locked start.
  expect(keepMode(sess('claude', 'auto'), 'codex', locked)).toEqual({ permission_mode: 'auto' });
  expect(keepMode(sess('claude', 'full-access'), 'codex', locked)).toEqual({ permission_mode: 'auto' });
  // Stricter Claude modes pass typed permission_mode (never raw CLI args) so hooks, ran_mode, and handoff ceiling stay intact.
  expect(keepMode(sess('claude', 'manual'), 'codex', locked)).toEqual({ permission_mode: 'manual' });
  expect(keepMode(sess('claude', 'accept-edits'), 'codex', locked)).toEqual({ permission_mode: 'manual' });
  expect(keepMode(sess('claude', 'plan'), 'codex', locked)).toEqual({ permission_mode: 'plan' });
  // Unlocked full-access Codex switching from Claude auto passes typed auto so it never widens to full-access.
  expect(keepMode(sess('claude', 'auto'), 'codex', perms({ codex: 'full-access', allow_full_access: true }))).toEqual({
    permission_mode: 'auto',
  });
  // Stored Ask already matches Claude manual without extra permission_mode.
  expect(keepMode(sess('claude', 'manual'), 'codex', perms({ codex: 'ask' }))).toEqual({});
  // Unknown canonical mode still fails closed.
  expect(keepMode(sess('claude', 'dontAsk'), 'codex', locked)).toBeNull();
});
