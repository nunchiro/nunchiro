// Ticket 391 & PR 1A Commit 6 (§4.10): Settings > Providers split card flows.
// Each flow starts from a visible control; the agents are fakes in the test's bin, never a real login.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import type { Session } from '../src/types';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { stripOnTop, expect, openWindow, REPO, test, type Core } from './fixtures';
import { closeSettings, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

const FIXTURES = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/accounts');
const ID = '0123456789abcdef0123456789abcdef';
const LABEL = 'work';

/** The sign-in fakes: an account folder holding `.logged-in` is signed in. Claude has its own login and one added account. */
function setup(core: Core) {
  const bin = path.join(core.home, 'bin');
  fs.copyFileSync(path.join(FIXTURES, 'signin-fake-claude.sh'), path.join(bin, 'claude'));
  fs.copyFileSync(path.join(FIXTURES, 'signin-fake-codex.sh'), path.join(bin, 'codex'));
  for (const name of ['claude', 'codex']) fs.chmodSync(path.join(bin, name), 0o700);
  const folder = path.join(core.home, 'accounts/claude', ID);
  fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(folder, '.logged-in'), '');
  fs.writeFileSync(path.join(core.home, 'accounts.toml'), `version = 1\n\n[[accounts]]\nagent = "claude"\nid = "${ID}"\nlabel = "${LABEL}"\n`);
}
async function providers(app: Page) {
  await openSettings(app);
  await goPage(app, 'Providers');
  await expect(app.locator('.settings .phd h1')).toHaveText('Providers');
}
async function newTab(app: Page) {
  await app.keyboard.press('Meta+KeyK');
  await app.getByRole('dialog', { name: 'Command palette' }).locator('[data-command="session.new"]').click();
  const dlg = app.getByRole('dialog', { name: 'New tab' });
  await expect(dlg).toBeVisible();
  return dlg;
}
const selectAgent = async (app: Page, id: string) => {
  const back = app.locator('#s-accounts .psplit-back');
  if (await back.isVisible()) await back.click();
  await app.locator(`#s-accounts [role="listbox"] [role="option"][data-agent="${id}"]`).click();
};
const defaultSelect = (app: Page) => app.locator('[data-row="newDefaultAgent"] select');
const options = (app: Page) => defaultSelect(app).locator('option').allTextContents();
const feature = (app: Page, key: string) => app.evaluate((k) => JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features?.[k], key);
const snap = (core: Core) => core.cli('snapshot', '--json').sessions as Session[];

test('providers: the Claude detail has its sections in order, and setting a default account starts the next session', async ({ app, core }) => {
  setup(core);
  core.shell(core.project('alpha'), 'main');
  await openWindow(app);
  await providers(app);
  await selectAgent(app, 'claude');
  const detail = app.locator('#s-accounts [data-agent-detail="claude"]');
  await expect(detail.locator('.psplit-sec-hd h3')).toHaveText(['Accounts', 'Models', 'Permission', 'Version', 'Command']);
  await expect(detail.locator('.acct-card')).toHaveCount(2);
  const workRow = detail.locator(`.acct-card[data-account="${ID}"]`);
  await workRow.locator('.acct-more > summary').click();
  await workRow.getByRole('button', { name: 'Set as default' }).click();
  await expect(workRow).toContainText('Default');
  await closeSettings(app);
  const dlg = await newTab(app);
  const first = dlg.getByRole('option', { name: /^Claude/ }).first();
  await expect(first).toContainText(`Claude · ${LABEL}`, { timeout: 15_000 });
  await first.click();
  await expect.poll(() => snap(core).filter((s) => s.kind === 'claude').map((s) => s.account)).toEqual([LABEL]);
});

test('providers: turning Codex off in its detail header takes it out of Default agent and New tab; on brings it back', async ({ app, core }) => {
  setup(core);
  core.shell(core.project('alpha'), 'main');
  await openWindow(app);
  await providers(app);
  await expect.poll(() => options(app)).toEqual(['Last used', 'Claude', 'Codex', 'Plain shell']);
  await selectAgent(app, 'codex');
  const use = app.locator('#s-accounts [data-agent-detail="codex"]').getByRole('switch', { name: 'Use Codex' });
  await use.click();
  await expect(app.locator('#s-accounts [role="option"][data-agent="codex"]')).toContainText('Off');
  await expect.poll(() => options(app)).toEqual(['Last used', 'Claude', 'Plain shell']);
  await closeSettings(app);
  let dlg = await newTab(app);
  await expect(dlg.getByRole('option', { name: /^Codex/ })).toHaveCount(0);
  await app.keyboard.press('Escape');
  await providers(app);
  await selectAgent(app, 'codex');
  await use.click();
  await expect.poll(() => options(app)).toEqual(['Last used', 'Claude', 'Codex', 'Plain shell']);
  await closeSettings(app);
  dlg = await newTab(app);
  await expect(dlg.getByRole('option', { name: /^Codex/ })).toHaveCount(1);
});

for (const [stored, shown] of [['terminal', 'Plain shell'], ['acp:gone', 'acp:gone (Not ready)']] as const) {
  test(`providers: a stored default agent "${stored}" shows as ${shown} and opening the page never rewrites it`, async ({ app, core }) => {
    core.shell(core.project('alpha'), 'main');
    await openWindow(app);
    await app.evaluate((v) => {
      const key = 'nunchiro.settings.v1';
      const s = JSON.parse(localStorage.getItem(key) ?? '{}');
      localStorage.setItem(key, JSON.stringify({ ...s, features: { ...s.features, 'onboarding.default_agent': v } }));
    }, stored);
    await app.reload();
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    await providers(app);
    expect(await feature(app, 'onboarding.default_agent')).toBe(stored);
    await expect(defaultSelect(app)).toHaveValue(stored);
    await expect(defaultSelect(app).locator('option:checked')).toHaveText(shown);
    await app.waitForTimeout(500);
    expect(await feature(app, 'onboarding.default_agent')).toBe(stored);
  });
}

test('usage: searching "Codex resets" and pressing Enter opens Usage Limits and focuses the reset switch', async ({ app, core }) => {
  setup(core);
  core.shell(core.project('alpha'), 'main');
  await openWindow(app);
  await openSettings(app);
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('Codex resets');
  await search.press('Enter');
  await expect(app.locator('#s-usage [data-usage-modes] [role="tab"][data-mode="limits"]')).toHaveAttribute('aria-selected', 'true');
  await expect(app.getByRole('switch', { name: 'Show Codex resets' })).toBeFocused();
});

test('providers: the AGENTS event with a name opens Providers with that agent selected', async ({ app, core }) => {
  setup(core);
  core.shell(core.project('alpha'), 'main');
  await openWindow(app);
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:agents', { detail: { name: 'codex' } })));
  await expect(app.locator('.settings .phd h1')).toHaveText('Providers');
  await expect(app.locator('#s-accounts [role="option"][data-agent="codex"]')).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('#s-accounts [data-agent-detail="codex"]')).toBeVisible();
  await expect(app.locator('#s-accounts [data-agent-detail="claude"]')).toHaveCount(0);
});

const LONG = 'my-agent-with-a-very-long-name-for-the-head';
for (const scheme of ['light', 'dark'] as const) {
  for (const width of [1440, 900]) {
    test(`providers: split detail header stays single-line with no overlap (${scheme}, ${width} px)`, async ({ app, core }) => {
      setup(core);
      const cmd = fakeAcp(core, LONG, '1.4.0');
      fs.writeFileSync(agentsToml(core), tomlEntry(LONG, cmd, [], ['MY_AGENT_TOKEN']));
      const view = ownerOk(core, { op: 'acp_agent_status', name: LONG }).view;
      ownerOk(core, { op: 'acp_agent_grant', name: LONG, hash: view.hash });
      core.shell(core.project('alpha'), 'main');
      await app.setViewportSize({ width, height: 900 });
      await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
      await openWindow(app);
      await providers(app);
      // 4 agents (Claude, Codex, Antigravity, LONG) + Add agent = 5 options.
      await expect(app.locator('#s-accounts [role="listbox"] [role="option"]')).toHaveCount(5, { timeout: 15_000 });
      for (const id of ['claude', 'codex', LONG]) {
        await selectAgent(app, id);
        const head = app.locator(`#s-accounts [data-agent-detail="${id}"] .psplit-dhead`);
        await expect(head).toBeVisible();
        if (id === LONG) await expect(head.locator('.prv-ver')).toHaveText('1.4.0');
        const bad = await head.evaluate((h) => {
          const out: string[] = [];
          const box = h.getBoundingClientRect();
          if (box.height > 72) out.push(`height ${box.height}px`);
          const kids = [...h.children].map((k) => k.getBoundingClientRect()).filter((r) => r.width > 0);
          for (let i = 1; i < kids.length; i++) if (kids[i].left < kids[i - 1].right - 0.5) out.push(`cell ${i} overlaps cell ${i - 1}`);
          if (box.right < kids[kids.length - 1].right - 0.5) out.push('runs past header');
          return out;
        });
        expect(bad, `${id} header`).toEqual([]);
      }
    });
  }
}

const UPDATE_FAKE = path.join(FIXTURES, 'update-fake.sh');
const registries: http.Server[] = [];
test.afterEach(() => {
  for (const s of registries.splice(0)) s.close();
});
async function updates(core: Core) {
  const latest: Record<string, string> = { '@anthropic-ai/claude-code': '2.1.320', '@openai/codex': '0.162.0', '@opencode/cli': '2.3.0' };
  const server = http.createServer((req, res) => {
    const version = latest[(req.url ?? '').replace(/^\/|\/latest$/g, '')];
    res.writeHead(version ? 200 : 404, { 'Content-Type': 'application/json' });
    res.end(version ? JSON.stringify({ version }) : '');
  });
  registries.push(server);
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  const user = core.env.HOME!;
  const bin = path.join(core.home, 'bin');
  for (const [name, v] of [['claude', '2.1.319 (Claude Code)'], ['codex', 'codex-cli 0.161.0'], ['opencode', '2.2.5']]) fs.writeFileSync(path.join(user, `fake-version-${name}`), `${v}\n`);
  const link = (real: string, name: string) => {
    fs.mkdirSync(path.dirname(real), { recursive: true });
    fs.copyFileSync(UPDATE_FAKE, real);
    fs.chmodSync(real, 0o700);
    fs.rmSync(path.join(bin, name), { force: true });
    fs.symlinkSync(real, path.join(bin, name));
  };
  link(path.join(user, '.local/share/claude/versions/2.1.319'), 'claude');
  link(path.join(user, '.codex/packages/standalone/codex'), 'codex');
  link(path.join(user, 'npm/lib/node_modules/@opencode/cli/cli.js'), 'opencode');
  fs.mkdirSync(path.join(user, 'npm/bin'), { recursive: true });
  fs.copyFileSync(UPDATE_FAKE, path.join(user, 'npm/bin/npm'));
  fs.chmodSync(path.join(user, 'npm/bin/npm'), 0o700);
  fs.writeFileSync(agentsToml(core), tomlEntry('opencode', path.join(bin, 'opencode')));
  core.run(['serve', 'stop'], 10_000);
  core.env.NUNCHIRO_UPDATE_REGISTRY = `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
  await core.restart();
  ownerOk(core, { op: 'acp_agent_grant', name: 'opencode', hash: ownerOk(core, { op: 'acp_agent_status', name: 'opencode' }).view.hash });
}
for (const scheme of ['light', 'dark'] as const) {
  for (const width of [1440, 900]) {
    test(`providers: with a New version mark, detail headers stay clean and version whole (${scheme}, ${width} px)`, async ({ app, core }) => {
      await updates(core);
      await app.setViewportSize({ width, height: 900 });
      await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
      await app.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
      await openWindow(app);
      await providers(app);
      for (const [id, ver] of [['claude', '2.1.319'], ['codex', '0.161.0'], ['opencode', '2.2.5']] as const) {
        await selectAgent(app, id);
        const head = app.locator(`#s-accounts [data-agent-detail="${id}"] .psplit-dhead`);
        await expect(head.locator('.psplit-dsub .upd')).toBeVisible({ timeout: 15_000 });
        await expect(head.locator('.prv-ver')).toHaveText(ver);
        const bad = await head.evaluate((h) => {
          const out: string[] = [];
          const cells = [...h.children].filter((k) => k.getBoundingClientRect().width > 0);
          for (let i = 1; i < cells.length; i++) if (cells[i].getBoundingClientRect().left < cells[i - 1].getBoundingClientRect().right - 0.5) out.push(`cell ${i - 1} overlaps cell ${i}`);
          for (const v of h.querySelectorAll('.prv-ver')) if ((v as HTMLElement).scrollWidth > (v as HTMLElement).clientWidth + 0.5) out.push('version cut');
          return out;
        });
        expect(bad, `${id} update header`).toEqual([]);
      }
    });
  }
}
