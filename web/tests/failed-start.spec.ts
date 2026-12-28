// A start that finds no agent, with a real core. Only the plain first start of the user opens a failed tab with its card
// (problem-card.spec.ts, acp-problem-card.spec.ts). Every other one says why and leaves the session before it in its tab.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { type Core, expect, openSessionFromPalette, openWindow, REPO, test } from './fixtures';
import { leaderScene, mates, openSeat, openTeam, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const MISSING = "The agent's program was not found on this Mac.";
type Row = { id: string; state: string; agent_session_id?: string };
const rows = (core: Core) => core.cli('snapshot', '--json').sessions as Row[];
const running = (core: Core) => rows(core).filter((s) => s.state === 'running').map((s) => s.id);
const failed = (core: Core) => rows(core).filter((s) => s.state === 'failed').map((s) => s.id);
const tab = (app: Page, id: string) => app.locator(`.tab[data-tab="${id}"]`);
const note = (app: Page) => app.locator('footer.status').getByRole('status');
const program = (core: Core, name: string) => path.join(core.home, 'bin', name);
function pickers(core: Core) {
  for (const name of ['claude', 'codex']) fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures', `${name}-picker`), program(core, name));
}
async function agentTab(app: Page, name: string) {
  await app.locator('[data-picker="model"]').click();
  await app.locator('.pk-pop').getByRole('tab', { name, exact: true }).click();
  return app.locator('.pk-pop [data-menu="model"]').getByRole('menuitemradio');
}

test('failed_start_restart: the session keeps its tab, and goes on once the agent is there again', async ({ app, core }) => {
  const old = core.agent(core.project('demo'), 'planner', 'never-created');
  await openWindow(app);
  await tab(app, old.id).click();
  core.windowClose(old.id);
  await expect(tab(app, old.id).locator('.tdot')).toHaveAttribute('data-s', 'done');
  fs.renameSync(program(core, 'claude'), program(core, 'claude-away'));
  const resume = async () => {
    await tab(app, old.id).click({ button: 'right' });
    await app.getByRole('menuitem', { name: 'Resume session' }).click();
  };
  await resume();
  await expect(note(app).filter({ hasText: MISSING })).toContainText('Not restarted: ');
  await expect(app.locator('.pane-note-act')).toHaveText('Open install page'); // as the card of a first start
  await expect(tab(app, old.id)).toHaveAttribute('aria-selected', 'true');
  expect(failed(core)).toEqual([]);
  fs.renameSync(program(core, 'claude-away'), program(core, 'claude'));
  await resume();
  await expect.poll(() => running(core).length).toBe(1);
});

test('failed_start_hand_off: the source stays, and the text is back in the box', async ({ app, core }) => {
  pickers(core);
  const acme = fakeAcp(core, 'acme', 'acme 0.9.1');
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', acme));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });
  ownerOk(core, { op: 'agent_permission_set', agent: 'acp', acp_agent: 'acme', choice: 'ask' });
  // The core lists the models of an agent once it has run.
  const project = core.project('demo');
  const ran = ownerOk(core, { op: 'start', session: { kind: 'acp', project, args: ['acme'], model: null, effort: null, resume: null } }).session.id as string;
  await expect.poll(() => (ownerOk(core, { op: 'acp_agents' }).acp as { name: string; models?: unknown[] }[]).find((r) => r.name === 'acme')?.models?.length ?? 0).toBeGreaterThan(0);
  core.cli('session', 'close', ran);
  const old = core.cli('session', 'start', '--kind', 'claude', '--project', project, '--label', 'claude').session as { id: string };
  core.turn(old.id);
  await openWindow(app);
  await expect.poll(() => core.read(old.id)).toContain('❯');
  await (await agentTab(app, 'acme')).filter({ hasText: /^Smart/ }).click();
  await app.keyboard.press('Escape');
  await expect(app.locator('[data-handoff-chip]')).toContainText('prompts');
  fs.rmSync(acme);
  await app.locator('#composer').fill('carry on');
  await app.locator('#composer').press('Enter');
  await expect(app.locator('.hoff-err')).toContainText(`Not handed off: ${MISSING}`);
  await expect(app.locator('#composer')).toHaveValue('carry on');
  await expect(tab(app, old.id)).toHaveAttribute('aria-selected', 'true');
  expect(running(core)).toEqual([old.id]);
  expect(failed(core)).toEqual([]);
});

test('failed_start_account: a move to another account never says that the session continues', async ({ app, core }) => {
  const id = '0123456789abcdef0123456789abcdef';
  fs.writeFileSync(program(core, 'claude'), `#!/bin/sh
case "$1" in --version) echo "2.1.311 (Claude Code)"; exit 0;; esac
if [ "$1 $2" = "auth status" ]; then echo '{"loggedIn": true}'; exit 0; fi
exec /bin/cat
`, { mode: 0o700 });
  for (const dir of ['claude-home', `accounts/claude/${id}`]) fs.mkdirSync(path.join(core.home, dir), { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(core.home, 'accounts.toml'), `version = 1\n\n[[accounts]]\nagent = "claude"\nid = "${id}"\nlabel = "work"\n`);
  const old = core.cli('session', 'start', '--kind', 'claude', '--project', core.project('demo'), '--label', 'live', '--account', 'work').session as Row;
  const record = path.join(core.home, 'accounts/claude', id, 'projects/-some-folder', `${old.agent_session_id}.jsonl`);
  fs.mkdirSync(path.dirname(record), { recursive: true });
  fs.writeFileSync(record, '{"type":"user"}\n');
  await openWindow(app, {}, core);
  await tab(app, old.id).click();
  core.windowClose(old.id);
  await expect.poll(() => running(core)).toEqual([]);
  await app.locator('footer.status [data-switch="claude"]').click();
  const move = app.getByRole('menu', { name: 'Claude account for new sessions' }).getByRole('menuitem', { name: 'Continue this session on Default' });
  await expect(move).toBeEnabled();
  fs.rmSync(program(core, 'claude'));
  await move.click();
  await expect(note(app).filter({ hasText: MISSING })).toContainText('The session was not continued: ');
  await expect(tab(app, old.id)).toHaveAttribute('aria-selected', 'true');
  expect(failed(core)).toEqual([]);
});

// Codex starts in Full access unless the start states the mode of the old session. Set to Ask, it starts in that mode anyway.
for (const choice of [undefined, 'ask'])
  test(`failed_start_picker: a pick keeps the old session, with Codex ${choice ? 'in Ask' : 'as it comes'}`, async ({ app, core }) => {
    pickers(core);
    const sent: string[] = [];
    app.on('websocket', (ws) => ws.on('framesent', ({ payload }) => void sent.push(String(payload))));
    if (choice) ownerOk(core, { op: 'agent_permission_set', agent: 'codex', choice });
    const session = { kind: 'claude', project: core.project('demo'), args: ['--permission-mode', 'manual', '--fixture-footer'], model: null, effort: null, resume: null };
    const old = ownerOk(core, { op: 'start', session }).session as Row;
    const other = core.shell(session.project, 'lumen-api', '/bin/sh', '-c', 'read x; exit 0');
    await openWindow(app);
    await expect.poll(() => (rows(core).find((s) => s.id === old.id) as { permission_mode?: string }).permission_mode).toBe('manual');
    await expect(tab(app, other.id)).toBeVisible();
    core.cli('session', 'send-text', other.id, 'x\r');
    const otherIs = () => rows(core).find((s) => s.id === other.id)?.state;
    await expect.poll(otherIs).toBe('exited');
    await tab(app, old.id).click();
    await app.locator('#composer').fill('half a thought');
    // Another session, just closed: its Undo ends with the next close, so the pick closes nothing.
    await tab(app, other.id).click({ button: 'right' });
    await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Close session' }).click();
    await expect.poll(otherIs).toBeUndefined();
    const models = await agentTab(app, 'Codex');
    await expect(models.nth(1)).toBeVisible();
    fs.rmSync(program(core, 'codex'));
    await models.nth(1).click();
    await app.keyboard.press('Escape');
    await expect(app.locator('.pk-msg[data-error]')).toContainText(/not found|not installed/);
    expect(sent.filter((x) => x.includes('"replaces":["",false]'))).toHaveLength(1); // a core that knows no other form reads it too
    expect(running(core)).toEqual([old.id]);
    expect(failed(core)).toEqual([]);
    await expect(tab(app, old.id)).toHaveAttribute('aria-selected', 'true');
    await expect(app.locator('#composer')).toHaveValue('half a thought');
    await app.locator('footer.status .undoline').getByRole('button', { name: 'Undo' }).click();
    await expect.poll(otherIs).toBe('exited');
  });

test('failed_start_picker: a core that answers with a failed session moves and closes nothing', async ({ app, core }) => {
  pickers(core);
  // An older core does not know the mark of a pick: to it this is a plain first start, which opens a failed session.
  const closes: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const { replaces: _, ...frame } = JSON.parse(String(raw));
      if (frame.request?.op === 'close') closes.push(frame.request.id);
      server.send(JSON.stringify(frame));
    });
    server.onMessage((raw) => ws.send(raw));
  });
  ownerOk(core, { op: 'agent_permission_set', agent: 'codex', choice: 'ask' }); // a start that states no mode, so a card comes
  const session = { kind: 'claude', project: core.project('demo'), args: ['--permission-mode', 'manual', '--fixture-footer'], model: null, effort: null, resume: null };
  const old = ownerOk(core, { op: 'start', session }).session as Row;
  await openWindow(app);
  await expect.poll(() => (rows(core).find((s) => s.id === old.id) as { permission_mode?: string }).permission_mode).toBe('manual');
  await tab(app, old.id).click();
  await app.locator('#composer').fill('half a thought');
  const models = await agentTab(app, 'Codex');
  await expect(models.nth(1)).toBeVisible();
  fs.rmSync(program(core, 'codex'));
  await models.nth(1).click();
  await app.keyboard.press('Escape');
  await expect.poll(() => failed(core).length).toBe(1);
  await expect(app.locator('.pk-msg[data-error] .pk-msg-t')).toHaveText('Codex is not installed (codex is not on PATH).'); // as its card says
  await expect(tab(app, old.id)).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('#composer')).toHaveValue('half a thought');
  expect(closes).toEqual([]);
  expect(running(core)).toEqual([old.id]);
  expect(failed(core)).toHaveLength(1); // it keeps its own card
});

/** Each place that opens a bot, from the window with the Chief in front. */
const PRESS: Record<string, (app: Page) => Promise<void>> = {
  'the Bots page': async (app) => {
    await openSettings(app);
    await goPage(app, 'team');
    await app.locator('.settings [data-open-bots]').click();
    const bots = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
    await bots.locator('.bot-row[data-bot="mate-inbox"]').click();
    await bots.locator('[data-bot-chat]').click();
  },
  'the tree': (app) => app.locator('.tree .home-mate[data-mate="mate-inbox"] .row.wt2').click(),
  'the list of assistants': async (app) => {
    const team = await openTeam(app);
    await team.getByRole('tab', { name: 'Bots' }).click();
    await team.locator('[data-part="assistants"] .lead-row[data-mate="mate-inbox"] .lead-go').click();
  },
};
for (const [place, press] of Object.entries(PRESS))
  test(`failed_start_bot: ${place} says why a bot does not open`, async ({ app, core }) => {
    tokenClaude(core);
    mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }, { id: 'mate-inbox', name: 'Inbox' }]);
    await openWindow(app, {}, core);
    await openSeat(app, core, 'Chief');
    fs.rmSync(program(core, 'claude'));
    await press(app);
    await expect(app.getByText(MISSING).first()).toBeVisible();
    expect(failed(core)).toEqual([]);
  });

test('failed_start_bot: the page of a bot keeps the words that are not saved', async ({ app, core }) => {
  tokenClaude(core);
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }, { id: 'mate-inbox', name: 'Inbox' }]);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  await bots.locator('.bot-row[data-bot="mate-inbox"]').click();
  await bots.locator('[data-soul-edit]').click();
  const soul = bots.getByRole('textbox', { name: "Inbox's SOUL" });
  await soul.fill('I sort the mail.');
  fs.rmSync(program(core, 'claude'));
  await bots.locator('[data-bot-chat]').click();
  await expect(bots.getByText(MISSING)).toBeVisible();
  await expect(soul).toHaveValue('I sort the mail.');
  expect(failed(core)).toEqual([]);
});

test('failed_start_bot: a new bot that does not open says why on its page', async ({ app, core }) => {
  tokenClaude(core);
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  await app.locator('[data-bots] [data-bots-new]').click();
  const form = app.locator('[data-new-bot]');
  await form.locator('.nb-name').fill('Bom');
  await form.locator('.nb-job').fill('Writes release notes.');
  fs.rmSync(program(core, 'claude'));
  await form.locator('[data-new-create]').click();
  const page = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bot-page]');
  await expect(page.locator('.bot-head h2')).toHaveText('Bom');
  await expect(page.getByText(MISSING)).toBeVisible();
  expect(failed(core)).toEqual([]);
});

test('failed_start_bot: a project on Home says why its Lead does not open', async ({ app, core }) => {
  tokenClaude(core);
  const project = core.project('alpha');
  const other = core.shell(project, 'a1');
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }, { id: 'lead-main', name: 'Main', project, lead: true }]);
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');
  const team = await openTeam(app);
  fs.rmSync(program(core, 'claude'));
  await team.locator(`[data-part="projects"] .lead-row[data-project="${project}"] .lead-go`).click();
  await expect(note(app).filter({ hasText: MISSING })).toContainText('Not started: ');
  await expect(tab(app, other.id)).toHaveAttribute('aria-selected', 'true'); // the project's own session shows, as before
  expect(failed(core)).toEqual([]);
});

test('failed_start_bot: the way back to a Lead says why the Lead does not open', async ({ app, core }) => {
  const { lead, sshWorker } = await leaderScene(app, core);
  await openSessionFromPalette(app, sshWorker.id);
  const back = app.locator('.lead-crumb').getByRole('button', { name: '← Back to the lead' });
  await expect(back).toBeVisible();
  core.windowClose(lead);
  await expect.poll(() => running(core)).not.toContain(lead);
  fs.rmSync(program(core, 'claude'));
  await back.click();
  await expect(app.getByText(MISSING).first()).toBeVisible();
  expect(failed(core)).toEqual([]);
});
