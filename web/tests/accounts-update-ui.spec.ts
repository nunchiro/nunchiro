// Ticket 358 & PR 1A Commit 6: the New version popover (preserving PR #440 scrollIntoView) and Update all (n),
// against a real core with update-fake.sh and a local fake npm registry. No real installer runs.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { agentsToml, ownerOk, tomlEntry } from './acp-fakes';
import { REPO, expect, openWindow, test, type Core } from './fixtures';
import { goPage } from './settings-nav';

const FAKE = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/accounts/update-fake.sh');
const servers: http.Server[] = [];
test.afterEach(() => {
  for (const s of servers.splice(0)) s.close();
});

async function registry(latest: Record<string, string>) {
  const server = http.createServer((req, res) => {
    const version = latest[(req.url ?? '').replace(/^\/|\/latest$/g, '')];
    res.writeHead(version ? 200 : 404, { 'Content-Type': 'application/json' });
    res.end(version ? JSON.stringify({ version }) : '');
  });
  servers.push(server);
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
}

function install(from: string, to: string) {
  fs.mkdirSync(path.dirname(to), { recursive: true });
  fs.copyFileSync(from, to);
  fs.chmodSync(to, 0o700);
}
const NEXT = '2.1.320';
const LATEST = { '@anthropic-ai/claude-code': NEXT, '@openai/codex': NEXT, '@google/gemini-cli': '0.10.0', '@opencode/cli': '1.3.0' };

const selectAgent = (app: Page, name: string) => app.locator(`#s-accounts [role="listbox"] [role="option"][data-agent="${name}"]`).click();
const detail = (app: Page, name: string) => app.locator(`#s-accounts [data-agent-detail="${name}"]`);

/** Claude is a native install and Gemini an npm-global install; `codex: false` leaves Codex where its path proves nothing, `geminiAdded: false` leaves Gemini on the PATH but not in Accounts. */
async function setup(app: Page, core: Core, { cask = false, codex = true, opencode = false, geminiAdded = true } = {}) {
  const user = core.env.HOME!;
  const bin = path.join(core.home, 'bin');
  const write = (name: string, text: string) => fs.writeFileSync(path.join(user, name), `${text}\n`);
  write('fake-version', '1.2.0');
  write('fake-version-claude', '2.1.319 (Claude Code)');
  write('fake-version-codex', 'codex-cli 0.161.0');
  write('fake-version-gemini', '0.9.1');
  write('fake-version-opencode', '1.2.4');
  write('fake-next-version', NEXT);

  const link = (real: string, name: string) => {
    install(FAKE, real);
    fs.rmSync(path.join(bin, name), { force: true });
    fs.symlinkSync(real, path.join(bin, name));
  };
  link(path.join(user, '.local/share/claude/versions/2.1.319'), 'claude');
  if (cask) link(path.join(user, 'homebrew/Caskroom/codex/0.161.0/codex'), 'codex');
  else if (codex) link(path.join(user, '.codex/packages/standalone/codex'), 'codex');
  else install(FAKE, path.join(bin, 'codex'));
  link(path.join(user, 'npm/lib/node_modules/@google/gemini-cli/cli.js'), 'gemini');
  install(FAKE, path.join(user, 'npm/bin/npm'));
  const added = geminiAdded ? ['gemini'] : [];
  if (opencode) {
    link(path.join(user, 'npm/lib/node_modules/@opencode/cli/cli.js'), 'opencode');
    added.push('opencode');
  }
  fs.writeFileSync(agentsToml(core), added.map((n) => tomlEntry(n, path.join(bin, n))).join('\n'));

  core.run(['serve', 'stop'], 10_000);
  core.env.NUNCHIRO_UPDATE_REGISTRY = await registry(LATEST);
  await core.restart();
  for (const name of added) ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });

  const starts: unknown[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', ({ payload }) => {
      const request = JSON.parse(String(payload)).request;
      if (request?.op === 'agent_update_start') starts.push(request);
    }),
  );
  await app.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
    const w = window as unknown as { __clip: string[] };
    w.__clip = [];
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (t: string) => void w.__clip.push(t) } });
  }, core.boot());
  await openWindow(app);
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'Providers');
  await expect(detail(app, 'claude').locator('.psplit-dhead .prv-ver')).toHaveText('2.1.319');
  return starts;
}
const mode = (core: Core, m: string) => fs.writeFileSync(path.join(core.env.HOME!, 'fake-mode'), m);
const log = (core: Core) => fs.readFileSync(path.join(core.env.HOME!, 'update.log'), 'utf8');
const clip = (app: Page) => app.evaluate(() => (window as unknown as { __clip: string[] }).__clip);
const all = (app: Page) => app.locator('#s-accounts .prv-head').getByRole('button', { name: /^Update all/ });
const POLLED = 10_000;

test("threat_update_body: Copy command copies the table's command and Update now sends the tool name alone", async ({ app, core }) => {
  const starts = await setup(app, core);
  mode(core, 'slow');
  await selectAgent(app, 'codex');
  const codex = detail(app, 'codex');
  await codex.locator('.upd').click();
  await codex.getByRole('button', { name: 'Copy command' }).click();
  expect(await clip(app)).toEqual(['codex update']);
  await expect(codex.getByRole('button', { name: 'Update now' })).toBeHidden();

  await codex.locator('.upd').click();
  await codex.getByRole('button', { name: 'Update now' }).click();
  await expect(codex.locator('.pchip.upd-run')).toHaveText('Updating');
  expect(starts).toEqual([{ op: 'agent_update_start', tool: 'codex' }]);
  await expect.poll(() => fs.existsSync(path.join(core.env.HOME!, 'update.log')) && log(core)).toBe('codex update\n');
  ownerOk(core, { op: 'agent_update_cancel', tool: 'codex' });
});

test("npm_command: the popover is not cut off by the card, and an npm install copies its npm command", async ({ app, core }) => {
  await setup(app, core);
  await selectAgent(app, 'gemini');
  const gemini = detail(app, 'gemini');
  await gemini.locator('.upd').click();
  const copy = gemini.getByRole('button', { name: 'Copy command' });
  await expect(copy).toBeVisible();
  // PR #440: the popover scrolls into view on toggle and is hit-testable without clipping.
  await expect
    .poll(() =>
      copy.evaluate((el) => {
        const box = el.getBoundingClientRect();
        return document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2) === el;
      }),
    )
    .toBe(true);
  await copy.click();
  expect(await clip(app)).toEqual(['npm install -g @google/gemini-cli@latest']);
});

test('popover_dismiss: a click outside and Escape close it, and neither leaves Settings', async ({ app, core }) => {
  await setup(app, core);
  await selectAgent(app, 'codex');
  const codex = detail(app, 'codex');
  const now = codex.getByRole('button', { name: 'Update now' });
  await codex.locator('.upd').click();
  await expect(now).toBeVisible();
  await app.locator('#s-accounts .prv-head h3').first().click();
  await expect(now).toBeHidden();
  await codex.locator('.upd').click();
  await expect(now).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(now).toBeHidden();
  await expect(app.locator('#s-accounts')).toBeVisible();
});

test('update_all: two tools behind show the count, both update to the new versions; a tool not in Accounts is left alone', async ({ app, core }) => {
  const starts = await setup(app, core, { geminiAdded: false });
  await expect(all(app)).toHaveText('Update all (2)', { timeout: POLLED });
  await all(app).click();
  await expect(detail(app, 'claude').locator('.pchip.upd-run')).toHaveText('Updating');
  expect(starts).toHaveLength(2);
  for (const name of ['claude', 'codex']) {
    await selectAgent(app, name);
    await expect(detail(app, name).locator('.psplit-dhead .prv-ver')).toHaveText(NEXT, { timeout: 20_000 });
    await expect(detail(app, name).locator('.upd-meta')).toHaveCount(0);
  }
  expect(log(core).split('\n').filter(Boolean).sort()).toEqual(['claude update', 'codex update']);
});

test('update_all_skips_off: Codex off leaves the count and the run', async ({ app, core }) => {
  const starts = await setup(app, core, { geminiAdded: false });
  await expect(all(app)).toHaveText('Update all (2)', { timeout: POLLED });
  await selectAgent(app, 'codex');
  await detail(app, 'codex').getByRole('switch', { name: 'Use Codex' }).click();
  await expect(all(app)).toHaveText('Update all (1)');
  await all(app).click();
  await selectAgent(app, 'claude');
  await expect(detail(app, 'claude').locator('.psplit-dhead .prv-ver')).toHaveText(NEXT, { timeout: 20_000 });
  expect(starts).toEqual([{ op: 'agent_update_start', tool: 'claude' }]);
  expect(log(core).split('\n').filter(Boolean)).toEqual(['claude update']);
});

test('threat_update_all: the count leaves out a tool whose path proves nothing and one already updating, and neither is started', async ({ app, core }) => {
  const starts = await setup(app, core, { codex: false });
  await selectAgent(app, 'codex');
  await expect(detail(app, 'codex').locator('.upd')).toHaveText(`New version ${NEXT}`);
  await expect(detail(app, 'codex').locator('details.upd-pop')).toHaveCount(0);
  mode(core, 'hang');
  ownerOk(core, { op: 'agent_update_start', tool: 'claude' });
  await selectAgent(app, 'claude');
  await expect(detail(app, 'claude').locator('.pchip.upd-run')).toBeVisible({ timeout: POLLED });
  await expect(all(app)).toHaveText('Update all (1)');
  mode(core, 'same');
  await all(app).click();
  await expect.poll(() => starts).toEqual([{ op: 'agent_update_start', tool: 'gemini' }]);
  await expect.poll(() => log(core).split('\n').filter(Boolean).sort()).toEqual(['claude update', 'npm install -g @google/gemini-cli@latest']);
  ownerOk(core, { op: 'agent_update_cancel', tool: 'claude' });
});

test('update_all_shared_installer: two npm tools run one after the other, and the second is not refused', async ({ app, core }) => {
  await setup(app, core, { opencode: true });
  await expect(all(app)).toHaveText('Update all (4)', { timeout: POLLED });
  await all(app).click();
  await selectAgent(app, 'gemini');
  await expect(detail(app, 'gemini').locator('.pchip.upd-run')).toBeVisible();
  await selectAgent(app, 'opencode');
  await expect(detail(app, 'opencode').locator('.pchip.upd-run')).toBeVisible({ timeout: 20_000 });
  await expect(app.locator('#s-accounts .upd-err')).toHaveCount(0);
  await expect.poll(() => log(core).split('\n').filter((l) => l.startsWith('npm'))).toEqual(['npm install -g @google/gemini-cli@latest', 'npm i -g @opencode/cli@latest']);
});

test('update_ui_screen: the popover and the header in Korean', async ({ app, core }) => {
  await setup(app, core);
  mode(core, 'fail');
  ownerOk(core, { op: 'agent_update_start', tool: 'gemini' });
  await selectAgent(app, 'gemini');
  await expect(detail(app, 'gemini').locator('.upd-st .pchip.bad')).toBeVisible({ timeout: POLLED });
  mode(core, 'hang');
  ownerOk(core, { op: 'agent_update_start', tool: 'claude' });
  await selectAgent(app, 'claude');
  await expect(detail(app, 'claude').locator('.upd-run')).toBeVisible({ timeout: POLLED });
  await app.evaluate(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ ...JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}'), language: 'ko' })));
  await app.reload();
  await goPage(app, 'providers');
  const header = app.locator('#s-accounts .prv-head').getByRole('button', { name: /^모두 업데이트/ });
  await expect(header).toHaveText('모두 업데이트 (2)', { timeout: POLLED });
  await selectAgent(app, 'codex');
  const codex = detail(app, 'codex');
  await codex.locator('.upd').click();
  await expect(codex.getByRole('button', { name: '지금 업데이트' })).toBeVisible();
  await expect(codex.getByRole('button', { name: '명령 복사' })).toBeVisible();
  ownerOk(core, { op: 'agent_update_cancel', tool: 'claude' });
});

test('cask update offers the Homebrew command without starting an update', async ({ app, core }) => {
  const starts = await setup(app, core, { cask: true });
  await selectAgent(app, 'codex');
  const codex = detail(app, 'codex');
  await expect(codex.locator('.upd')).toHaveText(`New version ${NEXT}`);
  await expect(codex.locator('summary.upd')).toBeVisible();
  await codex.locator('.upd').click();
  await expect(codex.locator('.upd-pop').getByText('Installed with Homebrew: run brew upgrade --cask codex')).toBeVisible();
  await expect(codex.getByRole('button', { name: 'Update now' })).toHaveCount(0);
  await codex.getByRole('button', { name: 'Copy command' }).click();
  expect(await clip(app)).toEqual(['brew upgrade --cask codex']);
  expect(starts).toEqual([]);
});
