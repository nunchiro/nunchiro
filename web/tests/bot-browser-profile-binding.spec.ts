// End-to-end window tests for per-profile host allowlists, bot browser profile bindings,
// monotonic epoch updates, Remove/Make-default locks for bound profiles, and Shared-mode unbind-only behavior.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { mates } from './leader-990';
import { goPage } from './settings-nav';

type Fake = { __calls: [string, Record<string, unknown>][] };

const fakeApp = (page: Page) =>
  page.addInitScript(() => {
    const w = window as unknown as Fake & { __TAURI_INTERNALS__: unknown };
    w.__calls = [];
    w.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      invoke: (cmd: string, args: Record<string, unknown>) => {
        w.__calls.push([cmd, args]);
        if (cmd === 'browser_profiles') {
          return Promise.resolve({ list: [{ id: 'default', name: '', live: 0 }], default: 'default', picked: null });
        }
        return Promise.resolve(null);
      },
      metadata: {},
    };
  });

const calls = (page: Page, cmd: string) =>
  page.evaluate((c) => (window as unknown as Fake).__calls.filter((x) => x[0] === c).map((x) => x[1]), cmd);

const features = (home: string) =>
  JSON.parse(fs.readFileSync(path.join(home, 'settings.json'), 'utf8')).features ?? {};

const openBrowserSettings = async (app: Page) => {
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'inapp-browser');
  await expect(app.getByRole('region', { name: 'Browser profiles' })).toBeVisible();
  await expect(app.getByRole('region', { name: 'Bot profile bindings' })).toBeVisible();
};

const addNamedProfile = async (app: Page, home: string, name: string) => {
  const section = app.getByRole('region', { name: 'Browser profiles' });
  await section.getByRole('button', { name: 'Add profile' }).click();
  await section.getByLabel('Profile name').fill(name);
  await section.getByRole('button', { name: 'Add', exact: true }).click();
  await expect.poll(() =>
    ((features(home)['browser.profiles']?.list ?? []) as { id: string; name: string }[]).find((p) => p.name === name)?.id,
  ).toBeTruthy();
  return (features(home)['browser.profiles'].list as { id: string; name: string }[]).find((p) => p.name === name)!.id;
};

test.beforeEach(({ core }) => stripOnTop(core));

test('profile_hosts_normalize_reject_invalid_and_sync_bindings', async ({ app, core }) => {
  await fakeApp(app);
  await openWindow(app);
  await openBrowserSettings(app);

  const workId = await addNamedProfile(app, core.home, 'Work');
  const section = app.getByRole('region', { name: 'Browser profiles' });
  const box = section.locator(`[data-profile-hosts-box="${workId}"]`);
  await expect(box).toContainText('No allowed hosts yet.');
  await expect(box).toContainText('Each domain also allows its subdomains');

  const input = box.getByLabel('Add allowed host for Work');
  const addBtn = box.getByRole('button', { name: 'Add host: Work' });

  // Wildcards and bare public suffixes are rejected inline without writing settings or syncing.
  const beforeInvalid = (await calls(app, 'browser_sync_profile_bindings')).length;
  for (const invalid of ['*.example.com', 'co.uk', 'github.io']) {
    await input.fill(invalid);
    await addBtn.click();
    await expect(box.getByRole('alert')).toContainText('bare hostname or IP address');
  }
  expect((await calls(app, 'browser_sync_profile_bindings')).length).toBe(beforeInvalid);

  // Valid hostname normalizes case and trailing dot, persists, and syncs bindings.
  await input.fill('Example.COM.');
  await addBtn.click();
  await expect.poll(() => features(core.home)['browser.profiles']?.list?.[0]?.hosts).toEqual(['example.com']);
  await expect(box.getByRole('list', { name: 'Allowed hosts for Work' })).toContainText('example.com');
  await expect.poll(() => calls(app, 'browser_sync_profile_bindings').then((c) => c.length)).toBeGreaterThan(beforeInvalid);

  // Add an IPv4 address, then remove it.
  await input.fill('127.0.0.1');
  await addBtn.click();
  await expect.poll(() => features(core.home)['browser.profiles']?.list?.[0]?.hosts).toEqual(['example.com', '127.0.0.1']);

  const beforeRemove = (await calls(app, 'browser_sync_profile_bindings')).length;
  await box.getByRole('button', { name: 'Remove 127.0.0.1 from Work' }).click();
  await expect.poll(() => features(core.home)['browser.profiles']?.list?.[0]?.hosts).toEqual(['example.com']);
  await expect.poll(() => calls(app, 'browser_sync_profile_bindings').then((c) => c.length)).toBeGreaterThan(beforeRemove);
});

test('bot_profile_bindings_advance_epoch_and_lock_profile_removal', async ({ app, core }) => {
  await fakeApp(app);
  mates(core, [
    { id: 'alice', name: 'Alice' },
    { id: 'bob', name: 'Bob' },
  ]);
  await openWindow(app);
  await openBrowserSettings(app);

  const workId = await addNamedProfile(app, core.home, 'Work');
  const docsId = await addNamedProfile(app, core.home, 'Docs');

  const profilesSec = app.getByRole('region', { name: 'Browser profiles' });
  const workBox = profilesSec.locator(`[data-profile-hosts-box="${workId}"]`);
  await workBox.getByLabel('Add allowed host for Work').fill('example.com');
  await workBox.getByRole('button', { name: 'Add host: Work' }).click();
  await expect.poll(() =>
    (features(core.home)['browser.profiles']?.list as { id: string; hosts?: string[] }[]).find((p) => p.id === workId)?.hosts,
  ).toEqual(['example.com']);

  const botsSec = app.getByRole('region', { name: 'Bot profile bindings' });
  const aliceSelect = botsSec.getByLabel('Browser profile for Alice');
  const bobSelect = botsSec.getByLabel('Browser profile for Bob');
  await expect(aliceSelect).toHaveValue('');
  await expect(bobSelect).toHaveValue('');

  // Bind Alice to Work: epoch increments, allowed hosts shown, Remove: Work and Make default: Work disabled with <Why>.
  const syncBeforeBind = (await calls(app, 'browser_sync_profile_bindings')).length;
  await aliceSelect.selectOption(workId);
  await expect.poll(() => features(core.home)['browser.bot_profiles']?.alice?.profile_id).toBe(workId);
  const epoch1 = features(core.home)['browser.bot_profiles'].alice.epoch as number;
  const globalEpoch1 = features(core.home)['browser.bot_profile_epoch'] as number;
  expect(epoch1).toBeGreaterThanOrEqual(1);
  expect(globalEpoch1).toBeGreaterThanOrEqual(epoch1);
  await expect.poll(() => calls(app, 'browser_sync_profile_bindings').then((c) => c.length)).toBeGreaterThan(syncBeforeBind);
  await expect(botsSec).toContainText('Allowed hosts: example.com');

  const removeWork = profilesSec.getByRole('button', { name: 'Remove: Work' });
  const makeDefaultWork = profilesSec.getByRole('button', { name: 'Make default: Work' });
  await expect(removeWork).toBeDisabled();
  await expect(makeDefaultWork).toBeDisabled();
  const whyId = await removeWork.getAttribute('aria-describedby');
  expect(whyId).toBeTruthy();
  await expect(makeDefaultWork).toHaveAttribute('aria-describedby', whyId!);
  await expect(profilesSec.locator(`[id="${whyId}"][data-why]`)).toHaveText('Unbind bots from this profile first');

  // Rebind Alice to Docs: epoch advances monotonically, Work becomes removable, Docs is locked.
  await aliceSelect.selectOption(docsId);
  await expect.poll(() => features(core.home)['browser.bot_profiles']?.alice?.profile_id).toBe(docsId);
  const epoch2 = features(core.home)['browser.bot_profiles'].alice.epoch as number;
  const globalEpoch2 = features(core.home)['browser.bot_profile_epoch'] as number;
  expect(epoch2).toBeGreaterThan(epoch1);
  expect(globalEpoch2).toBeGreaterThan(globalEpoch1);
  await expect(removeWork).toBeEnabled();
  await expect(makeDefaultWork).toBeEnabled();
  await expect(profilesSec.getByRole('button', { name: 'Remove: Docs' })).toBeDisabled();
  await expect(profilesSec.getByRole('button', { name: 'Make default: Docs' })).toBeDisabled();
  await expect(botsSec).toContainText('No allowed hosts on this profile yet');

  // Unbind Alice: binding removed, global epoch advances monotonically, Docs becomes removable.
  await aliceSelect.selectOption('');
  await expect.poll(() => features(core.home)['browser.bot_profiles']?.alice).toBeUndefined();
  const globalEpoch3 = features(core.home)['browser.bot_profile_epoch'] as number;
  expect(globalEpoch3).toBeGreaterThan(globalEpoch2);
  await expect(profilesSec.getByRole('button', { name: 'Remove: Docs' })).toBeEnabled();
  await expect(profilesSec.getByRole('button', { name: 'Make default: Docs' })).toBeEnabled();
});

test('shared_agent_browser_mode_allows_unbind_only_and_disables_new_bindings', async ({ app, core }) => {
  await fakeApp(app);
  mates(core, [
    { id: 'alice', name: 'Alice' },
    { id: 'bob', name: 'Bob' },
  ]);
  await openWindow(app);
  await openBrowserSettings(app);

  const workId = await addNamedProfile(app, core.home, 'Work');
  const docsId = await addNamedProfile(app, core.home, 'Docs');
  const profilesSec = app.getByRole('region', { name: 'Browser profiles' });
  const botsSec = app.getByRole('region', { name: 'Bot profile bindings' });
  const aliceSelect = botsSec.getByLabel('Browser profile for Alice');
  const bobSelect = botsSec.getByLabel('Browser profile for Bob');
  await aliceSelect.selectOption(workId);
  await expect.poll(() => features(core.home)['browser.bot_profiles']?.alice?.profile_id).toBe(workId);

  const agentSec = app.getByRole('region', { name: 'Agent browsers' });
  const syncBeforeShared = (await calls(app, 'browser_sync_profile_bindings')).length;
  await agentSec.getByRole('radio', { name: 'Shared' }).click();
  await expect.poll(() => features(core.home)['browser.agent_default']).toBe('built-in');

  const warn = botsSec.locator('[data-field="bot-profiles-disabled"]');
  await expect(warn).toBeVisible();
  await expect(warn).toHaveAttribute('role', 'alert');
  await expect(warn).toHaveClass(/conflict/);
  await expect(warn).toContainText('disabled while Agent browsers are Shared');

  // Unbound Bob cannot bind while Shared; aria-describedby points to the warning.
  await expect(bobSelect).toBeDisabled();
  const bobDescribedBy = await bobSelect.getAttribute('aria-describedby');
  expect(bobDescribedBy).toBeTruthy();
  await expect(botsSec.locator(`[id="${bobDescribedBy}"][data-why]`)).toBeVisible();

  // Bound Alice stays enabled ONLY to unbind (""), while other profiles (Docs) are disabled.
  await expect(aliceSelect).toBeEnabled();
  await expect(aliceSelect.locator(`option[value="${docsId}"]`)).toBeDisabled();
  await expect(aliceSelect.locator('option[value=""]')).toBeEnabled();
  await expect.poll(() => calls(app, 'browser_sync_profile_bindings').then((c) => c.length)).toBeGreaterThan(syncBeforeShared);

  // Unbinding Alice works while Shared, unlocks Remove: Work, and then disables Alice's select.
  await aliceSelect.selectOption('');
  await expect.poll(() => features(core.home)['browser.bot_profiles']?.alice).toBeUndefined();
  await expect(profilesSec.getByRole('button', { name: 'Remove: Work' })).toBeEnabled();
  await expect(aliceSelect).toBeDisabled();

  // Switching back to Sealed re-enables bot profile selection and syncs bindings.
  const syncBeforeSealed = (await calls(app, 'browser_sync_profile_bindings')).length;
  await agentSec.getByRole('radio', { name: 'Sealed' }).click();
  await expect.poll(() => features(core.home)['browser.agent_default']).toBe('sealed');
  await expect(warn).toHaveCount(0);
  await expect(aliceSelect).toBeEnabled();
  await expect(bobSelect).toBeEnabled();
  await expect.poll(() => calls(app, 'browser_sync_profile_bindings').then((c) => c.length)).toBeGreaterThan(syncBeforeSealed);
});
