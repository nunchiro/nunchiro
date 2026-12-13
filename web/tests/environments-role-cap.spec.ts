// SET-2 PR 2C: Environments role note & worker cap (This Mac + paired) and Project default machine (M-1, M-5).
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { closeSettings, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

test('M-1: This Mac role_note and max_workers edit persists in machine-meta.v1.json while settings.json stays clean', async ({ app, core }) => {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'machines');

  const thisMac = app.locator('[data-this-mac]');
  await expect(thisMac).toBeVisible();
  await thisMac.getByRole('button', { name: 'Role & cap' }).click();

  const roleInput = thisMac.locator('[data-role-note="this-mac"]');
  const capInput = thisMac.locator('[data-max-workers="this-mac"]');

  // Invalid cap (65) shows inline alert and is not saved.
  await capInput.fill('65');
  await capInput.press('Enter');
  await expect(thisMac.locator('.machine-meta-err')).toBeVisible();

  // Valid role note + cap = 4 saves cleanly to machine-meta.v1.json.
  await roleInput.fill('Primary coordinator');
  await roleInput.press('Enter');
  await capInput.fill('4');
  await capInput.press('Enter');

  await expect(thisMac.locator('[data-machine-workers]')).toHaveText('0/4 workers');
  await expect(thisMac).toContainText('Primary coordinator');

  const metaPath = path.join(core.home, 'machine-meta.v1.json');
  expect(fs.existsSync(metaPath)).toBe(true);
  const meta = JSON.parse(fs.readFileSync(metaPath, 'utf8'));
  expect(meta.this_mac.role_note).toBe('Primary coordinator');
  expect(meta.this_mac.max_workers).toBe(4);

  // settings.json must never contain role_note or max_workers (downgrade safety).
  const settingsPath = path.join(core.home, 'settings.json');
  if (fs.existsSync(settingsPath)) {
    const raw = fs.readFileSync(settingsPath, 'utf8');
    expect(raw).not.toContain('role_note');
    expect(raw).not.toContain('max_workers');
  }

  // Persists across close/reopen.
  await closeSettings(app);
  await openSettings(app);
  await goPage(app, 'machines');
  await expect(app.locator('[data-this-mac] [data-machine-workers]')).toHaveText('0/4 workers');
});

test('M-1 M-5: Project Default machine edits Place.default_machine and resets to This Mac when machine is forgotten', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');

  // Seed a paired machine directly so we can test real core forget_machine + Place.default_machine reset.
  core.run(['serve', 'stop']);
  const alphaReal = fs.realpathSync(alpha);
  fs.writeFileSync(
    path.join(core.home, 'settings.json'),
    JSON.stringify({ machines: { macbook: { projects: { [alphaReal]: '/remote/alpha' } } } }),
  );
  fs.writeFileSync(path.join(core.home, 'machines.json'), JSON.stringify({ version: 1, machines: ['macbook'] }));
  const ssh = path.join(core.home, 'bin', 'ssh');
  fs.writeFileSync(
    ssh,
    `#!/bin/sh\nif [ "$1" = -G ]; then printf 'hostname macbook.local\\nuser me\\nport 22\\n'; exit; fi\nexit 1\n`,
    { mode: 0o700 },
  );
  core.env.NUNCHIRO_SSH = ssh;
  await core.restart();
  await app.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, core.boot());

  await openWindow(app);
  await openSettings(app);

  // Edit macbook's role_note while offline!
  await goPage(app, 'machines');
  const card = app.locator('[data-machine="macbook"]');
  await card.locator('.machine-row').click();
  await card.locator('[data-role-note="macbook"]').fill('GPU worker');
  await card.locator('[data-role-note="macbook"]').press('Enter');
  await expect(card).toContainText('GPU worker');

  // Open Projects -> alpha -> set Default machine = macbook.
  await goPage(app, 'projects');
  await app.locator('.pj-open').first().click();
  const select = app.locator('[data-row="projects.defaultMachine"] select');
  await expect(select).toHaveValue('');
  await select.selectOption('macbook');
  await expect(select).toHaveValue('macbook');

  // Forget macbook -> Project default_machine resets cleanly back to This Mac!
  await goPage(app, 'machines');
  await app.locator('[data-machine="macbook"] .machine-row').click();
  await app.locator('[data-machine="macbook"]').getByRole('button', { name: 'Remove', exact: true }).click();
  await app.getByRole('group', { name: 'Remove macbook', exact: true }).getByRole('button', { name: 'Remove machine', exact: true }).click();
  await expect(app.locator('[data-machine="macbook"]')).toHaveCount(0);

  await goPage(app, 'projects');
  await expect(app.locator('[data-row="projects.defaultMachine"] select')).toHaveValue('');
});
