// SET-2 PR 2C: Environments role note & worker cap (This Mac + paired) and Project Runs on (M-1, M-5), in the Machines
// detail panel and the Projects Machines section.
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { closeSettings, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

test('M-1: This Mac max_workers edit persists in machine-meta.v1.json while settings.json stays clean', async ({ app, core }) => {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'machines');

  // One Mac: the calm card opens the inline detail panel.
  await app.locator('[data-machine-card="this-mac"]').click();
  const panel = app.locator('[data-machine-detail="this-mac"]');
  await expect(panel).toBeVisible();
  const capInput = panel.getByRole('spinbutton', { name: 'Max workers' });

  // A cap above the range is corrected to the most this machine can hold, with the reason.
  await capInput.fill('65');
  await capInput.press('Enter');
  await expect(panel.getByRole('status')).toContainText('This machine can hold at most');

  await capInput.fill('4');
  await capInput.press('Enter');
  await expect(capInput).toHaveValue('4');
  await expect(panel).toContainText('New workers above 4 are refused. Your own sessions are never refused.');

  const metaPath = path.join(core.home, 'machine-meta.v1.json');
  await expect.poll(() => fs.existsSync(metaPath) && JSON.parse(fs.readFileSync(metaPath, 'utf8')).this_mac?.max_workers).toBe(4);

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
  await app.locator('[data-machine-card="this-mac"]').click();
  await expect(app.locator('[data-machine-detail="this-mac"]').getByRole('spinbutton', { name: 'Max workers' })).toHaveValue('4');
});

test('M-1 M-5: Project Runs on edits Place.default_machine and resets to the default when the machine is forgotten', async ({ app, core }) => {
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

  // Edit macbook's role note while offline, in its inline detail panel.
  await goPage(app, 'machines');
  await app.locator('[data-machine-node="macbook"]').click();
  const panel = app.locator('[data-machine-detail="macbook"]');
  await panel.getByRole('textbox', { name: 'Role note' }).fill('GPU worker');
  await panel.getByRole('textbox', { name: 'Role note' }).press('Enter');
  const meta = path.join(core.home, 'machine-meta.v1.json');
  await expect.poll(() => fs.existsSync(meta) && JSON.parse(fs.readFileSync(meta, 'utf8')).machines?.macbook?.role_note).toBe('GPU worker');

  // Open Projects -> alpha -> Runs on = macbook (it has a folder there).
  await goPage(app, 'projects');
  await app.locator('.pj-open').first().click();
  const select = app.locator('[data-row="projects.runsOn"] select');
  await expect(select).toHaveValue('default');
  await select.selectOption('macbook');
  await expect(select).toHaveValue('macbook');

  // Forget macbook -> the project goes back to the default cleanly.
  await goPage(app, 'machines');
  await app.locator('[data-machine-node="macbook"]').click();
  await app.locator('[data-machine-detail="macbook"]').getByRole('button', { name: /^Connection/ }).click();
  await app.locator('[data-machine="macbook"]').getByRole('button', { name: 'Remove', exact: true }).click();
  await app.getByRole('group', { name: 'Remove macbook', exact: true }).getByRole('button', { name: 'Remove machine', exact: true }).click();
  await expect(app.locator('[data-machine-node="macbook"]')).toHaveCount(0);

  await goPage(app, 'projects');
  // With no linked machine the Machines section is absent; the stored place is back to the default.
  await expect(app.locator('[data-row="projects.runsOn"]')).toHaveCount(0);
  const place = (core.cli('task', 'list', '--project', alphaReal, '--all', '--json') as { place?: { default_machine?: string | null } }).place;
  expect(place?.default_machine ?? null).toBeNull();
});
