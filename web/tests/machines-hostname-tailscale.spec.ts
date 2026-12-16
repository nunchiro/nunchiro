// Real local machine hostname default + subtle This Mac badge, Tailscale peer discovery in Link modal,
// and honest Tailscale transport labels on Map edges and MachineDetail Connection sections.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

type Spec = {
  alias: string;
  host?: string;
  transport?: string;
  linkTransport?: string;
  linkToId?: string;
  state?: string;
  access?: string;
  latency?: number;
};

type AliasCand = {
  name: string;
  host?: string;
  user?: string;
  source?: 'ssh' | 'tailscale';
  transport?: 'ssh' | 'tailscale';
  online?: boolean;
  tailscale_ip?: string;
};

const health = (name: string, active = 0) => ({
  v: 1,
  at_ms: Date.now(),
  machine: { id: name, name, form: 'desktop', os: 'macos', os_version: '15.4', arch: 'arm64', nunchiro: '0.1.101', protocol: 2 },
  hw: { cores: 12, ram_gb: 32 },
  capacity: { limit: 256, limit_reason: 'pty', owner_max: null, suggested: 24, active, starting: 0, held: 0 },
  heavy: { slots: 2, source: 'auto', running: 0, waiting: 0 },
  health: {
    memory: { level: 'normal', free_pct: 55 },
    cpu: { load1: 1.2 },
    disk: [{ role: 'state', free_gb: 240, total_gb: 500, level: 'normal' }],
    power: null,
    signals: {},
  },
  provides: ['os:macos'],
  accepts: { new_workers: true, reasons: [] },
});

async function setupFleet(
  app: Page,
  specs: Spec[],
  opts: {
    localName?: string;
    localDisplayName?: string | null;
    aliases?: AliasCand[];
    onRemoteHealth?: (r: { machine?: string; user?: string }) => { ok?: unknown; err?: string } | null;
    onRemoteFolderProbe?: (r: { machine?: string; user?: string }) => Record<string, string[]>;
  } = {},
) {
  const sent: { op: string; [k: string]: unknown }[] = [];
  let localDisplayName = opts.localDisplayName ?? null;

  const statusRows = () =>
    specs.map((m) => ({
      machine: m.alias,
      status: 'reachable',
      error: null,
      channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2, latency_ms: m.latency ?? 42 },
      access: m.access ?? 'auto',
      projects: {},
      active_workers: 0,
      health: (m.state ?? 'up') === 'up' ? health(m.alias) : undefined,
      policy: { placement: 'normal', pacing: 'automatic', max_workers: null },
      folders: {},
    }));

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ok = (id: number, body: unknown) => ws.send(JSON.stringify({ id, response: { Ok: body } }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: { op: string; [k: string]: unknown } };
      const r = msg.request;
      if (r && ['machine_policy', 'remote', 'links', 'machine_status', 'machine_details', 'machine_aliases'].includes(r.op)) {
        sent.push(r);
      }
      if (r?.op === 'machine_status' && !r.label) {
        return ok(msg.id, {
          type: 'machines',
          machines: statusRows(),
          local: {
            label: 'This Mac',
            ...(localDisplayName ? { display_name: localDisplayName } : {}),
            ...(opts.localName ? { local_name: opts.localName } : {}),
            active_workers: 1,
            max_workers: null,
          },
          health: health(opts.localName ?? 'This Mac', 1),
          fleet: { runs_on: 'this' },
          totals: { writable_machines: 1 + specs.length, read_only_machines: 0, active_workers: 1, capacity: 24 },
        });
      }
      if (r?.op === 'machine_status') {
        return ok(msg.id, { type: 'machines', machines: statusRows().filter((m) => m.machine === r.label) });
      }
      if (r?.op === 'machine_details') {
        return ok(msg.id, {
          type: 'machine_details',
          machines: specs.map((m) => ({
            machine: m.alias,
            host: m.host ?? m.alias,
            user: 'alice',
            port: 22,
            keys: [],
            fingerprint: null,
            channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2, latency_ms: m.latency ?? 42 },
            access: m.access ?? 'auto',
            projects: {},
            ...(m.transport ? { transport: m.transport } : {}),
          })),
          local: {
            label: 'This Mac',
            ...(localDisplayName ? { display_name: localDisplayName } : {}),
            ...(opts.localName ? { local_name: opts.localName } : {}),
            active_workers: 1,
          },
        });
      }
      if (r?.op === 'links') {
        return ok(msg.id, {
          type: 'links',
          machine_id: 'local-uuid',
          links: specs.map((m) => ({
            from: 'local-uuid',
            to: m.linkToId ?? m.alias,
            alias: m.alias,
            access: m.access ?? 'auto',
            transport: m.linkTransport ?? 'ssh',
            state: 'standby',
            editable: true,
          })),
        });
      }
      if (r?.op === 'machine_aliases') {
        return ok(msg.id, { type: 'machine_aliases', aliases: opts.aliases ?? [] });
      }
      if (r?.op === 'machine_policy') {
        const action = r.action as { op?: string; target?: { kind?: string }; display_name?: string | null };
        if (action?.op === 'set' && action.target?.kind === 'this_mac' && 'display_name' in action) {
          localDisplayName = action.display_name?.trim() || null;
        }
        return ok(msg.id, { type: 'ack' });
      }
      if (r?.op === 'remote' && (r.request as { op?: string })?.op === 'health') {
        const custom = opts.onRemoteHealth?.({ machine: r.machine as string | undefined, user: r.user as string | undefined });
        if (custom?.err) return ws.send(JSON.stringify({ id: msg.id, response: { Err: custom.err } }));
        if (custom?.ok) return ok(msg.id, custom.ok);
        return ok(msg.id, { type: 'health', health: health(String(r.machine)) });
      }
      if (r?.op === 'remote' && (r.request as { op?: string })?.op === 'folder_probe') {
        const matches = opts.onRemoteFolderProbe?.({ machine: r.machine as string | undefined, user: r.user as string | undefined }) ?? {};
        return ok(msg.id, { type: 'folder_probe', probe: { matches, dirs_scanned: 1, truncated: false } });
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });

  return sent;
}

const openMachines = async (app: Page) => {
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'machines');
  await expect(app.locator('.machines-page')).toBeVisible();
};

test('local_hostname_default_and_this_mac_badge_across_map_list_detail_and_runs_on', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await setupFleet(
    app,
    [{ alias: 'macbook', host: '100.88.12.34', transport: 'tailscale', linkTransport: 'tailscale', linkToId: 'remote-uuid-1', latency: 87 }],
    { localName: 'Studio Mac mini' },
  );
  await openMachines(app);

  const page = app.locator('.machines-page');
  const localNode = page.locator('[data-machine-node="this-mac"]');
  await expect(localNode.locator('.mach-node-name')).toHaveText('Studio Mac mini');
  await expect(localNode.locator('[data-local-badge]')).toHaveText('This Mac');

  // New work runs on dropdown clearly identifies both the machine name and This Mac.
  const runsOn = page.locator('#mach-runs-on');
  await expect(runsOn.locator('option[value="this"]')).toHaveText('Studio Mac mini (This Mac)');

  // Detail panel shows real machine name + subtle This Mac badge, and uses real hostname as rename placeholder.
  await localNode.click();
  const detail = page.locator('[data-machine-detail="this-mac"]');
  await expect(detail.locator('.mach-dh h3')).toHaveText('Studio Mac mini');
  await expect(detail.locator('.mach-dh [data-local-badge]')).toHaveText('This Mac');
  const nameInput = detail.getByRole('textbox', { name: 'Display name', exact: true });
  await expect(nameInput).toHaveAttribute('placeholder', 'Studio Mac mini');

  // Custom rename updates name while keeping the subtle This Mac badge.
  await nameInput.fill('Desk Mini');
  await detail.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(localNode.locator('.mach-node-name')).toHaveText('Desk Mini');
  await expect(localNode.locator('[data-local-badge]')).toHaveText('This Mac');
  await expect(runsOn.locator('option[value="this"]')).toHaveText('Desk Mini (This Mac)');

  // List view shows custom name + subtle This Mac badge too.
  await page.getByRole('group', { name: 'View' }).getByRole('button', { name: 'List', exact: true }).click();
  await expect(page.locator('[data-machine-item="this-mac"] b')).toHaveText('Desk Mini');
  await expect(page.locator('[data-machine-item="this-mac"] [data-local-badge]')).toHaveText('This Mac');
});

test('tailscale_peers_searchable_in_link_modal_and_honest_transport_labels', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  const sent = await setupFleet(
    app,
    [
      {
        alias: 'macbook',
        host: 'macbook.local',
        transport: 'tailscale',
        linkTransport: 'ssh',
        linkToId: 'uuid-mbp',
        latency: 124,
      },
      {
        alias: 'lan-box',
        host: '192.168.1.40',
        transport: 'ssh',
        linkTransport: 'ssh',
        linkToId: 'uuid-lan',
        latency: 4,
      },
    ],
    {
      localName: 'Office Mini',
      aliases: [
        { name: 'build-ssh', host: 'build.internal', source: 'ssh' },
        {
          name: 'travel-air',
          host: 'travel-air.tail1234.ts.net',
          source: 'tailscale',
          transport: 'tailscale',
          online: true,
          tailscale_ip: '100.99.2.7',
        },
      ],
    },
  );
  await openMachines(app);

  const page = app.locator('.machines-page');
  // Map edge capsules honestly report Tailscale vs SSH (even when link.to is a UUID machine id).
  await expect(page.locator('[data-edge="macbook"] .mach-edge-transport')).toHaveText('Tailscale · 124ms');
  await expect(page.locator('[data-edge="lan-box"] .mach-edge-transport')).toHaveText('SSH · 4ms');

  // Detail Connection section honestly reports Tailscale with latency.
  await page.locator('[data-machine-node="macbook"]').click();
  const mbpDetail = page.locator('[data-machine-detail="macbook"]');
  await mbpDetail.getByRole('button', { name: /^Connection/ }).click();
  await expect(mbpDetail.locator('.machine-kv')).toContainText('Tailscale · 124 ms');

  // + Link a machine modal lists and filters Tailscale peers alongside SSH aliases, with optional SSH user.
  await app.getByRole('button', { name: 'Link a machine', exact: true }).click();
  const modal = app.getByRole('dialog', { name: /^Link This Mac to/ });
  await expect(modal).toBeVisible();
  const filterInput = modal.getByRole('searchbox', { name: 'Search SSH aliases or Tailscale peers' });
  await filterInput.fill('100.99.2.7');
  const select = modal.getByRole('combobox', { name: 'Machine', exact: true });
  await expect(select.locator('optgroup[label="Found on Tailscale"] option')).toHaveCount(1);
  await expect(select.locator('optgroup[label="Found in SSH config"]')).toHaveCount(0);
  await select.selectOption('cand:travel-air');
  await expect(modal.locator('[data-tailscale-badge]')).toHaveText('Tailscale');
  await modal.getByRole('textbox', { name: 'SSH user (optional)' }).fill('devuser');
  await modal.getByRole('button', { name: 'Link', exact: true }).click();
  await expect.poll(() => sent.filter((r) => r.op === 'machine_policy').map((r) => r.action)).toContainEqual({
    op: 'link',
    to: 'travel-air',
    host: 'travel-air.tail1234.ts.net',
    user: 'devuser',
    transport: 'ssh+tailscale',
    access: 'approval-required',
  });
});

test('unseen_tailscale_host_key_shows_terminal_command_check_again_and_user_reprobe', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  let healthAttempt = 0;
  const sent = await setupFleet(
    app,
    [
      {
        alias: 'box.tail1234.ts.net',
        host: '192.168.1.5',
        transport: undefined,
        linkTransport: 'ssh',
        latency: 5,
      },
    ],
    {
      aliases: [
        {
          name: 'travel-air',
          host: 'travel-air.tail1234.ts.net',
          source: 'tailscale',
          transport: 'tailscale',
          online: true,
          tailscale_ip: '100.99.2.7',
        },
      ],
      onRemoteHealth: ({ user }) => {
        healthAttempt += 1;
        if (healthAttempt === 1) {
          return { err: 'machine travel-air.tail1234.ts.net: SSH exit status: 255: Host key verification failed.' };
        }
        if (healthAttempt === 2 && !user) {
          return { err: 'machine travel-air.tail1234.ts.net: SSH exit status: 255: Permission denied (publickey).' };
        }
        return { ok: { type: 'health', health: health('travel-air') } };
      },
    },
  );
  await openMachines(app);

  const page = app.locator('.machines-page');
  // When local hostname falls back to "This Mac", no duplicate "This Mac" badge is rendered in Map, List, or Detail.
  await expect(page.locator('[data-machine-node="this-mac"] [data-local-badge]')).toHaveCount(0);
  await page.locator('[data-machine-node="this-mac"]').click();
  await expect(page.locator('[data-machine-detail="this-mac"] [data-local-badge]')).toHaveCount(0);
  await page.getByRole('group', { name: 'View' }).getByRole('button', { name: 'List', exact: true }).click();
  await expect(page.locator('[data-machine-item="this-mac"] [data-local-badge]')).toHaveCount(0);

  // Alias looks like Tailscale (*.ts.net), but explicit LAN host 192.168.1.5 keeps transport as SSH.
  await page.locator('[data-machine-item="box.tail1234.ts.net"]').click();
  const lanDetail = page.locator('[data-machine-detail="box.tail1234.ts.net"]');
  await lanDetail.getByRole('button', { name: /^Connection/ }).click();
  await expect(lanDetail.locator('.machine-kv')).toContainText('SSH · 5 ms');
  await expect(lanDetail.locator('.machine-kv')).not.toContainText('Tailscale');

  // Unseen Tailscale host key shows clear reason, copyable ssh command, and Check again button.
  await app.getByRole('button', { name: 'Link a machine', exact: true }).click();
  const modal = app.getByRole('dialog', { name: /^Link This Mac to/ });
  const select = modal.getByRole('combobox', { name: 'Machine', exact: true });
  await select.selectOption('cand:travel-air');
  const checkBox = modal.locator('.mach-check');
  await expect(checkBox).toContainText('SSH host key is not trusted yet');
  await expect(checkBox).not.toContainText('host key changed');
  await expect(checkBox.locator('code')).toHaveText('ssh travel-air.tail1234.ts.net');

  // Clicking Check again re-runs the probe; entering SSH user re-probes with that user and succeeds.
  await checkBox.getByRole('button', { name: 'Check again', exact: true }).click();
  await expect(checkBox).toContainText('did not accept your SSH key');
  await modal.getByRole('textbox', { name: 'SSH user (optional)' }).fill('devuser');
  await expect(checkBox).toContainText('Nunchiro 0.1.101');
  await expect.poll(() => sent.filter((r) => r.op === 'remote' && (r.request as { op?: string })?.op === 'health')).toContainEqual({
    op: 'remote',
    machine: 'travel-air.tail1234.ts.net',
    user: 'devuser',
    request: { op: 'health' },
  });

  // Other address (PairMachine) never offers a no-op "Use alias ..." button for Tailscale candidates.
  await select.selectOption('other');
  const hostInput = page.getByRole('combobox', { name: 'Host', exact: true });
  await hostInput.fill('travel-air.tail1234.ts.net');
  await expect(page.getByRole('button', { name: /Use alias travel-air/ })).toHaveCount(0);
});
