// Settings text fields under an input method, and the edge states of a few Settings pages. WebKit sends the Enter that
// commits a syllable, and the Escape that drops one, with `isComposing` false and keyCode 229: neither may reach the field's
// own action or close Settings. Playwright has no IME driver for WebKit, so the key is made here with that keyCode.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { localProject, mockMachines, openRow, row as machineRow } from './machines-mock';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

type Req = { op: string; [k: string]: unknown };
/** Every request the window sends over its socket (a routed socket is read through its own mock instead). */
function record(app: Page) {
  const sent: Req[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', (f) => {
      const r = (JSON.parse(String(f.payload)) as { request?: Req }).request;
      if (r) sent.push(r);
    }),
  );
  return sent;
}
const sentWith = (sent: Req[], text: string) => () => sent.some((r) => JSON.stringify(r).includes(text));

/** A keydown as the IME's own: true when the field refused the browser's default step (a form's submit). */
const ime = (field: Locator, key: 'Enter' | 'Escape') =>
  field.evaluate((el, key) => {
    const e = new KeyboardEvent('keydown', { key, keyCode: 229, bubbles: true, cancelable: true });
    el.dispatchEvent(e);
    return e.defaultPrevented;
  }, key);
const dialog = (app: Page) => app.getByRole('dialog', { name: 'Settings' });
/** The modal closes a tick after the key (chrome/Overlay.tsx), so a check made at once would pass either way. */
const settle = (app: Page) => app.waitForTimeout(150);

/** The IME's Enter and Escape leave the field as it was; a plain Enter still commits. */
async function held(app: Page, field: Locator, text: string, committed: () => boolean | Promise<boolean>) {
  await field.fill(text);
  await ime(field, 'Enter');
  await settle(app);
  expect(await committed(), 'the IME Enter committed').toBe(false);
  await expect(field).toBeFocused();
  await ime(field, 'Escape');
  await settle(app);
  await expect(dialog(app)).toBeVisible();
  await expect(field).toBeFocused();
  await expect(field).toHaveValue(text);
  await field.press('Enter');
  await expect.poll(committed).toBe(true);
}

async function open(app: Page, page: string) {
  await openSettings(app);
  await goPage(app, page);
}

test('git fields hold the IME Enter and Escape', async ({ app, core }) => {
  const sent = record(app);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await open(app, 'git');
  await held(app, app.locator('[data-setting="branchPrefix"]'), 'zzime/', sentWith(sent, 'zzime/'));
  await held(app, app.locator('[data-setting="worktreeRoot"]'), '.zzime-trees', sentWith(sent, '.zzime-trees'));
});

test('shell environment fields hold the IME Enter and Escape', async ({ app }) => {
  const sent = record(app);
  await openWindow(app);
  await open(app, 'Providers');
  await held(app, app.locator('[data-setting="envKeepSecrets"]'), 'ZZIME_KEY', sentWith(sent, 'ZZIME_KEY'));
  await app.locator('[data-setting="envInheritShell"]').click();
  await held(app, app.locator('[data-setting="envNames"]'), 'ZZIME_NAME', sentWith(sent, 'ZZIME_NAME'));
});

test('a plugin setting holds the IME Enter and Escape', async ({ app, core }) => {
  const sent = record(app);
  const from = path.resolve(import.meta.dirname, '../../docs/api/examples/plugins/quiet-hours');
  const to = path.join(core.home, 'plugins/quiet-hours');
  fs.mkdirSync(to, { recursive: true });
  for (const f of fs.readdirSync(from)) fs.copyFileSync(path.join(from, f), path.join(to, f));
  await openWindow(app);
  await open(app, 'plugins');
  const plugin = app.locator('.plg[data-plugin="quiet-hours"]');
  await plugin.getByRole('button', { name: 'Review Quiet hours' }).click();
  await app.locator('.ps').getByRole('button', { name: 'Allow read only' }).click();
  // The closing sheet gives the focus back: a field filled before that would lose it and save on blur.
  await expect(app.locator('.ps')).toHaveCount(0);
  await expect(plugin).toContainText('Approved');
  await held(app, plugin.getByLabel('Quiet hours: Quiet from'), '21:45', sentWith(sent, '21:45'));
});

test('the home page field holds the IME Enter and Escape', async ({ app }) => {
  const sent = record(app);
  await openWindow(app);
  await open(app, 'inapp-browser');
  await held(app, app.locator('[data-setting="browserHome"]'), 'zzime.example', sentWith(sent, 'zzime.example'));
});

test('profile name fields hold the IME Enter and Escape', async ({ app, core }) => {
  const names = () => {
    try {
      const list = (JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features?.['browser.profiles']?.list ?? []) as { name: string }[];
      return list.map((p) => p.name);
    } catch {
      return [];
    }
  };
  await openWindow(app);
  await open(app, 'inapp-browser');
  const section = app.getByRole('region', { name: 'Browser profiles' });
  await section.getByRole('button', { name: 'Add profile' }).click();
  const add = section.getByLabel('Profile name');
  await add.fill('Work');
  // A form submits on Enter by the browser's own step, which a made event does not take: the field must refuse it.
  expect(await ime(add, 'Enter')).toBe(true);
  await ime(add, 'Escape');
  await settle(app);
  await expect(dialog(app)).toBeVisible();
  await expect(add).toBeFocused();
  await add.press('Enter');
  await expect.poll(names).toEqual(['Work']);
  await section.getByRole('button', { name: 'Rename: Work' }).click();
  const rename = section.getByLabel('New name for Work');
  await rename.fill('작업');
  await ime(rename, 'Enter');
  await ime(rename, 'Escape');
  await settle(app);
  await expect(dialog(app)).toBeVisible();
  await expect(rename).toBeFocused();
  await expect(rename).toHaveValue('작업');
  expect(names()).toEqual(['Work']);
  await rename.press('Enter');
  await expect.poll(names).toEqual(['작업']);
});

test('the project name field holds the IME Enter and Escape', async ({ app, core }) => {
  const sent = record(app);
  core.shell(core.project('lumen'), 'alpha');
  await openWindow(app);
  await open(app, 'projects');
  await app.locator('.pj-open').first().click();
  await held(app, app.locator('.pj-name-in'), 'zzime name', sentWith(sent, 'zzime name'));
});

test('the machine fields hold the IME Enter and Escape', async ({ app }) => {
  const sent = await mockMachines(app, [machineRow('studio')]);
  await openWindow(app);
  await open(app, 'SSH machines');
  await openRow(app, 'studio');
  const panel = app.locator('[data-machine-detail="studio"]');
  const name = panel.locator('input[id^="dn-"]');
  await held(app, name, 'zzime box', sentWith(sent as Req[], 'zzime box'));
  const role = panel.locator('input[id^="role-"]');
  await held(app, role, 'zzime builds', sentWith(sent as Req[], 'zzime builds'));
  await panel.getByRole('button', { name: 'Add a label' }).click();
  await held(app, panel.getByLabel('New label'), 'zzime-gpu', sentWith(sent as Req[], 'zzime-gpu'));
  await expect(panel).toBeVisible();
});

/** The app shell of a build that updates itself: `update_source` keeps the folder it is given. */
const updatingShell = (app: Page) =>
  app.addInitScript(() => {
    const w = window as unknown as { __folders: string[]; __TAURI_INTERNALS__: unknown };
    w.__folders = [];
    w.__TAURI_INTERNALS__ = {
      invoke: (cmd: string, args: { folder?: string | null }) => {
        if (cmd !== 'update_source') return Promise.resolve(null);
        if (typeof args.folder === 'string') w.__folders.push(args.folder);
        return Promise.resolve(w.__folders.at(-1) ?? '');
      },
      transformCallback: () => 0,
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    };
  });

test('the update folder field holds the IME Enter and Escape', async ({ app }) => {
  await updatingShell(app);
  await openWindow(app, { rcUpdates: true });
  await open(app, 'about');
  const folder = app.getByLabel('Update folder');
  await expect(folder).toBeEnabled();
  const saved = () => app.evaluate(() => (window as unknown as { __folders: string[] }).__folders.includes('/zzime/updates'));
  await held(app, folder, '/zzime/updates', saved);
});

const DOWN = { machine: 'offline-mac', host: 'offline.local', user: 'me', port: 22, keys: [], fingerprint: null, role_note: null, max_workers: null, active_workers: 0, channel: { state: 'down', since_ms: 0 } };
const OLD = { ...DOWN, machine: 'studio', host: 'studio.local', channel: { state: 'version_mismatch', since_ms: 0, remote_version: '0.1.1', remote_protocol: 1, local_protocol: 2, error: 'version mismatch' } };

test('the scope bar status pills have a fill and their own ink', async ({ app }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Req };
      if (msg.request?.op === 'machine_details') return ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: { label: 'This Mac' }, machines: [DOWN, OLD] } } }));
      if (msg.request?.op === 'machine_settings') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'offline: unreachable' } }));
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
  await openWindow(app);
  await open(app, 'general');
  const bar = app.locator('.settings .sbar[role="group"]');
  for (const [machine, state] of [
    ['offline-mac', 'offline'],
    ['studio', 'version_mismatch'],
  ]) {
    await bar.locator('[data-machine-trigger]').click();
    await bar.getByRole('option', { name: new RegExp(`^${machine}`) }).click();
    const pill = bar.locator(`[data-scope-pill="${state}"]`);
    await expect(pill).toBeVisible();
    const look = await pill.evaluate((e) => {
      const s = getComputedStyle(e);
      return { fill: s.backgroundColor, ink: s.color, plain: getComputedStyle(e.closest('.settings')!).color };
    });
    expect(look.fill, `${state} fill`).not.toBe('rgba(0, 0, 0, 0)');
    expect(look.ink, `${state} ink`).not.toBe(look.plain);
  }
});

/** Answers `note` itself: the first read is held until `answer` is called; after a refusal the next one is empty. */
async function notesMock(app: Page) {
  let waiting: ((response: unknown) => void) | undefined;
  let reads = 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Req };
      if (msg.request?.op !== 'note') return server.send(raw);
      const reply = (response: unknown) => ws.send(JSON.stringify({ id: msg.id, response }));
      if (reads++ === 0) waiting = reply;
      else reply({ Ok: { type: 'notes', notes: [] } });
    });
    server.onMessage((raw) => ws.send(raw));
  });
  return { refuse: async () => (await expect.poll(() => !!waiting).toBe(true), waiting!({ Err: 'the notes could not be read' })) };
}

test('notes says it is reading, then offers Retry after a failed read', async ({ app }) => {
  const notes = await notesMock(app);
  await openWindow(app);
  await open(app, 'notes');
  const section = app.getByRole('region', { name: 'Notes' });
  await expect(section.getByRole('status')).toBeVisible();
  await notes.refuse();
  const retry = app.locator('.sbody [role="alert"]').getByRole('button', { name: 'Try again' });
  await retry.click();
  await expect(retry).toHaveCount(0);
  await expect(section.locator('.notes-none')).toBeVisible();
});

test('layout says nothing about widgets while the list is still being read', async ({ app }) => {
  let answer = () => {};
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Req };
      if (msg.request?.op !== 'widget_list') return server.send(raw);
      // Held: every later poll is answered once the first is let go.
      const before = answer;
      answer = () => (before(), server.send(raw));
    });
    server.onMessage((raw) => ws.send(raw));
  });
  await openWindow(app);
  await open(app, 'layout');
  await expect(app.locator('[data-setting="scriptWidgets"]')).toBeVisible();
  const none = app.locator('.sbody p.empty');
  await expect(none).toHaveCount(0);
  answer();
  await expect(none).toBeVisible();
});

test('plugins names its folder in code, outside the sentence', async ({ app }) => {
  await openWindow(app);
  await open(app, 'plugins');
  const empty = app.locator('.sempty-card[data-setting="plugins"]');
  await expect(empty.locator('code', { hasText: '~/.nunchiro/plugins' })).toHaveText('~/.nunchiro/plugins');
  await expect(empty.locator('p').first()).not.toContainText('~/');
});

/** A field inside a form: the browser submits the form on Enter by its own step, which a made event does not take, so
 *  the form must refuse that step. */
async function formHeld(app: Page, field: Locator, text: string) {
  await field.fill(text);
  expect(await ime(field, 'Enter'), 'the IME Enter may submit the form').toBe(true);
  await ime(field, 'Escape');
  await settle(app);
  await expect(dialog(app)).toBeVisible();
  await expect(field).toBeFocused();
  await expect(field).toHaveValue(text);
}

test('the note form holds the IME Enter and Escape', async ({ app }) => {
  const sent = record(app);
  await openWindow(app);
  await open(app, 'notes');
  await app.locator('button[data-setting="notes"]').click();
  const form = app.locator('.notes-form');
  await form.locator('.notes-scope label, .notes-scope button').filter({ hasText: /role/i }).first().click();
  await formHeld(app, form.locator('.notes-scope input.sinp'), 'zzime role');
  const words = form.getByRole('textbox', { name: 'Note text' });
  await formHeld(app, words, 'zzime words');
  await words.press('Enter');
  await expect.poll(sentWith(sent, 'zzime words')).toBe(true);
});

test('the add site form holds the IME Enter and Escape', async ({ app }) => {
  await openWindow(app);
  await open(app, 'inapp-browser');
  const site = app.locator('input[data-setting="browserSites"]');
  await formHeld(app, site, 'zzime.example');
  await site.press('Enter');
  await expect(app.locator('li.bprefs-line')).toContainText('zzime.example');
});

test('the machine folder form holds the IME Enter and Escape', async ({ app, core }) => {
  const sent = await mockMachines(app, [machineRow('studio')]);
  localProject(core);
  await openWindow(app);
  await open(app, 'projects');
  await app.locator('.pj-open').first().click();
  await app.locator('[data-row="projects.folder.studio"]').getByRole('button', { name: /Choose/ }).click();
  const folder = app.locator('.mach-choose input');
  await formHeld(app, folder, '/zzime/folder');
  await folder.press('Enter');
  await expect.poll(sentWith(sent as Req[], '/zzime/folder')).toBe(true);
});

test('the assistant name form holds the IME Enter and Escape', async ({ app, core }) => {
  core.project('demo');
  await openWindow(app, {}, core);
  await open(app, 'onboarding');
  await app.locator('.ob-step[data-step="assistant"]').click();
  const name = app.locator('.settings input[data-assistant-name]');
  await formHeld(app, name, 'zzime bot');
  await name.press('Enter');
  await expect(app.locator('.ob-panel')).toContainText('Your bot is zzime bot.');
});

test.describe('first run', () => {
  test.use({ firstRun: true });

  test('the first prompt form holds the IME Enter and Escape', async ({ app }) => {
    await app.goto('/');
    const prompt = app.locator('.ob-start').getByLabel('First prompt');
    await expect(prompt).toBeFocused({ timeout: 15_000 });
    await formHeld(app, prompt, 'zzime prompt');
    await prompt.press('Enter');
    // The start closes Settings on the new session.
    await expect(app.locator('.settings')).toHaveCount(0, { timeout: 15_000 });
  });
});

/** The ink and the fill as they are painted, every see-through layer below them included. */
const painted = (el: Locator) =>
  el.evaluate((node) => {
    const g = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
    const chain: Element[] = [];
    for (let e: Element | null = node; e; e = e.parentElement) chain.unshift(e);
    const paint = (color: string) => {
      g.fillStyle = color;
      g.fillRect(0, 0, 1, 1);
      return [...g.getImageData(0, 0, 1, 1).data.slice(0, 3)];
    };
    paint('#fff');
    let fill: number[] = [];
    for (const e of chain) fill = paint(getComputedStyle(e).backgroundColor);
    const ink = paint(getComputedStyle(node).color);
    const lum = (c: number[]) => {
      const [r, gr, b] = c.map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r! + 0.7152 * gr! + 0.0722 * b!;
    };
    const [a, b] = [lum(ink), lum(fill)];
    return { fill: getComputedStyle(node).backgroundColor, ink: getComputedStyle(node).color, ratio: (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) };
  });

for (const scheme of ['dark', 'light'] as const) {
  test(`a site permission that is on looks different from one that is off (${scheme})`, async ({ app }) => {
    await app.emulateMedia({ colorScheme: scheme });
    await openWindow(app);
    await open(app, 'inapp-browser');
    await app.locator('input[data-setting="browserSites"]').fill('zzime.example');
    await app.locator('input[data-setting="browserSites"]').press('Enter');
    const camera = app.getByRole('button', { name: 'Camera · zzime.example', exact: true });
    const mic = app.getByRole('button', { name: 'Microphone · zzime.example', exact: true });
    await camera.click();
    await expect(camera).toHaveAttribute('aria-pressed', 'false');
    await expect(mic).toHaveAttribute('aria-pressed', 'true');
    await app.mouse.move(0, 0);
    // The button's colors ease in: read them once they are at rest.
    await settle(app);
    const [off, on] = [await painted(camera), await painted(mic)];
    expect(on.fill, 'fill').not.toBe(off.fill);
    expect(on.ink, 'ink').not.toBe(off.ink);
    expect(off.ratio, `off ${off.ink} on ${off.fill}`).toBeGreaterThanOrEqual(4.5);
    expect(on.ratio, `on ${on.ink} on ${on.fill}`).toBeGreaterThanOrEqual(4.5);
  });
}
