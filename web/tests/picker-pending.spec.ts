// Part D (mid-turn model/effort switch): picker stays usable while working, shows next-turn guidance and dimmed
// at-rest-only toggles, composes model + effort picks, overwrites on a later pick, cancels via ×, disables × while
// applying, keeps a failure until × or next pick, and follows a delayed Codex restart with draft and local queue intact.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import type { PendingSwitch, Session } from '../src/types';
import { agentsToml, fakeAcp, owner, ownerOk, tomlEntry } from './acp-fakes';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

const HOOK = `const net = require('net'), fs = require('fs'), path = require('path'); const [h, id, event] = process.argv.slice(1);
const s = net.connect(path.join(h, 'core.sock')); let b = '';
s.on('connect', () => s.write(JSON.stringify({ token: fs.readFileSync(path.join(h, 'core.token'), 'utf8').trim(), request: { op: 'hook', id, event, payload: {} } }) + '\\n'));
s.on('data', (d) => { b += d; if (b.includes('\\n')) { process.stdout.write(b); s.destroy(); } });`;

function hook(core: Core, id: string, event: 'UserPromptSubmit' | 'Stop') {
  const reply = JSON.parse(execFileSync(process.execPath, ['-e', HOOK, core.home, id, event], { encoding: 'utf8', timeout: 10_000 }));
  if (!reply.Ok) throw new Error(`hook refused: ${JSON.stringify(reply)}`);
}

function fakeAgents(core: Core) {
  const src = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode');
  for (const name of ['claude', 'codex']) fs.writeFileSync(path.join(core.home, 'bin', name), fs.readFileSync(src), { mode: 0o700 });
}

const chip = (app: Page) => app.locator('[data-picker="model"]');
/** Picks wait for the popover to close; this closes it and sends them. */
const done = (app: Page) => app.keyboard.press('Escape');
const menu = (app: Page, which: 'model' | 'effort') => app.locator(`[data-menu="${which}"]`);
const pend = (app: Page) => app.locator('.pk-pend');
const box = (app: Page) => app.locator('.composer textarea');
const qrows = (app: Page) => app.locator('.composer .qrow');

type Snap = Session & { pending_switch?: PendingSwitch | null };
type Frame = { event?: string; sessions?: Snap[]; id?: number; request?: { op: string; [k: string]: unknown } };

async function wire(app: Page) {
  const replays = new Map<object, () => void>();
  const w = {
    sent: [] as { op: string; [k: string]: unknown }[],
    edit: null as ((sessions: Snap[]) => Snap[]) | null,
    again: () => replays.forEach((go) => go()),
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = (typeof m === 'string' ? JSON.parse(m) : null) as Frame | null;
      if (msg?.request) w.sent.push(msg.request);
      server.send(m);
    });
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const f = JSON.parse(m) as Frame;
      if (f.event !== 'snapshot') return ws.send(m);
      const send = () => {
        const copy = JSON.parse(m) as Frame;
        if (w.edit && copy.sessions) copy.sessions = w.edit(copy.sessions);
        ws.send(JSON.stringify(copy));
      };
      replays.set(ws, send);
      send();
    });
    ws.onClose(() => replays.delete(ws));
  });
  return w;
}

test('picker_pending_chip_compose_overwrite_cancel_applying_and_failed', async ({ app, core }) => {
  fakeAgents(core);
  const w = await wire(app);
  const proj = core.project('pick');
  const s = core.cli('session', 'start', '--kind', 'claude', '--project', proj, '--model', 'opus', '--effort', 'medium').session as Session;
  await openWindow(app);
  await app.locator(`.tab[data-tab="${s.id}"]`).click();
  hook(core, s.id, 'UserPromptSubmit');
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });

  // Model menu opens while working, shows next-turn line, dims Fast mode.
  await chip(app).click();
  await expect(menu(app, 'model')).toBeVisible();
  await expect(menu(app, 'model').locator('.pk-help').first()).toHaveText('Applies when this turn ends.');
  await expect(menu(app, 'effort').locator('[data-toggle="fast"]')).toHaveAttribute('aria-disabled', 'true');

  // Pick Sonnet -> pending chip shows Opus -> Sonnet · next turn.
  await menu(app, 'model').getByRole('menuitemradio', { name: /Sonnet/ }).click();
  await done(app);
  await expect(pend(app)).toBeVisible();
  await expect(pend(app)).toHaveAttribute('data-pending-switch', 'queued');
  await expect(pend(app).locator('.pk-pend-t')).toContainText('→');
  await expect(pend(app).locator('.pk-pend-t')).toContainText('Sonnet');
  await expect(pend(app).locator('.pk-pend-t')).toContainText('next turn');

  // Effort menu while busy dims Ultracode and composes with the pending model (Sonnet + high).
  await chip(app).click();
  await expect(menu(app, 'effort').locator('.pk-help').first()).toHaveText('Applies when this turn ends.');
  await expect(menu(app, 'effort').locator('[data-toggle="ultracode"]')).toHaveAttribute('aria-disabled', 'true');
  await menu(app, 'effort').getByRole('menuitemradio', { name: 'High', exact: true }).click();
  await done(app);
  await expect.poll(() => w.sent.filter((r) => r.op === 'switch_model').length).toBeGreaterThanOrEqual(2);
  const composed = w.sent.filter((r) => r.op === 'switch_model').at(-1);
  expect(composed?.model).toBe('sonnet');
  expect(composed?.effort).toBe('high');

  // Overwrite: picking Haiku replaces Sonnet (last pick wins).
  await chip(app).click();
  await menu(app, 'model').getByRole('menuitemradio', { name: /Haiku/ }).click();
  await done(app);
  await expect(pend(app).locator('.pk-pend-t')).toContainText('Haiku');

  // × cancels by sending the running pair (opus, medium) and clears the chip.
  const cancelBtn = pend(app).locator('.pk-x');
  await expect(cancelBtn).toHaveAttribute('aria-label', /^Keep /);
  await cancelBtn.click();
  await expect(pend(app)).toHaveCount(0);
  const canceled = w.sent.filter((r) => r.op === 'switch_model').at(-1);
  expect(canceled?.model).toBe('opus');
  expect(canceled?.effort).toBe('medium');

  // Applying state shows "Switching to …" and disables ×.
  w.edit = (list) =>
    list.map((x) => (x.id === s.id ? { ...x, pending_switch: { model: 'sonnet', effort: 'medium', state: 'applying', at: 1 } } : x));
  w.again();
  await expect(pend(app)).toHaveAttribute('data-pending-switch', 'applying');
  await expect(pend(app).locator('.pk-pend-t')).toContainText('Switching to');
  await expect(pend(app).locator('.pk-pend-t')).toContainText('Sonnet');
  await expect(pend(app).locator('.pk-x')).toBeDisabled();

  // Failed state stays visible until × or next pick; × sends the running pair to clear it.
  w.edit = (list) =>
    list.map((x) =>
      x.id === s.id
        ? { ...x, pending_switch: { model: 'sonnet', effort: 'medium', state: 'failed', error: 'no answer in 15 s', at: 2 } }
        : x,
    );
  w.again();
  await expect(pend(app)).toHaveAttribute('data-pending-switch', 'failed');
  await expect(pend(app).locator('.pk-pend-t')).toContainText('Not switched: no answer in 15 s. Still on');
  await expect(pend(app).locator('.pk-x')).toBeEnabled();
  w.edit = null;
  const beforeClear = w.sent.filter((r) => r.op === 'switch_model').length;
  await pend(app).locator('.pk-x').click();
  await expect.poll(() => w.sent.filter((r) => r.op === 'switch_model').length).toBeGreaterThan(beforeClear);
  const cleared = w.sent.filter((r) => r.op === 'switch_model').at(-1);
  expect(cleared?.model).toBe('opus');
  expect(cleared?.effort).toBe('medium');
  w.again();
  await expect(pend(app)).toHaveCount(0);
});

test('picker_pending_codex_menu_copy_and_delayed_tab_follow_keeps_draft_and_queue', async ({ app, core }) => {
  fakeAgents(core);
  const w = await wire(app);
  const proj = core.project('codex-follow');
  const old = core.cli('session', 'start', '--kind', 'codex', '--project', proj).session as Session;
  await openWindow(app);
  await app.locator(`.tab[data-tab="${old.id}"]`).click();
  hook(core, old.id, 'UserPromptSubmit');
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });

  // Codex busy menu shows the Codex-specific restart copy.
  await chip(app).click();
  await expect(menu(app, 'model').locator('.pk-help').first()).toHaveText(
    'Applies when this turn ends. Codex restarts in the same conversation.',
  );
  await app.keyboard.press('Escape');

  // Queue a local row and type a draft while the old Codex session has a pending switch.
  await box(app).fill('queued for new codex');
  await box(app).press('Enter');
  await expect(qrows(app)).toHaveCount(1);
  await box(app).fill('half typed draft');

  // Mark old session with a pending switch, then simulate the delayed Codex replacement snapshot.
  w.edit = (list) =>
    list.map((x) => (x.id === old.id ? { ...x, pending_switch: { model: 'gpt-5.4', effort: 'high', state: 'applying', at: 1 } } : x));
  w.again();
  await expect(pend(app)).toHaveAttribute('data-pending-switch', 'applying');

  const nextId = 'codex-resumed-id';
  w.edit = (list) =>
    list.flatMap((x) =>
      x.id !== old.id
        ? [x]
        : [
            {
              ...x,
              id: nextId,
              model: 'gpt-5.4',
              effort: 'high',
              resumed_from: [old.id],
              pending_switch: null,
              attention: { ...x.attention, working: true },
            },
          ],
    );
  w.again();

  // Tab followed old -> nextId; composer kept the draft; local queue moved intact to nextId (not dumped to old draft).
  await expect(app.locator(`.tab[data-tab="${nextId}"]`)).toBeVisible();
  await expect(app.locator(`.tab[data-tab="${old.id}"]`)).toHaveCount(0);
  await expect(box(app)).toHaveValue('half typed draft');
  await expect(qrows(app)).toHaveCount(1);
  await expect(qrows(app).first().locator('.qt')).toHaveText('queued for new codex');
});

test('picker_pending_move_queue_waits_for_starting_and_core_queue_without_stale_gate_wedge', async ({ app, core }) => {
  fakeAgents(core);
  const w = await wire(app);
  const proj = core.project('codex-starting');
  const old = core.cli('session', 'start', '--kind', 'codex', '--project', proj).session as Session;
  await openWindow(app);
  await app.locator(`.tab[data-tab="${old.id}"]`).click();
  hook(core, old.id, 'UserPromptSubmit');
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });

  // Seed a local queue on `old` with a `sent` row (must stay marked sent across moveQueue), an ordinary unsent row,
  // a Turn-1 gate (seq: 0), and a stale busy lock.
  await app.evaluate((oldId) => {
    localStorage.setItem(
      'nunchiro.composer.queue.v1',
      JSON.stringify({
        [oldId]: {
          rows: [
            { id: 'row-sent', text: 'already sent steer', sent: { send: 'old-send', seq: 0, at: Date.now() } },
            { id: 'row-1', text: 'local after core' },
          ],
          gate: { seq: 0 },
          busy: { row: 'row-1', at: Date.now() },
        },
      }),
    );
    window.dispatchEvent(new StorageEvent('storage', { key: 'nunchiro.composer.queue.v1' }));
  }, old.id);
  await expect(qrows(app)).toHaveCount(2);

  w.edit = (list) =>
    list.map((x) => (x.id === old.id ? { ...x, pending_switch: { model: 'gpt-5.4', effort: 'high', state: 'applying', at: 1 } } : x));
  w.again();
  await expect(pend(app)).toHaveAttribute('data-pending-switch', 'applying');

  const nextId = 'codex-resumed-starting';
  let nextState: { starting: boolean; send_queue: { id: string; sender: string; at: number; content: string; status: string }[] } = {
    starting: true,
    send_queue: [{ id: 'core-q1', sender: 'user', at: 1, content: 'core carried row', status: 'queued' }],
  };
  w.edit = (list) =>
    list.flatMap((x) =>
      x.id !== old.id
        ? [x]
        : [
            {
              ...x,
              id: nextId,
              state: 'running' as const,
              agent_ended: false,
              model: 'gpt-5.4',
              effort: 'high',
              resumed_from: [old.id],
              pending_switch: null,
              completion_seq: 0,
              starting: nextState.starting,
              send_queue: nextState.send_queue,
              attention: { ...x.attention, working: false },
            } as Snap,
          ],
    );

  // Phase 1: replacement is starting: true, working: false, completion_seq: 0, with a core-carried send_queue row.
  w.again();
  await expect(app.locator(`.tab[data-tab="${nextId}"]`)).toBeVisible();
  await app.waitForTimeout(250);
  expect(w.sent.filter((r) => r.op === 'send_text' && r.id === nextId)).toHaveLength(0);
  await expect(qrows(app)).toHaveCount(2);

  // Phase 2: starting: false, but core send_queue still holds a queued row -> local queue must NOT overtake it!
  nextState = {
    starting: false,
    send_queue: [{ id: 'core-q1', sender: 'user', at: 1, content: 'core carried row', status: 'queued' }],
  };
  w.again();
  await app.waitForTimeout(250);
  expect(w.sent.filter((r) => r.op === 'send_text' && r.id === nextId)).toHaveLength(0);
  await expect(qrows(app)).toHaveCount(2);

  // Phase 3: starting: false AND core send_queue is empty (still completion_seq: 0) -> unsent row drains promptly
  // without stale gate wedge, while the `sent` row preserves its `sent` marker and is NOT re-sent!
  nextState = { starting: false, send_queue: [] };
  w.again();
  await expect.poll(() => w.sent.filter((r) => r.op === 'send_text' && r.id === nextId).length).toBe(1);
  expect(String(w.sent.find((r) => r.op === 'send_text' && r.id === nextId)?.text)).toContain('local after core');
  const storedAfter = await app.evaluate((id) => {
    const raw = JSON.parse(localStorage.getItem('nunchiro.composer.queue.v1') ?? '{}') as Record<
      string,
      { rows?: { id: string; text: string; sent?: { send: string } }[] }
    >;
    return raw[id]?.rows ?? [];
  }, nextId);
  expect(storedAfter.find((r) => r.id === 'row-sent')?.sent?.send).toBe('old-send');
  expect(w.sent.filter((r) => r.op === 'send_text' && r.id === nextId)).toHaveLength(1);
});

test('picker_pending_acp_model_pick_omits_effort_for_different_model', async ({ app, core }) => {
  const name = 'picker-acp';
  const cmd = fakeAcp(core, name, `${name} 1.0`);
  fs.writeFileSync(agentsToml(core), tomlEntry(name, cmd));
  const hash = ownerOk(core, { op: 'acp_agent_status', name }).view.hash as string;
  ownerOk(core, { op: 'acp_agent_grant', name, hash });
  const id = owner(core, {
    op: 'start',
    session: { kind: 'acp', project: core.project('acp-pick'), args: [name], model: null, effort: null, resume: null },
  }).Ok!.session.id as string;

  await expect.poll(() => (core.cli('snapshot', '--json').sessions as (Session & { model?: string | null })[]).find((s) => s.id === id)?.model).toBe('fast');
  const w = await wire(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${id}"]`).click();

  // Start a held turn so picking a model queues a pending switch while running on model="fast", effort="high".
  const gate = path.join(core.home, 'release-acp-pick');
  ownerOk(core, { op: 'agent_prompt', id, text: `hold-deaf:${gate}` });
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });

  await chip(app).click();
  await expect(menu(app, 'model')).toBeVisible();
  await menu(app, 'model').getByRole('menuitemradio', { name: /Smart/i }).click();
  await done(app);

  // Picking a different ACP model must NOT carry over the running model's effort ("high"): sends effort: null!
  await expect.poll(() => w.sent.filter((r) => r.op === 'switch_model').length).toBeGreaterThanOrEqual(1);
  const req = w.sent.filter((r) => r.op === 'switch_model').at(-1);
  expect(req?.model).toBe('smart');
  expect(req?.effort ?? null).toBeNull();
  await expect(pend(app)).toHaveAttribute('data-pending-switch', 'queued');
  await expect(pend(app).locator('.pk-pend-t')).toContainText('Smart');
  await expect(pend(app).locator('.pk-pend-t')).not.toContainText('Default');

  // Release the turn -> model switches cleanly to smart with no Failed chip!
  fs.writeFileSync(gate, 'go');
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as (Session & { model?: string | null })[]).find((s) => s.id === id)?.model).toBe('smart');
  await expect(pend(app)).toHaveCount(0);
});
