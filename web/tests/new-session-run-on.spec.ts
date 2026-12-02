// Phase 3 PR 3: New tab's Run on picks This Mac or a paired machine (its access level beside it; a machine that is not
// connected is listed but cannot be picked). A machine starts in the project's bound folder there, through the core's
// `remote` wrapper; with no binding the folder is typed. The machines and the remote core are stood in for on the socket.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { startOf } from './start-op';

type Sent = { op: string; machine?: string; request?: { op: string; session: Record<string, unknown> } };
async function wire(app: Page, core: Core, machines: (local: string) => unknown[]) {
  const sent: Sent[] = [];
  const local = (core.cli('snapshot', '--json').sessions as { project: string }[])[0]!.project;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as Sent | undefined;
      if (r?.op === 'machine_status') return ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machines', machines: machines(local) } } }));
      const start = r?.op === 'remote' ? startOf(r.request) : null;
      if (r && start) {
        sent.push(r);
        const like = (core.cli('snapshot', '--json').sessions as Record<string, unknown>[])[0];
        return ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'started', session: { ...like, id: 'remote-1', kind: start.session.kind, project: start.session.project, cwd: start.session.project, label: '' } } } }));
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
  await openWindow(app);
  await app.evaluate((project) => window.dispatchEvent(new CustomEvent('nunchiro:session.new', { detail: { project } })), local);
  const list = app.getByRole('dialog', { name: 'New tab', exact: true });
  return { sent, list, runOn: list.getByRole('combobox', { name: 'Run on', exact: true }) };
}
const up = { state: 'up', since_ms: 0 };
const PAIRED = (local: string) => [
  { machine: 'macbook', status: 'x', channel: up, access: 'auto', projects: { [local]: '/srv/app' } },
  { machine: 'studio', status: 'x', channel: { state: 'down', since_ms: 0 } },
];

test('run_on_lists_this_mac_and_machines_with_down_ones_disabled', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  const { list, runOn } = await wire(app, core, PAIRED);
  await expect(runOn).toHaveValue('');
  await expect(runOn.locator('option')).toHaveText(['This Mac', 'macbook · Auto', 'studio · Approval required (not connected)']);
  await expect(runOn.locator('option[value="studio"]')).toHaveJSProperty('disabled', true);
  await expect(runOn.locator('option[value="macbook"]')).toHaveJSProperty('disabled', false);
  await expect(list.locator('.nt-in')).toHaveText('in local');
});

test('picking_a_machine_uses_the_bound_folder_and_sends_remote_start', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  const { sent, list, runOn } = await wire(app, core, PAIRED);
  await runOn.selectOption('macbook');
  await expect(list.locator('.nt-in')).toHaveText('in app on macbook');
  // Back to This Mac gives the local folder again.
  await runOn.selectOption('');
  await expect(list.locator('.nt-in')).toHaveText('in local');
  await runOn.selectOption('macbook');
  await list.getByRole('option', { name: 'Claude', exact: true }).click();
  await expect(list).toHaveCount(0);
  expect(sent).toEqual([{ op: 'remote', machine: 'macbook', request: { op: 'start', session: { kind: 'claude', project: '/srv/app', model: null, effort: null, resume: null } } }]);
});

test('no_binding_asks_for_a_folder', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  const { sent, list, runOn } = await wire(app, core, () => [{ machine: 'mini', status: 'x', channel: up }]);
  await expect(runOn.locator('option[value="mini"]')).toHaveText('mini · Approval required');
  await runOn.selectOption('mini');
  await expect(list.locator('.nt-in')).toHaveText('No folder yet. Choose one to start an agent.');
  await list.getByRole('option', { name: 'Claude', exact: true }).click();
  await expect(list.getByRole('alert')).toContainText('No folder yet');
  expect(sent).toEqual([]);
  // A typed full path is the folder on the machine; this Mac's tree gets nothing.
  await list.getByRole('combobox', { name: 'Search tabs, history, files, URLs and agents', exact: true }).fill('/srv/other');
  await list.getByRole('option', { name: '/srv/other' }).click();
  await expect(list.locator('.nt-in')).toHaveText('in other on mini');
  await list.getByRole('option', { name: 'Claude', exact: true }).click();
  await expect(list).toHaveCount(0);
  expect(sent).toEqual([{ op: 'remote', machine: 'mini', request: { op: 'start', session: { kind: 'claude', project: '/srv/other', model: null, effort: null, resume: null } } }]);
  expect(JSON.stringify(core.cli('snapshot', '--json'))).not.toContain('/srv/other');
});
