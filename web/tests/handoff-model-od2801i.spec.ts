// OD28-01i: after a message, another agent's tab in the composer's picker lists that agent's real models (and levels),
// and the hand-off starts it on the one picked. Real core, fake agents (crates/nunchiro/tests/fixtures, the fake ACP agent).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { STORE_VERSION } from '../src/settings';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

const FIXTURES = path.join(REPO, 'crates/nunchiro/tests/fixtures');
function fakeAgents(core: Core) {
  fs.copyFileSync(path.join(FIXTURES, 'claude-picker'), path.join(core.home, 'bin/claude'));
  fs.copyFileSync(path.join(FIXTURES, 'codex-picker'), path.join(core.home, 'bin/codex'));
}
/** A Claude session with one finished turn: a pick of another agent hands the chat over, never starts anew. */
function claudeWithMessage(core: Core) {
  const s = core.cli('session', 'start', '--kind', 'claude', '--project', core.project('demo'), '--label', 'claude').session as { id: string };
  core.turn(s.id);
  return s;
}
type Row = { id: string; kind: string; state: string; model?: string; effort?: string; acp_agent?: string };
const running = (core: Core) => (core.cli('snapshot', '--json').sessions as Row[]).filter((s) => s.state === 'running');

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

/** Seeds the window's settings once (the first load only), as accounts-default-picker.spec.ts does. */
const seed = (app: Page, features: Record<string, unknown>) =>
  app.addInitScript(
    ([version, f]) => {
      if (!sessionStorage.getItem('seeded')) {
        localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ version, features: f }));
        sessionStorage.setItem('seeded', '1');
      }
    },
    [STORE_VERSION, features] as const,
  );

const popover = (app: Page) => app.locator('.pk-pop');
const rows = (app: Page) => popover(app).locator('[data-menu="model"]').getByRole('menuitemradio');
const levels = (app: Page) => popover(app).locator('[data-menu="effort"]').getByRole('menuitemradio');
async function openTab(app: Page, agent: string) {
  await app.locator('[data-picker="model"]').click();
  await popover(app).getByRole('tab', { name: agent, exact: true }).click();
}

test('after a message, the Codex tab lists its models and the hand-off starts Codex on the one picked', async ({ app, core }) => {
  fakeAgents(core);
  const s = claudeWithMessage(core);
  const ops = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'Codex');
  // Its real models (no Default: a hand-off with no pick is the action below), and the plain hand-off stays.
  await expect(rows(app).first()).toBeVisible();
  await expect(rows(app).filter({ hasText: /^Default$/ })).toHaveCount(0);
  await expect(popover(app).locator('[data-item="handoff-codex"]')).toBeVisible();
  await expect(popover(app)).toContainText('Picking Codex here hands this chat over');
  // Browsing the tab shows none of Claude's levels.
  await expect(levels(app)).toHaveCount(0);
  const picked = (await rows(app).first().locator('.pk-lab').innerText()).trim();
  await rows(app).first().click();
  await levels(app).filter({ hasText: /^High$/ }).click();
  await app.keyboard.press('Escape');

  // The hand-off chip waits for Enter, naming the model it starts on; nothing started yet.
  await expect(app.locator('[data-handoff-chip]')).toContainText('prompts'); // Enter waits for the preview
  await expect(app.getByRole('separator').filter({ hasText: /Switching to Codex · .+ · high · handoff/ })).toBeVisible();
  expect(running(core).map((x) => x.kind)).toEqual(['claude']);
  await app.locator('#composer').fill('carry on');
  await app.locator('#composer').press('Enter');

  await expect.poll(() => ops('handoff_send').length).toBe(1);
  const sent = ops('handoff_send')[0];
  expect(sent).toMatchObject({ from: s.id, to: 'codex', effort: 'high' });
  expect(typeof sent.model).toBe('string');
  await expect.poll(() => running(core).find((x) => x.kind === 'codex')?.model).toBe(sent.model);
  expect(running(core).find((x) => x.kind === 'codex')?.effort).toBe('high');
  await expect(app.locator('[data-picker="model"]')).toContainText(picked);
});

/** An approved fake ACP agent `acme` that has run once (the core lists its models then: Fast, Smart; levels Low, High). */
async function acmeRan(core: Core) {
  fakeAgents(core);
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', fakeAcp(core, 'acme', 'acme 0.9.1')));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });
  const before = ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['acme'], model: null, effort: null, resume: null } }).session.id as string;
  await expect.poll(() => (ownerOk(core, { op: 'acp_agents' }).acp as { name: string; models?: unknown[] }[]).find((r) => r.name === 'acme')?.models?.length ?? 0).toBeGreaterThan(0);
  core.cli('session', 'close', before);
}

test('after a message, an ACP agent tab lists the models it reported and the hand-off starts it on the pick', async ({ app, core }) => {
  await acmeRan(core);
  const s = claudeWithMessage(core);
  const ops = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'acme');
  await expect(rows(app)).toHaveText(['Fast', 'Smart'].map((x) => new RegExp(`^${x}`)));
  await rows(app).filter({ hasText: /^Smart/ }).click();
  await expect(levels(app).filter({ hasText: /^High$/ })).toBeVisible();
  await levels(app).filter({ hasText: /^High$/ }).click();
  await app.keyboard.press('Escape');
  await expect(app.locator('[data-handoff-chip]')).toContainText('prompts'); // Enter waits for the preview
  await app.locator('#composer').fill('carry on');
  await app.locator('#composer').press('Enter');

  await expect.poll(() => ops('handoff_send').length).toBe(1);
  expect(ops('handoff_send')[0]).toMatchObject({ from: s.id, to: 'acp', acp_agent: 'acme', model: 'smart', effort: 'high' });
  await expect.poll(() => running(core).filter((x) => x.kind === 'acp').map((x) => [x.acp_agent, x.model])).toEqual([['acme', 'smart']]);
});

// OD28-01i R1 NIT 5: a saved level for new acme sessions that acme no longer lists is not carried into a hand-off (the
// core refuses an unlisted level); the hand-off starts on the picked model at acme's own level.
test('a saved ACP level the agent does not list is not sent with the hand-off', async ({ app, core }) => {
  await acmeRan(core);
  await seed(app, { 'agents.acp_new_defaults': { acme: { model: 'smart', effort: 'max' } } });
  const s = claudeWithMessage(core);
  const ops = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');

  await openTab(app, 'acme');
  await rows(app).filter({ hasText: /^Smart/ }).click();
  await app.keyboard.press('Escape');
  await expect(app.locator('[data-handoff-chip]')).toContainText('prompts'); // Enter waits for the preview
  await app.locator('#composer').fill('carry on');
  await app.locator('#composer').press('Enter');

  await expect.poll(() => ops('handoff_send').length).toBe(1);
  expect(ops('handoff_send')[0]).toMatchObject({ to: 'acp', acp_agent: 'acme', model: 'smart' });
  expect(ops('handoff_send')[0].effort).toBeUndefined();
  await expect.poll(() => running(core).filter((x) => x.kind === 'acp').map((x) => [x.acp_agent, x.model])).toEqual([['acme', 'smart']]);
});
