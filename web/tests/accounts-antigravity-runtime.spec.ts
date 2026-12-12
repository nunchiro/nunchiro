// Antigravity managed runtime install and sign-in model discovery against a real core and a local loopback HTTP server.
// No real network traffic happens: NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST pins the loopback origin and a tiny test archive.
import type { Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { gzipSync } from 'node:zlib';
import { agentsToml, ownerOk, tomlEntry } from './acp-fakes';
import { openRow } from './accounts-rows';
import { REPO, expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const FAKE_RUNTIME_PY = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/acp/fake_runtime.py');
const SIGNIN_AGENT_PY = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/acp/signin_agent.py');

const servers: http.Server[] = [];
test.afterEach(() => {
  for (const s of servers.splice(0)) s.close();
});

/** A `.tar.gz` holding one regular 0755 file, the shape of the pinned runtime archive. */
function tarGz(name: string, data: Buffer): Buffer {
  const head = Buffer.alloc(512);
  head.write(name, 0);
  head.write('0000755\0', 100);
  head.write('0000000\0', 108);
  head.write('0000000\0', 116);
  head.write(`${data.length.toString(8).padStart(11, '0')}\0`, 124);
  head.write('00000000001\0', 136);
  head.fill(' ', 148, 156);
  head.write('0', 156);
  head.write('ustar\x0000', 257);
  const sum = head.reduce((a, b) => a + b, 0);
  head.write(`${sum.toString(8).padStart(6, '0')}\0 `, 148);
  const pad = Buffer.alloc((512 - (data.length % 512)) % 512 + 1024);
  return gzipSync(Buffer.concat([head, data, pad]));
}

function fakeRuntimeArchive() {
  const exe = fs.readFileSync(FAKE_RUNTIME_PY);
  const archive = tarGz('antigravity', exe);
  const sha = (b: Buffer) => createHash('sha256').update(b).digest('hex');
  return { archive, sha256: sha(archive), archiveBytes: archive.length, executableBytes: exe.length, executableSha256: sha(exe) };
}

async function serve(handler: http.RequestListener): Promise<string> {
  const server = http.createServer(handler);
  servers.push(server);
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
}

async function restartWithRuntimeTest(core: Core, origin: string, asset: ReturnType<typeof fakeRuntimeArchive>) {
  core.run(['serve', 'stop'], 10_000);
  core.env.NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST = JSON.stringify({
    asset: {
      origin,
      path: 'runtime.tar.gz',
      sha256: asset.sha256,
      archive_bytes: asset.archiveBytes,
      executable_bytes: asset.executableBytes,
      executable_sha256: asset.executableSha256,
    },
  });
  await core.restart();
}

async function openProviders(app: Page, core: Core) {
  await app.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, core.boot());
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'providers');
}

const card = (app: Page, name: string) => app.locator(`#s-accounts .acct-agent[data-agent="${name}"]`);

test('install runtime: shows version and size, installs, and opens the approval step after success', async ({ app, core }) => {
  const art = fakeRuntimeArchive();
  const origin = await serve((_req, res) => {
    res.writeHead(200, { 'Content-Length': String(art.archive.length) });
    res.end(art.archive);
  });
  await restartWithRuntimeTest(core, origin, art);
  await openProviders(app, core);

  await openRow(app, 'antigravity');
  const agy = card(app, 'antigravity');
  const rt = agy.locator('[data-field="antigravity-runtime"]');
  await expect(rt).toBeVisible({ timeout: 15_000 });
  await expect(rt.locator('[data-field="antigravity-runtime-meta"]')).toContainText('1.5.28');
  await expect(rt.locator('[data-field="antigravity-runtime-meta"]')).toContainText('KB');
  await expect(rt.locator('[data-field="antigravity-runtime-warning"]')).toHaveCount(0);

  await rt.getByRole('button', { name: 'Install runtime' }).click();

  // After success, the entry is written unapproved and the existing approval form appears in place.
  await expect(agy.locator('.psplit-dhead')).toContainText('Needs approval', { timeout: 20_000 });
  await expect(agy.locator('#pv-command')).toHaveValue(/\/antigravity acp --gemini-dir \S+\/providers\/antigravity\/profile --app-data-dir antigravity-acp$/);
  await expect(agy.locator('#pv-command')).toHaveAttribute('readonly', '');
  await agy.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(agy.getByRole('button', { name: 'Approve and add' })).toBeEnabled({ timeout: 15_000 });
  await agy.getByRole('button', { name: 'Approve and add' }).click();
  await expect(agy.locator('.psplit-dhead')).toContainText('Ready', { timeout: 15_000 });
});

test('install runtime: progress bar, cancel, failure text, and retry', async ({ app, core }) => {
  const art = fakeRuntimeArchive();
  let calls = 0;
  const openSockets: http.ServerResponse[] = [];
  const origin = await serve((_req, res) => {
    calls++;
    if (calls === 1) {
      // Hold the first download open so progress bar and Cancel are exercised.
      openSockets.push(res);
      res.writeHead(200, { 'Content-Length': String(art.archive.length) });
      res.write(art.archive.subarray(0, 16));
      return;
    }
    if (calls === 2) {
      res.writeHead(500, { 'Content-Length': '0' });
      res.end();
      return;
    }
    res.writeHead(200, { 'Content-Length': String(art.archive.length) });
    res.end(art.archive);
  });
  await restartWithRuntimeTest(core, origin, art);
  await openProviders(app, core);

  await openRow(app, 'antigravity');
  const agy = card(app, 'antigravity');
  const rt = agy.locator('[data-field="antigravity-runtime"]');
  await expect(rt.getByRole('button', { name: 'Install runtime' })).toBeVisible({ timeout: 15_000 });

  // 1. Start -> progress bar + Cancel -> returns to idle.
  await rt.getByRole('button', { name: 'Install runtime' }).click();
  await expect(rt.getByRole('progressbar')).toBeVisible({ timeout: 10_000 });
  await rt.getByRole('button', { name: 'Cancel' }).click();
  for (const r of openSockets.splice(0)) r.destroy();
  await expect(rt.getByRole('button', { name: 'Install runtime' })).toBeVisible({ timeout: 10_000 });
  await expect(rt.getByRole('progressbar')).toHaveCount(0);

  // 2. Start again -> HTTP 500 -> shows failure alert and Retry button.
  await rt.getByRole('button', { name: 'Install runtime' }).click();
  await expect(rt.locator('[data-field="antigravity-runtime-error"]')).toContainText('Runtime install failed', { timeout: 15_000 });
  const retry = rt.getByRole('button', { name: 'Retry' });
  await expect(retry).toBeVisible();

  // 3. Retry -> succeeds and opens the approval step.
  await retry.click();
  await expect(agy.locator('.psplit-dhead')).toContainText('Needs approval', { timeout: 20_000 });
});

test('install runtime with existing approved CLI: warns before clicking about replacing command, approval, and sign-in', async ({ app, core }) => {
  const art = fakeRuntimeArchive();
  const origin = await serve((_req, res) => {
    res.writeHead(200, { 'Content-Length': String(art.archive.length) });
    res.end(art.archive);
  });
  // Install an approved CLI entry (outside providers/antigravity/runtime/).
  const state = path.join(core.home, 'antigravity.state');
  const cmd = path.join(core.home, 'bin/antigravity-cli');
  fs.writeFileSync(
    cmd,
    `#!/bin/sh\n[ "$1" = --version ] && { echo 'antigravity 1.0.0'; exit 0; }\nexec /usr/bin/python3 ${SIGNIN_AGENT_PY} ${state} methods:google "$@"\n`,
    { mode: 0o700 },
  );
  fs.writeFileSync(agentsToml(core), tomlEntry('antigravity', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'antigravity', hash: ownerOk(core, { op: 'acp_agent_status', name: 'antigravity' }).view.hash });

  await restartWithRuntimeTest(core, origin, art);
  await openProviders(app, core);
  await openRow(app, 'antigravity');

  const rt = card(app, 'antigravity').locator('[data-field="antigravity-runtime"]');
  const warning = rt.locator('[data-field="antigravity-runtime-warning"]');
  await expect(warning).toBeVisible({ timeout: 15_000 });
  await expect(warning).toContainText('replaces the current command');
  await expect(warning).toContainText('new approval');
  await expect(warning).toContainText('signing in again');
});

test('install runtime with existing approved 1.4.1 runtime: marks newer version and shows re-approval warning', async ({ app, core }) => {
  const art = fakeRuntimeArchive();
  const origin = await serve((_req, res) => {
    res.writeHead(200, { 'Content-Length': String(art.archive.length) });
    res.end(art.archive);
  });
  // Seed a recorded 1.4.1 legacy runtime under providers/antigravity/runtime/<hex64>/.
  const rtDir = path.join(core.home, 'providers/antigravity/runtime', 'a'.repeat(64));
  fs.mkdirSync(rtDir, { recursive: true });
  const state = path.join(core.home, 'antigravity-141.state');
  const par = path.join(rtDir, 'agy_acp_server.par');
  const harness = path.join(rtDir, 'localharness_external');
  const parText = `#!/bin/sh\n[ "$1" = --version ] && { echo 'antigravity 1.4.1'; exit 0; }\nexec /usr/bin/python3 ${SIGNIN_AGENT_PY} ${state} methods:google "$@"\n`;
  const harnessText = '#!/bin/sh\n';
  fs.writeFileSync(par, parText, { mode: 0o755 });
  fs.writeFileSync(harness, harnessText, { mode: 0o755 });
  fs.writeFileSync(
    path.join(rtDir, '.install-complete.json'),
    JSON.stringify({
      release_id: '1.4.1',
      version: '1.4.1',
      files: { 'agy_acp_server.par': Buffer.byteLength(parText), localharness_external: Buffer.byteLength(harnessText) },
    }),
  );
  fs.writeFileSync(agentsToml(core), tomlEntry('antigravity', par));
  ownerOk(core, { op: 'acp_agent_grant', name: 'antigravity', hash: ownerOk(core, { op: 'acp_agent_status', name: 'antigravity' }).view.hash });

  await restartWithRuntimeTest(core, origin, art);
  await openProviders(app, core);
  await openRow(app, 'antigravity');

  const rt = card(app, 'antigravity').locator('[data-field="antigravity-runtime"]');
  await expect(rt.locator('[data-field="antigravity-runtime-meta"]')).toContainText('1.4.1 installed', { timeout: 15_000 });
  await expect(rt.locator('[data-field="antigravity-runtime-newer"]')).toContainText('New version 1.5.28');
  const warning = rt.locator('[data-field="antigravity-runtime-warning"]');
  await expect(warning).toBeVisible();
  await expect(warning).toContainText('new approval');
});

test('sign-in model discovery: models and thinking levels appear on the card immediately after sign-in', async ({ app, core }) => {
  const state = path.join(core.home, 'acme.state');
  const cmd = path.join(core.home, 'bin/acme-fake');
  fs.writeFileSync(
    cmd,
    `#!/bin/sh\n[ "$1" = --version ] && { echo 'acme 1.0.0'; exit 0; }\nexec /usr/bin/python3 ${SIGNIN_AGENT_PY} ${state} methods:agent models "$@"\n`,
    { mode: 0o700 },
  );
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });

  await openProviders(app, core);
  await openRow(app, 'acme');
  const row = card(app, 'acme');
  await expect(row).not.toContainText('Gemini 2.5 Pro');
  await row.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(row.locator('[data-detail-section="sign-in"] .psplit-sec-hd')).toContainText('Signed in', { timeout: 15_000 });
  await expect(row).toContainText('Gemini 2.5 Pro', { timeout: 15_000 });
  await expect(row).toContainText('Gemini 2.5 Flash');
});
