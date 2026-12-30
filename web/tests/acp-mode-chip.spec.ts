// ACP composer permission-mode chip: shows current canonical mode, switches live for advertised
// `availableModes`, marks launch-only modes as `Applies after restart` (updating stored startup mode
// only), and enforces `Allow Full access` off in both UI and core.
import fs from 'node:fs';
import path from 'node:path';
import type { Session } from '../src/types';
import { agentsToml, fakeAcp, owner, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, test, type Core } from './fixtures';

function startFakeAcp(core: Core, name: string, modes: string[]) {
  const cmd = fakeAcp(core, name, `${name} 1.5.28`, modes);
  fs.writeFileSync(agentsToml(core), tomlEntry(name, cmd));
  const hash = ownerOk(core, { op: 'acp_agent_status', name }).view.hash as string;
  ownerOk(core, { op: 'acp_agent_grant', name, hash });
  const id = owner(core, {
    op: 'start',
    session: { kind: 'acp', project: core.project('demo'), args: [name], model: null, effort: null, resume: null },
  }).Ok!.session.id as string;
  return { id, log: path.join(core.home, `${name}.log`) };
}

function loggedMethods(log: string, method: string): Record<string, any>[] {
  if (!fs.existsSync(log)) return [];
  return fs
    .readFileSync(log, 'utf8')
    .split('\n')
    .flatMap((line) => {
      try {
        const msg = JSON.parse(line);
        return msg.method === method ? [msg] : [];
      } catch {
        return [];
      }
    });
}

test('acp_composer_mode_chip_live_and_restart_and_allow_full_lock', async ({ app, core }) => {
  const { id, log } = startFakeAcp(core, 'antigravity', ['modes:request-review,accept-edits,plan']);
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state).toBe('running');

  await openWindow(app);
  await app.locator(`.tab[data-tab="${id}"]`).click();

  // Chip renders current canonical mode (`Manual`).
  const chip = app.locator('.composer .chips').getByRole('button', { name: /Permission mode/ });
  await expect(chip).toBeVisible();
  await expect(chip).toHaveAttribute('data-mode', 'manual');
  await expect(chip).toContainText('Manual');

  // Open menu: live modes vs launch-only modes (`Applies after restart`).
  await chip.click();
  const menu = app.getByRole('menu', { name: 'Permission modes' });
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('menuitemradio', { name: /Manual/ })).toHaveAttribute('aria-checked', 'true');
  await expect(menu.getByRole('menuitemradio', { name: /Plan/ })).toHaveAttribute('data-live', 'true');
  await expect(menu.getByRole('menuitemradio', { name: /Full access/ })).toContainText('Applies after restart');

  // Pick live mode (`Plan`) -> sends `session/set_mode` RPC and updates chip to `Plan`.
  await menu.getByRole('menuitemradio', { name: /Plan/ }).click();
  await expect(chip).toHaveAttribute('data-mode', 'plan');
  await expect(chip).toContainText('Plan');
  await expect.poll(() => loggedMethods(log, 'session/set_mode').map((m) => m.params.modeId)).toEqual(['plan']);

  // Pick launch-only mode (`Full access`) -> updates stored startup permission, shows `Applies after restart`,
  // sends NO additional `session/set_mode` RPC, and keeps current live chip at `Plan`.
  await chip.click();
  await app.getByRole('menu', { name: 'Permission modes' }).getByRole('menuitemradio', { name: /Full access/ }).click();
  await expect(app.locator('.composer .chips .perm-note')).toContainText('Applies after restart');
  await expect(chip).toHaveAttribute('data-mode', 'plan');
  expect(loggedMethods(log, 'session/set_mode')).toHaveLength(1);
  const perms = ownerOk(core, { op: 'agent_permission_get' });
  expect(perms.acp_agents.antigravity).toBe('full-access');

  // Reopen menu while Full access is pendingRestart: `Applies after restart` appears once (no duplicate subtitle).
  await chip.click();
  const pendingRow = app.getByRole('menu', { name: 'Permission modes' }).getByRole('menuitemradio', { name: /Full access/ });
  const pendingText = (await pendingRow.textContent()) ?? '';
  expect(pendingText.match(/Applies after restart/g)?.length ?? 0).toBe(1);
  await app.keyboard.press('Escape');

  // Turn Allow Full access OFF -> Full access row is disabled with Settings lock note, and core refuses direct RPC.
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'permissions.allow_full_access': false } } });
  await chip.click();
  const lockedRow = app.getByRole('menu', { name: 'Permission modes' }).getByRole('menuitemradio', { name: /Full access/ });
  await expect(lockedRow).toHaveAttribute('aria-disabled', 'true');
  await expect(app.getByRole('menu', { name: 'Permission modes' })).toContainText('Allow Full access in Settings.');
  const refused = owner(core, { op: 'set_mode', id, mode: 'full-access' });
  expect(refused.Err).toContain('Allow Full access is off');
});

test('acp_setting_current_live_mode_can_be_confirmed', async ({ app, core }) => {
  const { id } = startFakeAcp(core, 'talker', ['modes:request-review,accept-edits']);
  const frames: string[] = [];
  app.on('websocket', (ws) => ws.on('framesent', (f) => {
    if (typeof f.payload === 'string' && f.payload.includes('set_mode')) frames.push(f.payload);
  }));
  await openWindow(app);
  await app.locator(`.tab[data-tab="${id}"]`).click();
  const chip = app.locator('.composer .chips').getByRole('button', { name: /Permission mode/ });
  await expect(chip).toHaveAttribute('data-mode', 'manual');
  await chip.click();
  await app.getByRole('menuitemradio', { name: /Manual/, checked: true }).click();
  await expect.poll(() => frames.filter((f) => f.includes(id) && f.includes('manual'))).toHaveLength(1);
});
