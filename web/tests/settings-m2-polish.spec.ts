// M2 final batch polish:
// - O-337: Project default branch on Settings > Projects (project scope), backed by Place.default_branch
// - O-267: Per-host "Mute alerts from this environment" switch in Settings > Environments reusing alertMachines
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { owner } from './leader-990';
import { openRow } from './machines-mock';
import { openSettings } from './settings-modal';
import { goPage, projectTab } from './settings-nav';
import { seed } from './tree-seed';

test.beforeEach(({ core }) => stripOnTop(core));

const git = (cwd: string, ...args: string[]) =>
  execFileSync('git', ['-c', 'user.name=Test', '-c', 'user.email=test@example.com', '-c', 'commit.gpgsign=false', ...args], {
    cwd,
    encoding: 'utf8',
  }).trim();

test('O-337: project default branch persists, updates worktree branches default_base, and resets to automatic', async ({ app, core }) => {
  const dir = core.project('alpha');
  git(dir, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(dir, 'a.txt'), 'main\n');
  git(dir, 'add', 'a.txt');
  git(dir, 'commit', '-qm', 'main commit');
  git(dir, 'checkout', '-qb', 'develop');
  fs.writeFileSync(path.join(dir, 'b.txt'), 'develop\n');
  git(dir, 'add', 'b.txt');
  git(dir, 'commit', '-qm', 'develop commit');
  const developSha = git(dir, 'rev-parse', 'HEAD');
  git(dir, 'checkout', '-q', 'main');

  seed(core, { op: 'add', project: dir, added: true });

  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'projects');
  await app.locator('.pj-row .pj-open').first().click();
  await expect(app.locator('.pj-one .pj-head h2')).toHaveText('alpha');

  await projectTab(app, 'Worktrees');
  const select = app.getByRole('combobox', { name: 'Default branch', exact: true });
  await expect(select).toBeVisible();
  await expect(select.locator('option[value="develop"]')).toBeAttached({ timeout: 10_000 });
  await expect(select).toHaveValue('');
  await select.selectOption('develop');
  await expect(select).toHaveValue('develop');

  // Persists across reload and drives worktree default_base & creation when --base is omitted.
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible({ timeout: 10_000 });
  await openSettings(app);
  await goPage(app, 'projects');
  await expect(app.locator('.pj-row .pj-open, .pj-one .pj-head h2').first()).toBeVisible({ timeout: 10_000 });
  if (await app.locator('.pj-row .pj-open').count()) await app.locator('.pj-row .pj-open').first().click();
  await projectTab(app, 'Worktrees');
  const reloadedSelect = app.getByRole('combobox', { name: 'Default branch', exact: true });
  await expect(reloadedSelect.locator('option[value="develop"]')).toBeAttached({ timeout: 10_000 });
  await expect(reloadedSelect).toHaveValue('develop');

  const branchesReply = owner(core, {
    op: 'worktree',
    operation: 'branches',
    project: dir,
    path: null,
    branch: null,
    base: 'HEAD',
    label: '',
  }) as {
    Ok?: { default_base?: string };
  };
  expect(branchesReply.Ok?.default_base).toBe('develop');

  const created = owner(core, {
    op: 'worktree',
    operation: 'create',
    project: dir,
    path: null,
    branch: 'feat-from-develop',
    base: '',
    label: 'feat-from-develop',
  }) as { Ok?: { worktrees?: { branch: string; path: string }[] } };
  const wt = created.Ok?.worktrees?.find((w) => w.branch === 'feat-from-develop');
  expect(wt).toBeTruthy();
  expect(git(wt!.path, 'rev-parse', 'HEAD')).toBe(developSha);

  // Reset clears Place.default_branch back to Automatic.
  await app.getByRole('button', { name: /Reset.*Default branch/i }).click();
  await expect(app.getByRole('combobox', { name: 'Default branch', exact: true })).toHaveValue('');
  const afterReset = owner(core, { op: 'task', operation: 'list', project: dir, all: true }) as {
    Ok?: { place?: { default_branch?: string | null } };
  };
  expect(afterReset.Ok?.place?.default_branch ?? null).toBeNull();
});

test('O-267: per-host mute alerts switch in Environments syncs with alertMachines and Notifications', async ({ app, core }) => {
  const machines = [
    {
      machine: 'macbook',
      host: 'macbook.local',
      user: 'me',
      port: 22,
      keys: [],
      fingerprint: null,
      role_note: 'Build host',
      max_workers: 4,
      active_workers: 0,
      channel: { state: 'up', since_ms: 1_700_000_000_000, remote_version: '0.1.101', remote_protocol: 2, local_protocol: 2 },
    },
  ];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (msg.request?.op === 'machine_details') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: { label: 'This Mac', active_workers: 0 }, machines } } }));
        return;
      }
      // The Machines page draws its map from the fleet status (no label); the row's channel stands in for the link.
      if (msg.request?.op === 'machine_status' && !msg.request.label) {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machines', machines: machines.map((m) => ({ machine: m.machine, status: 'up', channel: m.channel, access: 'approval-required', projects: {} })) } } }));
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });

  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'machines');

  // The switch is in the machine's inline detail panel, under Connection.
  const row = app.locator('article[data-machine="macbook"]');
  await openRow(app, 'macbook');

  const muteSwitch = row.getByRole('switch', { name: 'Mute alerts from macbook' });
  await expect(muteSwitch).toBeVisible();
  await expect(muteSwitch).not.toBeChecked();

  // Mute macbook from Environments row.
  await muteSwitch.click();
  await expect(muteSwitch).toBeChecked();

  // Verify Notifications > Alerts per machine reflects the same alertMachines store (unchecked = muted).
  await goPage(app, 'alerts');
  const notifySwitch = app.getByRole('switch', { name: 'Alerts from macbook' });
  await expect(notifySwitch).not.toBeChecked();

  // Unmute from Environments row and confirm Notifications re-enables.
  await goPage(app, 'machines');
  await openRow(app, 'macbook');
  await row.getByRole('switch', { name: 'Mute alerts from macbook' }).click();
  await expect(row.getByRole('switch', { name: 'Mute alerts from macbook' })).not.toBeChecked();

  await goPage(app, 'alerts');
  await expect(app.getByRole('switch', { name: 'Alerts from macbook' })).toBeChecked();
});
