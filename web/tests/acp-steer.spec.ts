// Part C (ACP steer): Send now on an ACP session queues a core row, asks the agent to stop, shows the held row with
// stopping / stop_slow reasons, disables other rows' Send now while stopping, lets Cancel and Stop return the words
// without sending them, survives reload, supports Ctrl+Enter with text, and sends once across two windows.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import type { Session } from '../src/types';
import { agentsToml, fakeAcp, owner, ownerOk, tomlEntry } from './acp-fakes';
import { type Core, expect, openWindow, test } from './fixtures';

const box = (app: Page) => app.locator('.composer textarea');
const qrows = (app: Page) => app.locator('.composer .qrow');
const held = (app: Page) => app.locator('.composer .queued.held');

function startAcp(core: Core, name = 'steerer') {
  const cmd = fakeAcp(core, name, `${name} 1.0`);
  fs.writeFileSync(agentsToml(core), tomlEntry(name, cmd));
  const hash = ownerOk(core, { op: 'acp_agent_status', name }).view.hash as string;
  ownerOk(core, { op: 'acp_agent_grant', name, hash });
  const id = owner(core, {
    op: 'start',
    session: { kind: 'acp', project: core.project('demo'), args: [name], model: null, effort: null, resume: null },
  }).Ok!.session.id as string;
  return { id, log: path.join(core.home, `${name}.log`) };
}

function logEntries(log: string): { method?: string; params?: { prompt?: { text?: string }[] } }[] {
  if (!fs.existsSync(log)) return [];
  return fs
    .readFileSync(log, 'utf8')
    .split('\n')
    .flatMap((line) => {
      try {
        return [JSON.parse(line) as { method?: string; params?: { prompt?: { text?: string }[] } }];
      } catch {
        return [];
      }
    });
}

const prompts = (log: string) =>
  logEntries(log)
    .filter((m) => m.method === 'session/prompt')
    .map((m) => m.params?.prompt?.[0]?.text ?? '');

const cancels = (log: string) => logEntries(log).filter((m) => m.method === 'session/cancel').length;

async function startHeldTurn(core: Core, app: Page, id: string, gate: string) {
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state).toBe('running');
  await openWindow(app);
  await app.locator(`.tab[data-tab="${id}"]`).click();
  ownerOk(core, { op: 'agent_prompt', id, text: `hold-deaf:${gate}` });
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });
}

test('acp_steer_held_list_both_texts_disables_other_send_now_and_survives_reload', async ({ app, core }) => {
  const { id, log } = startAcp(core, 'steerer-a');
  const gate = path.join(core.home, 'release-a');

  // Optional snapshot rewrite lets us verify the stop_slow copy deterministically without sleeping 10 s.
  let forceSlow = false;
  let replay = () => {};
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const sendFrame = () => {
        const f = JSON.parse(m) as { event?: string; sessions?: (Session & { send_waits?: Record<string, string> })[] };
        if (f.event === 'snapshot' && forceSlow) {
          for (const s of f.sessions ?? []) {
            if (s.id === id && s.send_waits) {
              for (const k of Object.keys(s.send_waits)) if (s.send_waits[k] === 'stopping') s.send_waits[k] = 'stop_slow';
            }
          }
        }
        ws.send(JSON.stringify(f));
      };
      replay = sendFrame;
      sendFrame();
    });
  });

  await startHeldTurn(core, app, id, gate);

  // Queue two local rows while the ACP turn is running.
  await box(app).fill('first steer');
  await box(app).press('Enter');
  await box(app).fill('second row');
  await box(app).press('Enter');
  await expect(qrows(app)).toHaveCount(2);

  // ACP tooltip says the agent is asked to stop its turn, then the message goes in.
  const firstSend = qrows(app).nth(0).getByRole('button', { name: '1 Send now', exact: true });
  await expect(firstSend).toHaveAttribute('title', 'Send now. The agent is asked to stop its turn, then this message goes in.');
  await firstSend.click();

  // First row moves out of local queue into core-owned held list with stopping reason.
  await expect(qrows(app)).toHaveCount(1);
  await expect(held(app)).toBeVisible();
  await expect(held(app).locator('b')).toHaveText('Stopping the turn. This goes in next.');
  await expect(held(app).locator('.queued-text')).toHaveText('first steer');

  // While stopping, Send now on remaining local rows is disabled, while Remove stays enabled.
  const secondSend = qrows(app).nth(0).getByRole('button', { name: '1 Send now', exact: true });
  await expect(secondSend).toBeDisabled();
  const secondRemove = qrows(app).nth(0).getByRole('button', { name: '1 Discard', exact: true });
  await expect(secondRemove).toBeEnabled();

  // stop_slow text shows when core marks the steer slow.
  forceSlow = true;
  replay();
  await expect(held(app).locator('b')).toHaveText('The agent has not stopped yet. Your message is kept and goes in when it does.');
  forceSlow = false;

  // Reload keeps the core-owned held row visible.
  await app.reload();
  await app.locator(`.tab[data-tab="${id}"]`).click();
  await expect(held(app).locator('.queued-text')).toHaveText('first steer');
  await expect(held(app).locator('b')).toHaveText('Stopping the turn. This goes in next.');

  // Release the agent: first steer is delivered exactly once after cancel.
  fs.writeFileSync(gate, 'go');
  await expect.poll(() => prompts(log)).toContain('first steer');
  expect(prompts(log).filter((p) => p === 'first steer')).toHaveLength(1);
  expect(cancels(log)).toBe(1);
});

test('acp_steer_cancel_and_stop_return_words_and_send_nothing', async ({ app, core }) => {
  const { id, log } = startAcp(core, 'steerer-b');
  const gate1 = path.join(core.home, 'release-b1');
  await startHeldTurn(core, app, id, gate1);

  // 1) Cancel on the held row returns its words to the box and sends nothing after release.
  await box(app).fill('cancel me please');
  await box(app).press('Control+Enter');
  await expect(held(app).locator('.queued-text')).toHaveText('cancel me please');
  await held(app).getByRole('button', { name: 'Cancel' }).click();
  await expect(box(app)).toHaveValue('cancel me please');
  await expect(held(app)).toHaveCount(0);
  fs.writeFileSync(gate1, 'go');
  await expect(app.locator('.composer .send')).not.toHaveAccessibleName('Stop', { timeout: 10_000 });
  expect(prompts(log).filter((p) => p === 'cancel me please')).toHaveLength(0);

  // 2) Stop during stopping cancels the core row, returns words to the box, and sends nothing after release.
  await box(app).fill('');
  const gate2 = path.join(core.home, 'release-b2');
  ownerOk(core, { op: 'agent_prompt', id, text: `hold-deaf:${gate2}` });
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });
  await box(app).fill('abort with stop');
  await box(app).press('Control+Enter');
  await expect(held(app).locator('.queued-text')).toHaveText('abort with stop');
  await app.locator('.composer .send').click();
  await expect(box(app)).toHaveValue('abort with stop');
  await expect(held(app)).toHaveCount(0);
  fs.writeFileSync(gate2, 'go');
  await expect(app.locator('.composer .send')).not.toHaveAccessibleName('Stop', { timeout: 10_000 });
  expect(prompts(log).filter((p) => p === 'abort with stop')).toHaveLength(0);
});

test('acp_steer_ctrl_enter_and_two_windows_send_once', async ({ app, context, core }) => {
  const { id, log } = startAcp(core, 'steerer-c');
  const gate1 = path.join(core.home, 'release-c1');
  await startHeldTurn(core, app, id, gate1);

  // Ctrl+Enter with text steers directly into the held list and sends once.
  await box(app).fill('ctrl enter steer');
  await box(app).press('Control+Enter');
  await expect(box(app)).toHaveValue('');
  await expect(held(app).locator('.queued-text')).toHaveText('ctrl enter steer');
  fs.writeFileSync(gate1, 'go');
  await expect.poll(() => prompts(log)).toContain('ctrl enter steer');
  expect(prompts(log).filter((p) => p === 'ctrl enter steer')).toHaveLength(1);
  await expect(app.locator('.composer .send')).not.toHaveAccessibleName('Stop', { timeout: 10_000 });

  // Two windows on the same ACP session: one queued row releases once when the turn finishes.
  const second = await context.newPage();
  await second.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
    localStorage.setItem('nunchiro.firstrun.started', '1');
    localStorage.setItem('nunchiro.layout.strip-left-chat.v1', '1');
  }, core.boot());
  await openWindow(second);
  await second.locator(`.tab[data-tab="${id}"]`).click();

  const gate2 = path.join(core.home, 'release-c2');
  ownerOk(core, { op: 'agent_prompt', id, text: `hold-deaf:${gate2}` });
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });
  await box(app).fill('once across windows');
  await box(app).press('Enter');
  await expect(qrows(app)).toHaveCount(1);
  await expect(qrows(second)).toHaveCount(1);
  fs.writeFileSync(gate2, 'go');
  await expect.poll(() => prompts(log)).toContain('once across windows');
  await expect(qrows(app)).toHaveCount(0);
  await expect(qrows(second)).toHaveCount(0);
  expect(prompts(log).filter((p) => p === 'once across windows')).toHaveLength(1);
  await second.close();
});

test('acp_steer_stop_preserves_multi_row_order_and_cancels_pre_snapshot_steer', async ({ app, core }) => {
  const { id, log } = startAcp(core, 'steerer-d');
  const gate = path.join(core.home, 'release-d');

  // Gate snapshot forwarding so we can test Stop immediately after steer_now BEFORE its snapshot arrives.
  let holdSnapshots = false;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m === 'string' && holdSnapshots) {
        const f = JSON.parse(m) as { event?: string };
        if (f.event === 'snapshot') return;
      }
      ws.send(m);
    });
  });

  await startHeldTurn(core, app, id, gate);

  // Queue two ACP steer rows via the core, then type a live draft in the box.
  await box(app).fill('first steer row');
  await box(app).press('Control+Enter');
  await expect(held(app).locator('.queued-text')).toHaveText('first steer row');
  ownerOk(core, { op: 'steer_now', id, text: 'second steer row', seen: [] });
  await expect(held(app).locator('.queued-text')).toHaveCount(2);

  // Submit a third steer while snapshots are paused so it is only known via its steer_now reply (pre-snapshot).
  holdSnapshots = true;
  await box(app).fill('third pre-snapshot steer');
  await box(app).press('Control+Enter');
  await expect(box(app)).toHaveValue('');
  await box(app).fill('live draft');

  // Pressing Stop cancels all 3 rows (including the pre-snapshot one) and restores chronological order: t1\nt2\nt3\ndraft.
  await app.locator('.composer .send').click();
  holdSnapshots = false;
  await expect(box(app)).toHaveValue('first steer row\nsecond steer row\nthird pre-snapshot steer\nlive draft', { timeout: 10_000 });
  fs.writeFileSync(gate, 'go');
  await expect(app.locator('.composer .send')).not.toHaveAccessibleName('Stop', { timeout: 10_000 });
  expect(prompts(log).filter((p) => p.includes('steer'))).toHaveLength(0);
});
