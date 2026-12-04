// Antigravity in Settings > Providers against a real core and the fake ACP agent (signin_agent.py): its card is pinned
// after Codex and has no tile, its Google link opens once and can be opened or copied again, and a sign-in that was
// finished on another device ends by pasting the redirect URL. No real Google page is opened: window.open is a recorder.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { agentsToml, ownerOk, tomlEntry } from './acp-fakes';
import { openRow } from './accounts-rows';
import { REPO, expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const AGENT_PY = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/acp/signin_agent.py');
type Seen = { __clip: string[]; __opened: string[] };

/** The clipboard and window.open as recorders. */
const record = (app: Page) =>
  app.addInitScript(() => {
    const w = window as unknown as Seen;
    w.__clip = [];
    w.__opened = [];
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (t: string) => void w.__clip.push(t) } });
    window.open = (url) => (w.__opened.push(String(url)), null);
  });
const seen = (app: Page) => app.evaluate(() => ({ clip: (window as unknown as Seen).__clip, opened: (window as unknown as Seen).__opened }));

/** An approved entry `name` running the fixture with `modes`; its signed-in state is the returned file. */
function agent(core: Core, name: string, modes: string[]) {
  const state = path.join(core.home, `${name}.state`);
  const cmd = path.join(core.home, `bin/${name}-fake`);
  fs.writeFileSync(cmd, `#!/bin/sh\n[ "$1" = --version ] && { echo '${name} 1.5.21'; exit 0; }\nexec /usr/bin/python3 ${AGENT_PY} ${state} ${modes.join(' ')} "$@"\n`, { mode: 0o700 });
  fs.writeFileSync(agentsToml(core), tomlEntry(name, cmd));
  ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });
  return state;
}
async function providers(app: Page) {
  await record(app);
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Providers');
}
const card = (app: Page, name: string) => app.locator(`#s-accounts .acct-agent[data-agent="${name}"]`);

test('antigravity card: pinned after Codex before it is added, and it has no tile', async ({ app }) => {
  await providers(app);
  const agy = app.locator('#s-accounts [role="listbox"] [role="option"][data-agent="antigravity"]');
  await expect(agy).toBeVisible({ timeout: 15_000 });
  await expect(agy).toContainText('Antigravity');
  const before = await agy.evaluate((el) => el.previousElementSibling?.getAttribute('data-agent') ?? el.previousElementSibling?.getAttribute('data-row'));
  expect(before).toBe('codex');
  await app.locator('#s-accounts [role="listbox"] [role="option"][data-agent="__add__"]').click();
  await expect(app.locator('#s-accounts [data-tile="opencode"]')).toBeVisible();
  await expect(app.locator('#s-accounts [data-tile="antigravity"]')).toHaveCount(0);
});

test('antigravity sign-in: the Google link opens once, a refused paste is an error, and the redirect URL finishes it', async ({ app, core }) => {
  const state = agent(core, 'antigravity', ['methods:google,apikey', 'callback', 'logout']);
  await providers(app);
  await openRow(app, 'antigravity');
  const row = card(app, 'antigravity');
  await expect(row.locator('[data-field="acp-login"]')).toHaveText('Google account', { timeout: 15_000 });
  await expect(row).not.toContainText('Gemini API key');
  await expect(row.getByRole('textbox', { name: 'Redirect URL' })).toHaveCount(0);
  await row.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(row.getByRole('button', { name: 'Open in browser' })).toBeVisible();
  await row.getByRole('button', { name: 'Copy link' }).click();
  await expect.poll(async () => (await seen(app)).clip.length).toBe(1);
  const { clip, opened } = await seen(app);
  expect(clip[0]).toMatch(/^https:\/\/accounts\.google\.com\/o\/oauth2\/v2\/auth\?/);
  expect(opened, 'the link opens once, by itself').toEqual(clip);
  await row.getByRole('button', { name: 'Open in browser' }).click();
  expect((await seen(app)).opened).toEqual([clip[0], clip[0]]);

  const port = /127\.0\.0\.1%3A(\d+)%2F/.exec(clip[0])![1];
  const field = row.getByRole('textbox', { name: 'Redirect URL' });
  const send = row.getByRole('button', { name: 'Send', exact: true });
  await expect(send).toBeDisabled();
  await field.fill(`http://127.0.0.1:${port}/?state=other&code=c1`);
  await send.click();
  await expect(row.getByRole('alert')).toContainText('That is not the redirect URL of this sign-in.');
  await expect(row.getByRole('alert')).not.toContainText('code=c1');
  await expect(field).toHaveValue('');
  expect(fs.existsSync(`${state}.get`)).toBe(false);

  await field.fill(`  http://127.0.0.1:${port}/?state=st4te&code=c1 `);
  await send.click();
  await expect(row.locator('[data-detail-section="sign-in"] .psplit-sec-hd')).toContainText('Signed in', { timeout: 15_000 });
  expect(fs.readFileSync(`${state}.get`, 'utf8')).toBe('GET /?state=st4te&code=c1 HTTP/1.1\n');
  await expect(field).toHaveCount(0);
  await expect(row.getByRole('button', { name: 'Sign out' })).toBeVisible();
});

test('another agent: a link gives Open in browser and Copy link, nothing opens by itself and there is no paste field', async ({ app, core }) => {
  agent(core, 'acme', ['methods:agent', 'link:https://acme.example/login?x=1', 'hold']);
  await providers(app);
  await openRow(app, 'acme');
  const row = card(app, 'acme');
  await row.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(row.getByRole('button', { name: 'Copy link' })).toBeVisible();
  await expect(row.getByRole('textbox', { name: 'Redirect URL' })).toHaveCount(0);
  expect((await seen(app)).opened).toEqual([]);
  await row.getByRole('button', { name: 'Open in browser' }).click();
  expect((await seen(app)).opened).toEqual(['https://acme.example/login?x=1']);
  await row.getByRole('button', { name: 'Cancel' }).click();
  await expect(row.getByRole('button', { name: 'Sign in', exact: true })).toBeVisible();
});
