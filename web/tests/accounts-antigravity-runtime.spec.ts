// Antigravity managed runtime install and sign-in model discovery against a real core and a local loopback HTTP server.
// No real network traffic happens: NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST pins the loopback origin and a tiny test archive.
import type { Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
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

function crc32(buf: Buffer): number {
  let crc = 0xffffffff;
  for (const b of buf) {
    crc ^= b;
    for (let i = 0; i < 8; i++) crc = crc & 1 ? (crc >>> 1) ^ 0xedb88320 : crc >>> 1;
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function buildZip(entries: [string, Buffer][]): Buffer {
  const locals: Buffer[] = [];
  const centrals: Buffer[] = [];
  let offset = 0;
  for (const [name, data] of entries) {
    const nb = Buffer.from(name, 'utf8');
    const crc = crc32(data);
    const local = Buffer.alloc(30 + nb.length);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nb.length, 26);
    nb.copy(local, 30);
    locals.push(local, data);

    const central = Buffer.alloc(46 + nb.length);
    central.writeUInt32LE(0x02014b50, 0);
    central.writeUInt16LE(0x031e, 4);
    central.writeUInt16LE(20, 6);
    central.writeUInt32LE(crc, 16);
    central.writeUInt32LE(data.length, 20);
    central.writeUInt32LE(data.length, 24);
    central.writeUInt16LE(nb.length, 28);
    central.writeUInt32LE((0o100755 << 16) >>> 0, 38);
    central.writeUInt32LE(offset, 42);
    nb.copy(central, 46);
    centrals.push(central);
    offset += local.length + data.length;
  }
  const cd = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cd, eocd]);
}

function fakeRuntimeZip() {
  const server = fs.readFileSync(FAKE_RUNTIME_PY);
  const harness = Buffer.from('#!/bin/sh\nexit 0\n', 'utf8');
  const zip = buildZip([
    ['agy_acp_server.par', server],
    ['localharness_external', harness],
  ]);
  const sha256 = createHash('sha256').update(zip).digest('hex');
  return { zip, sha256, archiveBytes: zip.length, serverBytes: server.length, harnessBytes: harness.length };
}

async function serve(handler: http.RequestListener): Promise<string> {
  const server = http.createServer(handler);
  servers.push(server);
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
}

async function restartWithRuntimeTest(core: Core, origin: string, asset: { sha256: string; archiveBytes: number; serverBytes: number; harnessBytes: number }) {
  core.run(['serve', 'stop'], 10_000);
  core.env.NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST = JSON.stringify({
    asset: {
      origin,
      path: 'runtime.zip',
      sha256: asset.sha256,
      archive_bytes: asset.archiveBytes,
      server_bytes: asset.serverBytes,
      harness_bytes: asset.harnessBytes,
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
  const art = fakeRuntimeZip();
  const origin = await serve((_req, res) => {
    res.writeHead(200, { 'Content-Length': String(art.zip.length) });
    res.end(art.zip);
  });
  await restartWithRuntimeTest(core, origin, art);
  await openProviders(app, core);

  await openRow(app, 'antigravity');
  const agy = card(app, 'antigravity');
  const rt = agy.locator('[data-field="antigravity-runtime"]');
  await expect(rt).toBeVisible({ timeout: 15_000 });
  await expect(rt.locator('[data-field="antigravity-runtime-meta"]')).toContainText('1.4.1');
  await expect(rt.locator('[data-field="antigravity-runtime-meta"]')).toContainText('KB');
  await expect(rt.locator('[data-field="antigravity-runtime-warning"]')).toHaveCount(0);

  await rt.getByRole('button', { name: 'Install runtime' }).click();

  // After success, the entry is written unapproved and the existing approval form appears in place.
  await expect(agy.locator('.psplit-dhead')).toContainText('Needs approval', { timeout: 20_000 });
  await expect(agy.locator('#pv-command')).toHaveValue(/agy_acp_server\.par$/);
  await expect(agy.locator('#pv-command')).toHaveAttribute('readonly', '');
  await agy.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(agy.getByRole('button', { name: 'Approve and add' })).toBeEnabled({ timeout: 15_000 });
  await agy.getByRole('button', { name: 'Approve and add' }).click();
  await expect(agy.locator('.psplit-dhead')).toContainText('Ready', { timeout: 15_000 });
});

test('install runtime: progress bar, cancel, failure text, and retry', async ({ app, core }) => {
  const art = fakeRuntimeZip();
  let calls = 0;
  const openSockets: http.ServerResponse[] = [];
  const origin = await serve((_req, res) => {
    calls++;
    if (calls === 1) {
      // Hold the first download open so progress bar and Cancel are exercised.
      openSockets.push(res);
      res.writeHead(200, { 'Content-Length': String(art.zip.length) });
      res.write(art.zip.subarray(0, 16));
      return;
    }
    if (calls === 2) {
      res.writeHead(500, { 'Content-Length': '0' });
      res.end();
      return;
    }
    res.writeHead(200, { 'Content-Length': String(art.zip.length) });
    res.end(art.zip);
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
  const art = fakeRuntimeZip();
  const origin = await serve((_req, res) => {
    res.writeHead(200, { 'Content-Length': String(art.zip.length) });
    res.end(art.zip);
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
