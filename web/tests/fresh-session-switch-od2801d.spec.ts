// OD28-01d: a session with no user message yet switches agent and model from the composer's picker, with no hand-off.
// Real core, fake agents (crates/nunchiro/tests/fixtures and the fake ACP agent).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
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
type Row = { id: string; kind: string; state: string; model?: string; acp_agent?: string; cwd: string };
const running = (core: Core) => (core.cli('snapshot', '--json').sessions as Row[]).filter((s) => s.state === 'running');
const start = (core: Core, kind: string) => core.cli('session', 'start', '--kind', kind, '--project', core.project('demo')).session as { id: string; agent_session_id: string; cwd: string };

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
  const s = start(core, 'claude');
  const ops = watch(app);
  await openWindow(app);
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
  const s = start(core, 'claude');
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'acme');
  await popover(app).getByRole('menuitemradio', { name: 'Smart' }).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => running(core).map((x) => [x.kind, x.acp_agent, x.model])).toEqual([['acp', 'acme', 'smart']]);

  await openTab(app, 'Claude');
  await popover(app).getByRole('menuitemradio', { name: /^Sonnet/ }).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => running(core).map((x) => [x.kind, x.model])).toEqual([['claude', 'sonnet']]);
});

test('fresh Codex session: its own model changes by a new start, as it has no conversation to resume', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'codex');
  const ops = watch(app);
  await openWindow(app);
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
  const s = start(core, 'claude');
  const ops = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await app.locator('#composer').fill('for codex');
  await openTab(app, 'Codex');
  await rows(app).nth(1).click();
  await app.locator('#composer').press('Enter');

  await expect.poll(() => running(core).map((x) => x.kind)).toEqual(['codex']);
  await expect(app.locator('#composer')).toHaveValue('for codex');
  expect([...ops('send'), ...ops('agent_prompt')]).toHaveLength(0);
});

/** Holds the reply to the window's `start` until `release`, so a test can act while the new agent starts. */
async function holdStart(app: Page) {
  let id: number | undefined;
  let reply: (() => void) | undefined;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'start') id = msg.id;
      server.send(m);
    });
    server.onMessage((m) => {
      if (id !== undefined && typeof m === 'string' && JSON.parse(m).id === id) reply = () => ws.send(m);
      else ws.send(m);
    });
  });
  return { held: () => !!reply, release: () => reply!() };
}

test('fresh session: Enter while the other agent starts sends nothing, and the words move with the draft', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude');
  const ops = watch(app);
  const gate = await holdStart(app);
  await openWindow(app);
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
  const s = start(core, 'claude');
  const gate = await holdStart(app);
  await openWindow(app);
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
  const s = start(core, 'claude');
  core.said(s); // no finished-turn count: the transcript alone says a message was sent
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'Codex');
  await expect(popover(app).locator('[data-item="handoff-codex"]')).toBeVisible();
  await expect(popover(app)).toContainText('hands this chat over');
});
