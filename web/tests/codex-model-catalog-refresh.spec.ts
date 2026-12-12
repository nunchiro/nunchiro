// Automatic Codex model catalog refresh: newly added models in models_cache.json (e.g. gpt-6.3-astra with
// persistent effort) appear in Settings > Providers, Team, and Picker without reloading the window,
// concurrent reads coalesce, unchanged lists avoid redundant notifications, and ProviderSplit refreshes after updates.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import type { CoreClient } from '../src/api';
import {
  CODEX_MODELS,
  effortLabel,
  efforts,
  modelsRead,
  readCodexModels,
  setCodexModels,
  subscribeModels,
  watchCodexModels,
} from '../src/picker/catalog';
import { NEW_DEFAULTS } from '../src/settings/agents/newDefaults';
import { currentFeature, publishFeatures } from '../src/settings/useFeatureSetting';
import { REPO, expect, openWindow, test, type Core } from './fixtures';
import { closeSettings, openLevels, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const FIXTURES = path.join(REPO, 'crates/nunchiro/tests/fixtures');
const UPDATE_FAKE = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/accounts/update-fake.sh');
const servers: http.Server[] = [];
test.afterEach(() => {
  for (const s of servers.splice(0)) s.close();
});

type CacheModel = { slug: string; display_name: string; efforts: string[]; priority: number };

function writeCodexCache(core: Core, list: CacheModel[]) {
  const dir = path.join(core.home, 'codex-home');
  fs.mkdirSync(dir, { recursive: true });
  const cachePath = path.join(dir, 'models_cache.json');
  const models = list.map((m) => ({
    slug: m.slug,
    display_name: m.display_name,
    supported_reasoning_levels: m.efforts.map((effort) => ({ effort, description: 'd' })),
    visibility: 'list',
    priority: m.priority,
  }));
  fs.writeFileSync(
    cachePath,
    JSON.stringify({ fetched_at: new Date().toISOString(), client_version: '0.172.0', models }),
  );
  // Bump mtime explicitly so fast writes within the same filesystem tick invalidate core's (path, mtime, size) cache.
  const future = new Date(Date.now() + 2_000);
  fs.utimesSync(cachePath, future, future);
}

const INITIAL_MODELS: CacheModel[] = [
  { slug: 'gpt-6.2-sol', display_name: 'GPT-6.2 Sol', efforts: ['low', 'medium', 'high', 'ultra'], priority: 0 },
];

const UPDATED_MODELS: CacheModel[] = [
  {
    slug: 'gpt-6.3-astra',
    display_name: 'GPT-6.3-Astra',
    efforts: ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'],
    priority: 0,
  },
  ...INITIAL_MODELS.map((m, i) => ({ ...m, priority: i + 1 })),
];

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

test('catalog unit: concurrent readCodexModels calls coalesce and unchanged responses do not notify subscribers', async () => {
  type Row = { value: string; label: string; efforts: string[] };
  let calls = 0;
  let resolveCurrent: ((v: { codex: Row[] }) => void) | null = null;
  const mockCore = {
    request: (req: { op: string }) => {
      if (req.op !== 'agent_models') return Promise.resolve({});
      calls++;
      return new Promise<{ codex: Row[] }>((resolve) => {
        resolveCurrent = resolve;
      });
    },
  } as unknown as CoreClient;

  setCodexModels([]);
  let notifications = 0;
  const unsub = subscribeModels(() => notifications++);

  try {
    // Two concurrent calls on the same tick should share one RPC.
    readCodexModels(mockCore, true);
    readCodexModels(mockCore, true);
    expect(calls).toBe(1);

    const initial: Row[] = [{ value: 'gpt-6.2-sol', label: 'GPT-6.2 Sol', efforts: ['low', 'high'] }];
    resolveCurrent!({ codex: initial });
    await Promise.resolve();
    await Promise.resolve();

    expect(CODEX_MODELS).toEqual(initial);
    expect(notifications).toBe(1);
    const readAfterInitial = modelsRead();

    // A refresh returning identical rows must not bump modelsRead or notify subscribers.
    readCodexModels(mockCore, true);
    expect(calls).toBe(2);
    resolveCurrent!({ codex: [{ value: 'gpt-6.2-sol', label: 'GPT-6.2 Sol', efforts: ['low', 'high'] }] });
    await Promise.resolve();
    await Promise.resolve();

    expect(notifications).toBe(1);
    expect(modelsRead()).toBe(readAfterInitial);

    // A refresh returning a newly added model with persistent effort updates catalog and notifies once.
    const next: Row[] = [
      { value: 'gpt-6.3-astra', label: 'GPT-6.3-Astra', efforts: ['low', 'medium', 'high', 'persistent'] },
      ...initial,
    ];
    readCodexModels(mockCore, true);
    expect(calls).toBe(3);
    resolveCurrent!({ codex: next });
    await Promise.resolve();
    await Promise.resolve();

    expect(CODEX_MODELS).toEqual(next);
    expect(notifications).toBe(2);
    expect(modelsRead()).toBe(readAfterInitial + 1);
    expect(efforts('codex', 'gpt-6.3-astra').map((o) => o.label)).toContain('persistent');
    expect(effortLabel('codex', 'gpt-6.3-astra', 'persistent')).toBe('persistent');

    // Stored new-session defaults preserve lowercase dynamic efforts like persistent.
    publishFeatures({ [NEW_DEFAULTS]: { all: { codex: { model: 'gpt-6.3-astra', effort: 'persistent' } }, projects: {} } }, () => {}, false);
    expect(currentFeature(NEW_DEFAULTS).all.codex).toEqual({ model: 'gpt-6.3-astra', effort: 'persistent' });
    publishFeatures({}, () => {}, false);
  } finally {
    unsub();
  }
});

test('catalog unit: watchCodexModels refreshes on focus/visibility regain, throttles, ignores hidden/inactive core, and cleans up', async () => {
  type Listener = () => void;
  const winListeners = new Map<string, Set<Listener>>();
  const docListeners = new Map<string, Set<Listener>>();
  let visibilityState: DocumentVisibilityState = 'visible';
  const add = (map: Map<string, Set<Listener>>, type: string, fn: Listener) => {
    const set = map.get(type) ?? new Set<Listener>();
    set.add(fn);
    map.set(type, set);
  };
  const del = (map: Map<string, Set<Listener>>, type: string, fn: Listener) => map.get(type)?.delete(fn);
  const fire = (map: Map<string, Set<Listener>>, type: string) => map.get(type)?.forEach((fn) => fn());

  const win = {
    addEventListener: (type: string, fn: Listener) => add(winListeners, type, fn),
    removeEventListener: (type: string, fn: Listener) => del(winListeners, type, fn),
  };
  const doc = {
    get visibilityState() {
      return visibilityState;
    },
    addEventListener: (type: string, fn: Listener) => add(docListeners, type, fn),
    removeEventListener: (type: string, fn: Listener) => del(docListeners, type, fn),
  };

  let callsA = 0;
  const coreA = {
    request: () => {
      callsA++;
      return Promise.resolve({ codex: [{ value: 'gpt-6.3-astra', label: 'GPT-6.3-Astra', efforts: ['low', 'persistent'] }] });
    },
  } as unknown as CoreClient;
  const coreB = {
    request: () => Promise.resolve({ codex: [] }),
  } as unknown as CoreClient;

  let clock = 10_000;
  // Activate coreA as codexFor.
  readCodexModels(coreA, true);
  await Promise.resolve();
  await Promise.resolve();
  expect(callsA).toBe(1);

  const stop = watchCodexModels(coreA, { minIntervalMs: 10_000, now: () => clock, win, doc });
  expect(winListeners.get('focus')?.size).toBe(1);
  expect(docListeners.get('visibilitychange')?.size).toBe(1);

  // Within 10s throttle window: focus does not fire.
  clock += 5_000;
  fire(winListeners, 'focus');
  await Promise.resolve();
  expect(callsA).toBe(1);

  // Hidden document: visibilitychange does not fire even after 10s.
  clock += 6_000;
  visibilityState = 'hidden';
  fire(docListeners, 'visibilitychange');
  await Promise.resolve();
  expect(callsA).toBe(1);

  // Regaining visibility when visible & past 10s triggers one refresh; immediate focus right after is throttled.
  visibilityState = 'visible';
  fire(docListeners, 'visibilitychange');
  fire(winListeners, 'focus');
  await Promise.resolve();
  await Promise.resolve();
  expect(callsA).toBe(2);

  // Switching active core to coreB suppresses coreA's watcher.
  readCodexModels(coreB, true);
  await Promise.resolve();
  await Promise.resolve();
  clock += 15_000;
  fire(winListeners, 'focus');
  await Promise.resolve();
  expect(callsA).toBe(2);

  // Cleanup removes listeners completely (no leaks).
  stop();
  expect(winListeners.get('focus')?.size ?? 0).toBe(0);
  expect(docListeners.get('visibilitychange')?.size ?? 0).toBe(0);
});

test('providers and team pick up newly added Codex model without window reload and coalesce concurrent mounts', async ({
  app,
  core,
}) => {
  fs.copyFileSync(path.join(FIXTURES, 'codex-picker'), path.join(core.home, 'bin/codex'));
  writeCodexCache(core, INITIAL_MODELS);
  core.cli('session', 'start', '--kind', 'codex', '--project', core.project('demo'), '--label', 'codex', '--model', 'gpt-6.2-sol');

  let agentModelsSent = 0;
  app.on('websocket', (ws) =>
    ws.on('framesent', ({ payload }) => {
      if (typeof payload === 'string' && payload.includes('"op":"agent_models"')) agentModelsSent++;
    }),
  );

  await openWindow(app);
  // Initial load from Picker's useCustomModels(core, open) establishes codexFor === core with only gpt-6.2-sol.
  await expect(app.locator('[data-picker="model"]')).toHaveText('Codex · GPT-6.2 Sol');
  await expect.poll(() => agentModelsSent).toBeGreaterThanOrEqual(1);

  // Now Codex writes a new model (gpt-6.3-astra with persistent effort) into models_cache.json.
  writeCodexCache(core, UPDATED_MODELS);

  // Open Settings > Providers WITHOUT reloading the window.
  await openSettings(app);
  await goPage(app, 'Providers');
  await expect(app.locator('.settings .phd h1')).toHaveText('Providers');

  const agentSelect = app.locator('[data-row="newDefaultAgent"] select');
  const modelSelect = app.locator('[data-row="newDefaultModel"] select');
  await agentSelect.selectOption('codex');

  // NewSessionsCard model select picks up GPT-6.3-Astra immediately.
  await expect.poll(() => modelSelect.locator('option').allTextContents()).toContain('GPT-6.3-Astra');

  // Selecting GPT-6.3-Astra surfaces its persistent effort cleanly and persists it.
  await modelSelect.selectOption('gpt-6.3-astra');
  const effortSelect = app.locator('[data-row="newDefaultEffort"] select');
  await expect.poll(() => effortSelect.locator('option').allTextContents()).toContain('persistent');
  await effortSelect.selectOption('persistent');
  await expect
    .poll(() =>
      app.evaluate(
        () =>
          JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features?.['agents.new_session_defaults']?.all
            ?.codex,
      ),
    )
    .toEqual({ model: 'gpt-6.3-astra', effort: 'persistent' });

  // ProviderSplit's Codex Models section also shows GPT-6.3-Astra without reload.
  await app.locator('#s-accounts [role="listbox"] [role="option"][data-agent="codex"]').click();
  await expect(app.locator('#s-accounts [data-agent-detail="codex"] [data-detail-section="models"]')).toContainText(
    'GPT-6.3-Astra',
  );

  // Opening Team Levels and clicking Edit mounts multiple MatePicks simultaneously; they must coalesce into one RPC.
  const fold = await openLevels(app);
  const sentBeforeTeamEdit = agentModelsSent;
  await fold.getByRole('button', { name: 'Edit' }).click();
  await expect(fold.locator('[data-row="level:codex"]')).toContainText('GPT-6.3-Astra');
  await expect.poll(() => agentModelsSent - sentBeforeTeamEdit).toBe(1);

  // Close modals and open the Picker menu: GPT-6.3-Astra renders cleanly.
  await app.locator('.ovl .ovl-x, .ovl .sclose').first().click();
  await closeSettings(app);
  await app.locator('[data-picker="model"]').click();
  await expect(app.locator('[data-menu="model"]').getByRole('menuitemradio', { name: 'GPT-6.3-Astra' })).toBeVisible();
});

test('ProviderSplit update completion triggers agent_models refresh and updates Codex models list live', async ({
  app,
  core,
}) => {
  const user = core.env.HOME!;
  const bin = path.join(core.home, 'bin');
  const write = (name: string, text: string) => fs.writeFileSync(path.join(user, name), `${text}\n`);
  const NEXT = '0.173.0';
  write('fake-version', '1.2.0');
  write('fake-version-claude', '2.1.319 (Claude Code)');
  write('fake-version-codex', 'codex-cli 0.161.0');
  write('fake-next-version', NEXT);

  const link = (real: string, name: string) => {
    install(UPDATE_FAKE, real);
    fs.rmSync(path.join(bin, name), { force: true });
    fs.symlinkSync(real, path.join(bin, name));
  };
  link(path.join(user, '.local/share/claude/versions/2.1.319'), 'claude');
  link(path.join(user, '.codex/packages/standalone/codex'), 'codex');
  writeCodexCache(core, INITIAL_MODELS);

  core.run(['serve', 'stop'], 10_000);
  core.env.NUNCHIRO_UPDATE_REGISTRY = await registry({
    '@anthropic-ai/claude-code': '2.1.319',
    '@openai/codex': NEXT,
  });
  await core.restart();

  let agentModelsSent = 0;
  app.on('websocket', (ws) =>
    ws.on('framesent', ({ payload }) => {
      if (typeof payload === 'string' && payload.includes('"op":"agent_models"')) agentModelsSent++;
    }),
  );

  await app.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, core.boot());
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Providers');
  const selectAgent = (p: Page, name: string) =>
    p.locator(`#s-accounts [role="listbox"] [role="option"][data-agent="${name}"]`).click();
  const detail = (p: Page, name: string) => p.locator(`#s-accounts [data-agent-detail="${name}"]`);

  await selectAgent(app, 'codex');
  const codex = detail(app, 'codex');
  await expect(codex.locator('[data-detail-section="models"]')).toContainText('GPT-6.2 Sol');
  await expect(codex.locator('[data-detail-section="models"]')).not.toContainText('GPT-6.3-Astra');

  // Wait for update badge to appear, then update models_cache.json as the upgraded Codex would on disk.
  await expect(codex.locator('.upd')).toBeVisible({ timeout: 10_000 });
  const sentBeforeUpdate = agentModelsSent;
  writeCodexCache(core, UPDATED_MODELS);

  await codex.locator('.upd').click();
  await codex.getByRole('button', { name: 'Update now' }).click();
  await expect(codex.locator('.psplit-dhead .prv-ver')).toHaveText(NEXT, { timeout: 20_000 });

  // ProviderSplit must trigger a fresh agent_models read upon update completion and show GPT-6.3-Astra live.
  await expect.poll(() => agentModelsSent).toBeGreaterThan(sentBeforeUpdate);
  await expect(codex.locator('[data-detail-section="models"]')).toContainText('GPT-6.3-Astra');
});
