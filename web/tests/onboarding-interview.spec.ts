// An opt-in setup interview on the first-run Landing: once an agent is signed in, "Set up with AI (2 min)" starts a
// session in Home with a short interview prompt; "Skip and start" only puts the offer away. Sign-in is never blocked.
// The interview may recommend, never change: the prompt must say that, and the window sends nothing else.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { closeSettings } from './settings-modal';
import { agentsToml, ownerOk, tomlEntry } from './acp-fakes';
import { REPO, expect, openWindow, test, type Core } from './fixtures';

const agent = (loggedIn: boolean | null) => `#!/bin/sh
case "$1 $2" in "--version ") echo '2.1.311 (Claude Code)'; exit 0;; "auth status") ${loggedIn === null ? 'exit 2' : `echo '{"loggedIn": ${loggedIn}}'; exit ${loggedIn ? 0 : 1}`};; esac
printf 'fake agent ready\\r\\n'
exec /bin/cat
`;
const install = (core: Core, loggedIn: boolean | null) => fs.writeFileSync(path.join(core.home, 'bin/claude'), agent(loggedIn), { mode: 0o700 });

type Req = { op: string; text?: string; session?: { kind: string; project: string; args?: string[] }; start?: Req };
/** Every start and first prompt the window sends; all of it goes on to the core. */
async function watch(app: Page) {
  const sent: Req[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { request?: Req }) : undefined;
      // A start that may wait for memory is wrapped: the start itself is inside.
      if (frame?.request) sent.push(frame.request.start ?? frame.request);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}
const landing = (app: Page) => app.locator('.pane .empty');
const setUp = (app: Page) => landing(app).getByRole('button', { name: 'Set up with AI (2 min)' });
const skip = (app: Page) => landing(app).getByRole('button', { name: 'Skip and start' });
const leaveSettings = async (app: Page) => {
  await app.getByRole('dialog', { name: 'Settings' }).getByRole('button', { name: 'Close Settings' }).click();
  await expect(landing(app).locator('.landing-mark')).toBeVisible();
};

test.use({ firstRun: true });

test('interview_offer_waits_for_a_signed_in_agent: no sign-in, no offer', async ({ app, core }) => {
  install(core, false);
  await openWindow(app);
  await app.locator('.ob-step[data-step="providers"]').click();
  await expect(app.locator('.ob-panel [data-row="claude"]')).toContainText('Needs sign-in', { timeout: 15_000 });
  await leaveSettings(app);
  await expect(setUp(app)).toHaveCount(0);
  await expect(skip(app)).toHaveCount(0);
  await expect(landing(app).getByRole('button', { name: 'Add project' })).toBeVisible();
});

test('interview_offer_shows_both_actions: signed in, both are there and take focus', async ({ app, core }) => {
  install(core, true);
  await openWindow(app);
  await leaveSettings(app);
  await expect(setUp(app)).toBeVisible({ timeout: 15_000 });
  await expect(landing(app)).toContainText('Answer 4 quick questions to tailor folders, workflows, and optional bots.');
  await expect(skip(app)).toBeVisible();
  await setUp(app).focus();
  await expect(setUp(app)).toBeFocused();
  await skip(app).focus();
  await expect(skip(app)).toBeFocused();
});

test('interview_starts_in_home_and_only_recommends: one session on the signed-in agent, a prompt that changes nothing', async ({ app, core }) => {
  install(core, true);
  const sent = await watch(app);
  await openWindow(app);
  await leaveSettings(app);
  await setUp(app).focus();
  await app.keyboard.press('Enter'); // the keyboard starts it, as a click does
  await expect.poll(() => sent.find((r) => r.op === 'start')?.session?.kind, { timeout: 15_000 }).toBe('claude');
  expect(sent.find((r) => r.op === 'start')!.session!.project).toMatch(/\/team\/home$/);
  await expect.poll(() => sent.find((r) => r.op === 'agent_prompt')?.text, { timeout: 15_000 }).toBeTruthy();
  const prompt = sent.find((r) => r.op === 'agent_prompt')!.text!;
  // Four to five questions, one at a time, on the four topics.
  expect(prompt).toContain('one at a time');
  for (const topic of ['everyday bots', 'folder', 'approvals', 'starter bot templates']) expect(prompt).toContain(topic);
  // The owner's boundary: the agent recommends and names the page; it edits no setting or file.
  expect(prompt).toMatch(/never change permissions, approvals/i);
  for (const page of ['Settings > Projects', 'Settings > Permissions & Approvals', 'Settings > Machines']) expect(prompt).toContain(page);
  expect(prompt).toContain('Install');
  expect(prompt).not.toMatch(/sk-[A-Za-z0-9]|api[_ -]?key|password|token/i);
  // The chat is what the owner sees: the session is open in front, and the offer is gone.
  await expect(app.locator('.tab[data-tab]:not([data-tab="settings"])')).toHaveCount(1);
  await expect(app.locator('.chat').first()).toBeVisible();
  await expect(setUp(app)).toHaveCount(0);
  expect(sent.filter((r) => r.op === 'start')).toHaveLength(1);
});

test('interview_skip_only_puts_the_offer_away: no session, the Landing stays, the choice is kept', async ({ app, core }) => {
  install(core, true);
  const sent = await watch(app);
  await openWindow(app);
  await leaveSettings(app);
  await skip(app).click();
  await expect(setUp(app)).toHaveCount(0);
  await expect(skip(app)).toHaveCount(0);
  await expect(landing(app).getByRole('button', { name: 'Add project' })).toBeVisible();
  expect(sent.some((r) => r.op === 'start')).toBe(false);
  await app.reload();
  await expect(landing(app).locator('.landing-mark')).toBeVisible();
  await expect(setUp(app)).toHaveCount(0);
});

/** An approved, signed-in ACP agent `name` (the sign-in fixture: its state file exists, so the check says signed in). */
function signedInAcp(core: Core, name: string) {
  const state = path.join(core.home, `${name}.state`);
  const cmd = path.join(core.home, `bin/${name}-fake`);
  fs.writeFileSync(state, '');
  fs.writeFileSync(cmd, `#!/bin/sh\n[ "$1" = --version ] && { echo '${name} 1.5.21'; exit 0; }\nexec /usr/bin/python3 ${path.join(REPO, 'crates/nunchiro-core/tests/fixtures/acp/signin_agent.py')} ${state} methods:google "$@"\n`, { mode: 0o700 });
  fs.writeFileSync(agentsToml(core), tomlEntry(name, cmd));
  ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });
}
const stored = (app: Page) => app.evaluate(() => localStorage.getItem('nunchiro.firstrun.interview'));

test('interview_offer_covers_acp_only: a signed-in Antigravity alone gets the offer and starts an acp session in Home', async ({ app, core }) => {
  signedInAcp(core, 'antigravity');
  const sent = await watch(app);
  await openWindow(app);
  await leaveSettings(app);
  await expect(setUp(app)).toBeVisible({ timeout: 20_000 });
  await setUp(app).click();
  await expect.poll(() => sent.find((r) => r.op === 'start')?.session?.kind, { timeout: 15_000 }).toBe('acp');
  const start = sent.find((r) => r.op === 'start')!;
  expect(start.session!.args).toEqual(['antigravity']);
  expect(start.session!.project).toMatch(/\/team\/home$/);
});

test('interview_never_comes_for_an_existing_user: a session seen once closes the offer for good, even when every tab closes', async ({ app, core }) => {
  install(core, true);
  const s = ownerOk(core, { op: 'start', session: { kind: 'shell', project: core.project('old'), label: 'old', model: null, effort: null, resume: null } }).session as { id: string };
  await openWindow(app);
  await closeSettings(app);
  await expect.poll(() => stored(app)).toBe('done');
  ownerOk(core, { op: 'close', id: s.id });
  await expect(landing(app).locator('.landing-mark')).toBeVisible({ timeout: 15_000 });
  await expect(setUp(app)).toHaveCount(0);
  await app.waitForTimeout(1500); // the sign-in reads have come back by now
  await expect(setUp(app)).toHaveCount(0);
});

test('interview_failed_start_keeps_the_offer: the error shows, nothing is marked done, and Skip can still be pressed', async ({ app, core }) => {
  install(core, true);
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      // The core refuses the start (a held start comes back this way); the window must say so and keep the offer.
      if ((msg?.request?.start ?? msg?.request)?.op === 'start') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'start refused for the test' } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app);
  await leaveSettings(app);
  await expect(setUp(app)).toBeVisible({ timeout: 15_000 });
  await setUp(app).click();
  await expect(landing(app).getByRole('alert')).toBeVisible({ timeout: 15_000 });
  await expect(setUp(app)).toBeVisible();
  await expect(setUp(app)).toBeEnabled();
  expect(await stored(app)).not.toBe('done');
});

test('interview_skip_by_keyboard: the focus lands on the Landing action, and both buttons are plain buttons', async ({ app, core }) => {
  install(core, true);
  await openWindow(app);
  await leaveSettings(app);
  await expect(setUp(app)).toBeVisible({ timeout: 15_000 });
  await expect(setUp(app)).toHaveAttribute('type', 'button');
  await expect(skip(app)).toHaveAttribute('type', 'button');
  await expect(skip(app)).toHaveClass(/\bq\b/);
  await skip(app).focus();
  await app.keyboard.press('Enter');
  await expect(skip(app)).toHaveCount(0);
  await expect(landing(app).getByRole('button', { name: 'Add project' })).toBeFocused();
});
