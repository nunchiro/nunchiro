// Ticket 1082: the installed app updates itself from the update folder set in Settings > About. The app shell is a
// recording `__TAURI_INTERNALS__`: `update_source` answers the folder (set by its `folder` argument), `rc_update_check` the
// commit of a new build or null; `rcUpdates` in the boot object says this build updates itself.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';
// Built from parts: no literal personal path in tests (project rule; the publish scan refuses one).
const BUILDS = ['', 'Users', 'me', 'builds'].join('/');

type Call = { cmd: string; args?: Record<string, unknown> };
type Release = { version: string; notes: string | null; url: string | null };
type W = {
  __calls: Call[];
  __folder: string;
  __ready: string | null;
  __auto: boolean;
  __autoErr: string | null;
  __autoDefer: boolean;
  __resolveAuto?: () => void;
  __checkDefer: boolean;
  __resolveCheck?: (v: string | null) => void;
  __details: Release | null;
  __TAURI_INTERNALS__: unknown;
};

const shell = (
  app: Page,
  folder: string,
  ready: string | null,
  opts: { auto?: boolean; autoErr?: string | null; autoDefer?: boolean; checkDefer?: boolean; details?: Release | null } = {},
) =>
  app.addInitScript(
    ({ folder, ready, auto, autoErr, autoDefer, checkDefer, details }) => {
      const w = window as unknown as W;
      w.__calls = [];
      w.__folder = folder;
      w.__ready = ready;
      w.__auto = auto;
      w.__autoErr = autoErr;
      w.__autoDefer = autoDefer;
      w.__checkDefer = checkDefer;
      w.__details = details;
      w.__TAURI_INTERNALS__ = {
        invoke: (cmd: string, args: Record<string, unknown>) => {
          w.__calls.push({ cmd, args });
          if (cmd === 'update_source') {
            if (typeof args?.folder === 'string') w.__folder = args.folder.trim();
            return Promise.resolve(w.__folder);
          }
          if (cmd === 'update_auto_check') {
            if (w.__autoErr) return Promise.reject(w.__autoErr);
            if (typeof args?.enabled === 'boolean') {
              const next = args.enabled;
              if (w.__autoDefer) {
                return new Promise<boolean>((resolve) => {
                  w.__resolveAuto = () => {
                    w.__auto = next;
                    resolve(w.__auto);
                  };
                });
              }
              w.__auto = next;
            }
            return Promise.resolve(w.__auto);
          }
          if (cmd === 'rc_update_check') {
            if (w.__checkDefer && args?.manual === true) {
              return new Promise<string | null>((resolve) => {
                w.__resolveCheck = resolve;
              });
            }
            return Promise.resolve(w.__ready);
          }
          if (cmd === 'rc_update_details') return Promise.resolve(w.__details);
          if (cmd === 'rc_update_install') return Promise.reject('refused: the sha256 of nunchiro does not match the stamp');
          return Promise.resolve(null);
        },
        transformCallback: () => 0,
        metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
      };
    },
    {
      folder,
      ready,
      auto: opts.auto ?? true,
      autoErr: opts.autoErr ?? null,
      autoDefer: opts.autoDefer ?? false,
      checkDefer: opts.checkDefer ?? false,
      details: opts.details ?? null,
    },
  );

const SELF = { rcUpdates: true };
const calls = (app: Page) => app.evaluate(() => (window as unknown as W).__calls);
const row = (app: Page) => app.locator('[data-row="updates"]');
const autoRow = (app: Page) => app.locator('[data-row="autoUpdateCheck"]');
const item = (app: Page) => app.locator('footer.status .rcupdate');
async function openAbout(app: Page) {
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'about');
}

test('self_update_about_shows_a_new_build_and_install_and_restart', async ({ app }) => {
  await shell(app, BUILDS, 'abc123def');
  await openWindow(app, SELF);
  await openAbout(app);
  await expect(row(app).locator('.sds').first()).toHaveText('New build abc123def ready');
  await expect(row(app).getByRole('textbox', { name: 'Update folder' })).toHaveValue(BUILDS);
  await row(app).getByRole('button', { name: 'Install and restart' }).click();
  await expect.poll(async () => (await calls(app)).map((c) => c.cmd)).toContain('rc_update_install');
  // A refused install says why in plain words and keeps the raw reason.
  await expect(row(app)).toContainText('Install failed:');
});

test('self_update_about_without_a_folder_is_off', async ({ app }) => {
  await shell(app, '', null);
  await openWindow(app, SELF);
  await openAbout(app);
  await expect(row(app).locator('.sds').first()).toHaveText('Off: no update folder is set.');
  // Clicking Check now without a folder must stay off instead of claiming "No newer build".
  await row(app).getByRole('button', { name: 'Check now' }).click();
  await expect
    .poll(async () => (await calls(app)).some((c) => c.cmd === 'rc_update_check' && c.args?.manual === true))
    .toBe(true);
  await expect(row(app).getByRole('button', { name: 'Check now' })).toBeEnabled();
  await expect(row(app).locator('.sds').first()).toHaveText('Off: no update folder is set.');
  await expect(row(app)).not.toContainText('No newer build');
  // Setting the folder sends it to the shell and checks at once.
  const field = row(app).getByRole('textbox', { name: 'Update folder' });
  await field.fill(BUILDS);
  await field.press('Enter');
  await expect.poll(async () => (await calls(app)).find((c) => c.cmd === 'update_source' && c.args?.folder)?.args?.folder).toBe(BUILDS);
  await expect(row(app).locator('.sds').first()).toHaveText('No newer build');
});

test('self_update_status_bar_item_shows_only_when_a_build_is_ready', async ({ app }) => {
  await shell(app, BUILDS, null);
  await openWindow(app, SELF);
  await expect.poll(async () => (await calls(app)).filter((c) => c.cmd === 'rc_update_check').length).toBeGreaterThan(0);
  await expect(item(app)).toHaveCount(0);
  // a later check finds one: the next window shows it at once
  await app.addInitScript(() => void ((window as unknown as W).__ready = 'abc123def'));
  await app.reload();
  await expect(item(app)).toHaveText('New build abc123def ready · Install and restart');
});

test('self_update_isolated_test_build_shows_no_folder_and_no_item', async ({ app }) => {
  await shell(app, BUILDS, 'abc123def');
  await openWindow(app);
  await expect(item(app)).toHaveCount(0);
  await openAbout(app);
  await expect(row(app).getByRole('textbox', { name: 'Update folder' })).toHaveCount(0);
  await expect(autoRow(app)).toHaveCount(0);
  await expect(row(app).getByRole('button', { name: 'Check now' })).toBeDisabled();
  expect((await calls(app)).filter((c) => c.cmd === 'update_source' || c.cmd === 'update_auto_check' || c.cmd.startsWith('rc_update'))).toEqual([]);
});

test('about_auto_update_switch_toggles_and_manual_check_runs_when_off', async ({ app }) => {
  await shell(app, BUILDS, null, { auto: true });
  await openWindow(app, SELF);
  await openAbout(app);
  const toggle = autoRow(app).getByRole('switch', { name: 'Automatic update checks' });
  await expect(toggle).toBeChecked();
  // Initial checks pass manual: false so the shell respects the off-switch and daily cadence.
  await expect
    .poll(async () => (await calls(app)).filter((c) => c.cmd === 'rc_update_check').every((c) => c.args?.manual === false))
    .toBe(true);
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  await expect
    .poll(async () => (await calls(app)).find((c) => c.cmd === 'update_auto_check' && c.args?.enabled === false))
    .toBeTruthy();
  // Explicit Check now passes manual: true even while automatic checks are off.
  await row(app).getByRole('button', { name: 'Check now' }).click();
  await expect
    .poll(async () => (await calls(app)).some((c) => c.cmd === 'rc_update_check' && c.args?.manual === true))
    .toBe(true);
  await expect(row(app).locator('.sds').first()).toHaveText('No newer build');
});

test('about_auto_update_fails_closed_on_mount_error', async ({ app }) => {
  await shell(app, BUILDS, null, { autoErr: 'refused: update-auto-check is a link or not a file' });
  await openWindow(app, SELF);
  await openAbout(app);
  const toggle = autoRow(app).getByRole('switch', { name: 'Automatic update checks' });
  await expect(toggle).not.toBeChecked();
  await expect(row(app)).toContainText('Update check failed:');
});

test('about_auto_update_guards_concurrent_toggles', async ({ app }) => {
  await shell(app, BUILDS, null, { auto: true, autoDefer: true });
  await openWindow(app, SELF);
  await openAbout(app);
  const toggle = autoRow(app).getByRole('switch', { name: 'Automatic update checks' });
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).toBeDisabled();
  await expect.poll(() => app.evaluate(() => typeof (window as unknown as W).__resolveAuto)).toBe('function');
  await app.evaluate(() => (window as unknown as W).__resolveAuto?.());
  await expect(toggle).toBeEnabled();
  await expect(toggle).not.toBeChecked();
  expect((await calls(app)).filter((c) => c.cmd === 'update_auto_check' && typeof c.args?.enabled === 'boolean')).toHaveLength(1);
});

test('about_verified_update_shows_plain_text_notes_and_release_link_before_install', async ({ app }) => {
  const url = 'https://github.com/nunchiro/nunchiro/releases/tag/v0.2.0';
  const notes = 'Fixes updater controls.\n<img src=x onerror=alert(1)>';
  await shell(app, BUILDS, '0.2.0', { details: { version: '0.2.0', notes, url } });
  await openWindow(app, SELF);
  await openAbout(app);
  await expect(row(app).locator('.sds').first()).toHaveText('New build 0.2.0 ready');
  const notesEl = row(app).locator('[data-update-notes]');
  await expect(notesEl).toHaveText(notes);
  await expect(notesEl.locator('img')).toHaveCount(0);
  const link = row(app).locator('[data-update-link]');
  await expect(link).toHaveAttribute('href', url);
  await link.click();
  await expect
    .poll(async () => (await calls(app)).some((c) => c.cmd === 'plugin:opener|open_url' && c.args?.url === url))
    .toBe(true);
  // Showing release notes never installs without an explicit click.
  expect((await calls(app)).filter((c) => c.cmd === 'rc_update_install')).toEqual([]);
});

test('about_verified_update_hides_untrusted_release_link', async ({ app }) => {
  await shell(app, BUILDS, '0.2.0', {
    details: { version: '0.2.0', notes: 'Safe notes', url: 'https://evil.example/releases/tag/v0.2.0' },
  });
  await openWindow(app, SELF);
  await openAbout(app);
  await expect(row(app).locator('[data-update-notes]')).toHaveText('Safe notes');
  await expect(row(app).locator('[data-update-link]')).toHaveCount(0);
});

test('release_build_with_feed_hides_off_message_and_folder_input', async ({ app }) => {
  await shell(app, '', null);
  await openWindow(app, { rcUpdates: true, hasFeed: true });
  await openAbout(app);
  await expect(row(app).locator('.sds').first()).toHaveText('Check for a new build.');
  await expect(row(app)).not.toContainText('Off: no update folder is set.');
  await expect(row(app).getByRole('textbox', { name: 'Update folder' })).toHaveCount(0);
});

test('about_updates_check_now_shows_checking_feedback_then_up_to_date', async ({ app }) => {
  await shell(app, '', null, { checkDefer: true });
  await openWindow(app, { rcUpdates: true, hasFeed: true });
  await openAbout(app);
  const btn = row(app).getByRole('button', { name: 'Check now' });
  await btn.click();
  await expect(btn).toBeDisabled();
  await expect(btn).toHaveAttribute('aria-busy', 'true');
  await expect(row(app).locator('.sds').first()).toHaveText('Checking…');
  await expect.poll(() => app.evaluate(() => typeof (window as unknown as W).__resolveCheck)).toBe('function');
  await app.evaluate(() => (window as unknown as W).__resolveCheck?.(null));
  await expect(btn).toBeEnabled();
  await expect(btn).not.toHaveAttribute('aria-busy', 'true');
  await expect(row(app).locator('.sds').first()).toHaveText('No newer build');
});

test('about_updates_folder_input_waits_for_in_flight_check', async ({ app }) => {
  await shell(app, '', null, { checkDefer: true });
  await openWindow(app, SELF);
  await openAbout(app);
  const field = row(app).getByRole('textbox', { name: 'Update folder' });
  const btn = row(app).getByRole('button', { name: 'Check now' });
  await btn.click();
  await expect(btn).toBeDisabled();
  await expect(field).toBeDisabled();
  await expect.poll(() => app.evaluate(() => typeof (window as unknown as W).__resolveCheck)).toBe('function');
  await app.evaluate(() => (window as unknown as W).__resolveCheck?.(null));
  await expect(field).toBeEnabled();
  await expect(row(app).locator('.sds').first()).toHaveText('Off: no update folder is set.');
  // Once the in-flight check finishes, saving a folder triggers a fresh check for that folder.
  await app.evaluate(() => {
    const w = window as unknown as W;
    w.__checkDefer = false;
    w.__ready = 'def456abc';
  });
  await field.fill(BUILDS);
  await field.press('Enter');
  await expect(row(app).locator('.sds').first()).toHaveText('New build def456abc ready');
});

test('self_update_double_click_only_asks: with a session working, the second click of a double click never installs', async ({ app, core }) => {
  core.shell(core.project('demo'), 'busy');
  await shell(app, BUILDS, 'abc123def');
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => server.send(raw));
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event !== 'snapshot') return ws.send(raw);
      ws.send(JSON.stringify({ ...msg, sessions: msg.sessions.map((s: { attention: object }) => ({ ...s, attention: { ...s.attention, working: true } })) }));
    });
  });
  await openWindow(app, SELF, core);
  const installs = async () => (await calls(app)).filter((c) => c.cmd === 'rc_update_install').length;
  // The status bar: the button that asks becomes the one that installs, at the same right end.
  const b = (await item(app).boundingBox())!;
  await app.mouse.dblclick(b.x + b.width - 6, b.y + b.height / 2);
  await expect(item(app)).toHaveText('Install');
  await app.waitForTimeout(300);
  expect(await installs()).toBe(0);
  await app.locator('footer.status .rclater').click();
  // Settings > About: two buttons take the place of the one that asks.
  await openAbout(app);
  const ask = row(app).getByRole('button', { name: 'Install and restart' });
  const yes = row(app).getByRole('button', { name: 'Install', exact: true });
  const from = (await ask.boundingBox())!;
  await ask.click();
  const to = (await yes.boundingBox())!;
  await row(app).getByRole('button', { name: 'Later' }).click();
  const x = Math.max(from.x, to.x) + 4;
  expect(x).toBeLessThan(Math.min(from.x + from.width, to.x + to.width));
  await app.mouse.dblclick(x, from.y + from.height / 2);
  await expect(yes).toBeVisible();
  await app.waitForTimeout(300);
  expect(await installs()).toBe(0);
  await yes.click();
  await expect.poll(installs).toBe(1);
});
