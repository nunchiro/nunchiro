// Sidebar snapshot summary fields (children + by_machine), live working activity append (attention.activity),
// and the read-only project header location popover in single-machine and multi-machine views.
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, test } from './fixtures';
import { openQuiet } from './tree-seed';

type ChildCounts = { running: number; needs_you: number; failed: number };
type Patch = {
  st?: 'need' | 'fail' | 'work' | 'idle';
  kind?: 'claude' | 'codex';
  machine?: string;
  age?: number;
  activity?: string;
  children?: ChildCounts;
  by_machine?: Record<string, ChildCounts>;
};
type MachineSpec = {
  machine: string;
  access?: string;
  online?: boolean;
  projects?: Record<string, string>;
  active_workers?: number;
  max_workers?: number;
};

const MIN = 60_000;

async function setupHarness(app: Page, opts: { machines?: MachineSpec[]; runsOn?: string } = {}) {
  let patches: Record<string, Patch> = {};
  let last = '';
  const sockets: { send(m: string): void }[] = [];

  const apply = (raw: string) => {
    const msg = JSON.parse(raw);
    const now = Date.now();
    for (const s of msg.sessions ?? []) {
      const p = patches[s.label];
      if (!p) continue;
      const at = now - (p.age ?? 5) * MIN;
      const st = p.st ?? 'idle';
      Object.assign(s.attention, {
        working: st === 'work',
        waiting: st === 'need',
        failed: st === 'fail',
        stale: false,
        input_blocked: false,
        last_activity: at,
        working_since: st === 'work' ? at : 0,
      });
      if (p.activity !== undefined) s.attention.activity = p.activity;
      else delete s.attention.activity;
      if (p.kind) s.kind = p.kind;
      if (p.machine) s.machine = p.machine;
      if (p.children !== undefined) s.children = p.children;
      else delete s.children;
      if (p.by_machine !== undefined) s.by_machine = p.by_machine;
      else delete s.by_machine;
    }
    return JSON.stringify(msg);
  };

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    sockets.push(ws);
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { id: number; request?: { op: string; operation?: string; label?: string } }) : null;
      const r = frame?.request;
      const ok = (body: unknown) => ws.send(JSON.stringify({ id: frame!.id, response: { Ok: body } }));
      if (r?.op === 'machine_status' && !r.label) {
        return ok({
          type: 'machines',
          machines: (opts.machines ?? []).map((m) => ({
            status: 'x',
            machine: m.machine,
            access: m.access ?? 'full-access',
            channel: { state: m.online === false ? 'down' : 'up' },
            projects: m.projects ?? {},
            active_workers: m.active_workers ?? 0,
            max_workers: m.max_workers ?? 4,
          })),
          fleet: { runs_on: opts.runsOn === 'any' ? 'any' : 'this' },
        });
      }
      if (r?.op === 'task' && r.operation === 'list') {
        const runs = opts.runsOn;
        return ok({
          type: 'task',
          place: {
            runs_on: runs === 'this' || runs === 'any' ? runs : null,
            default_machine: runs && runs !== 'this' && runs !== 'any' ? runs : null,
          },
          items: [],
        });
      }
      server.send(m);
    });
    server.onMessage((m) => ws.send(typeof m === 'string' && JSON.parse(m).event === 'snapshot' ? apply((last = m)) : m));
  });

  return (next: Record<string, Patch>) => {
    patches = next;
    if (last) for (const ws of sockets) ws.send(apply(last));
  };
}

const row = (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"]`);
const head = (app: Page, name: string) => app.locator(`.tree .grp[data-project="${name}"] > .row.head`);

test('core_children_and_by_machine_drive_pill_ring_and_smart_pin', async ({ app, core }) => {
  openQuiet(core);
  const p = core.project('fleet-demo');
  const leadId = core.shell(p, 'lead-main').id;
  const soloId = core.wtShell(p, 'solo-job').id;
  const machines: MachineSpec[] = [
    { machine: 'macbook', access: 'full-access', projects: { [p]: '/remote/fleet-demo' } },
    { machine: 'studio', access: 'full-access', projects: { [p]: '/studio/fleet-demo' } },
  ];
  const set = await setupHarness(app, { machines });
  await openWindow(app, {}, core);

  // Core supplies children + by_machine with zero client-side child rows in the snapshot.
  set({
    'lead-main': {
      st: 'work',
      kind: 'claude',
      age: 14,
      children: { running: 1, needs_you: 1, failed: 0 },
      by_machine: {
        'This Mac': { running: 1, needs_you: 0, failed: 0 },
        macbook: { running: 0, needs_you: 1, failed: 0 },
      },
    },
    'solo-job': { st: 'idle', kind: 'codex', age: 8 },
  });
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));

  const lead = row(app, leadId);
  await expect(lead).toHaveAttribute('data-lead', '');
  await expect(lead.locator('.cpill')).toHaveText('· 2');
  await expect(lead.locator('.cpill')).toHaveAttribute('data-tone', 'need');
  await expect(lead.locator('.lface')).toHaveAttribute('data-ring', 'need');

  // Filter to macbook: Lead stays pinned because by_machine.macbook has 1 live descendant.
  await app.locator('.mfilter').click();
  await app.getByRole('menuitemradio', { name: /macbook/ }).click();
  await app.mouse.move(1200, 700);
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await expect(row(app, soloId)).toHaveCount(0);
  await expect(lead).toHaveAttribute('data-pinned', '');

  // Filter to studio (0 descendants in by_machine): Lead is NOT pinned there.
  await app.locator('.mfilter').click();
  await app.getByRole('menuitemradio', { name: /studio/ }).click();
  await app.mouse.move(1200, 700);
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await expect(lead).toHaveCount(0);
});

test('live_working_activity_renders_inline_and_in_row_tip_without_row_shift', async ({ app, core }) => {
  openQuiet(core);
  const p = core.project('act-demo');
  const workId = core.wtShell(p, 'worker-a').id;
  const idleId = core.wtShell(p, 'worker-b').id;
  const set = await setupHarness(app);
  await openWindow(app, {}, core);

  set({
    'worker-a': { st: 'work', kind: 'claude', age: 3 },
    'worker-b': { st: 'idle', kind: 'claude', age: 10 },
  });
  const workRow = row(app, workId);
  await expect(workRow).toBeVisible();
  const baseHeight = Math.round((await workRow.boundingBox())!.height);
  const baseRight = await workRow.locator('.rslot .rslot-t').evaluate((e) => Math.round(e.getBoundingClientRect().right));

  // Inject live working activity.
  const activity = 'Bash: cargo test -p nunchiro-core';
  set({
    'worker-a': { st: 'work', kind: 'claude', age: 3, activity },
    'worker-b': { st: 'idle', kind: 'claude', age: 10 },
  });
  await expect(workRow).toHaveAttribute('data-activity', activity);
  await expect(workRow.locator('.tip .tip-act')).toHaveText(activity);

  // Row height and tabular right-column alignment (including across sibling idle row) remain identical.
  expect(Math.round((await workRow.boundingBox())!.height)).toBe(baseHeight);
  const nextRight = await workRow.locator('.rslot .rslot-t').evaluate((e) => Math.round(e.getBoundingClientRect().right));
  const idleRight = await row(app, idleId).locator('.rslot .rslot-t').evaluate((e) => Math.round(e.getBoundingClientRect().right));
  expect(nextRight).toBe(baseRight);
  expect(idleRight).toBe(baseRight);

  // Open the working Claude tab and verify inline activity append in `.wline .wact`.
  await workRow.click();
  const wact = app.locator(`.chat[data-session="${workId}"] .wline .wact`);
  await expect(wact).toBeVisible();
  await expect(wact).toHaveAttribute('aria-hidden', 'true');
  await expect(wact).toContainText(activity);
  expect(await wact.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true); // room enough, so nothing is cut

  // Clearing activity removes both the inline chat span and the row tip line.
  set({
    'worker-a': { st: 'work', kind: 'claude', age: 3 },
    'worker-b': { st: 'idle', kind: 'claude', age: 10 },
  });
  await expect(workRow).not.toHaveAttribute('data-activity');
  await expect(wact).toHaveCount(0);
});

test('location_popover_has_no_edit_control_and_supports_single_and_multi_machine', async ({ app, core }) => {
  openQuiet(core);
  const p = core.project('loc-demo');
  core.shell(p, 'main-run');
  const machines: MachineSpec[] = [];
  const set = await setupHarness(app, { machines, runsOn: 'any' });
  await openWindow(app, {}, core);
  set({ 'main-run': { st: 'work', kind: 'claude', age: 2 } });

  // Single machine: hover project header, open `⋯` location popover, verify read-only & zero machine words.
  const h = head(app, 'loc-demo');
  await h.hover({ position: { x: 30, y: 8 } });
  const trigger = h.locator('[data-loc-trigger]');
  await expect(trigger).toBeVisible();
  await trigger.click();

  const pop = app.locator(`[data-loc-popover="${p}"]`);
  await expect(pop).toBeVisible();
  await expect(pop.locator('input, select, textarea, [contenteditable="true"]')).toHaveCount(0);
  await expect(pop).toContainText('loc-demo');
  await expect(pop.locator('.loc-branch')).toHaveCount(0);
  await expect(pop).toContainText('+ New session');
  await expect(pop).not.toContainText('Runs on');
  await expect(pop).not.toContainText('★');

  // Escape closes and returns focus to trigger.
  await app.keyboard.press('Escape');
  await expect(pop).toHaveCount(0);

  // Multi-machine: link online writable, read-only, offline, and no-folder machines.
  machines.push(
    { machine: 'macbook', access: 'full-access', online: true, projects: { [p]: '/remote/loc-demo' }, active_workers: 1, max_workers: 4 },
    { machine: 'viewer', access: 'read-only', online: true, projects: { [p]: '/ro/loc-demo' } },
    { machine: 'studio', access: 'full-access', online: true, projects: {} },
  );
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));
  await expect(app.locator('.mfilter')).toBeVisible();

  await h.hover({ position: { x: 30, y: 8 } });
  await trigger.click();
  await expect(pop).toBeVisible();

  // Strictly read-only: zero edit controls.
  await expect(pop.locator('input, select, textarea, [contenteditable="true"]')).toHaveCount(0);
  await expect(pop).toContainText('Runs on');
  await expect(pop).toContainText('Balanced');
  await expect(pop).toContainText('This Mac');
  await expect(pop).toContainText('(Home)');
  await expect(pop).toContainText('macbook');
  await expect(pop).toContainText('Read only link');
  await expect(pop).toContainText('No folder');

  // Expand `+ New session on…` and verify Read only row is disabled with explicit reason.
  await pop.getByRole('button', { name: '+ New session on…' }).click();
  const roTarget = pop.locator('[data-start-target="viewer"]');
  await expect(roTarget).toBeDisabled();
  await expect(roTarget).toContainText('Read only link. Change it in Settings > Machines.');
  // The row stays in the Tab order so a keyboard or VoiceOver user reaches its reason; a click on it starts nothing; and the
  // reason keeps full strength (a native `disabled` took it out of the Tab order and dimmed it to 0.45).
  expect(await roTarget.evaluate((el) => (el as HTMLButtonElement).disabled)).toBe(false);
  await expect(roTarget).toHaveAttribute('aria-disabled', 'true');
  await expect(roTarget).toHaveCSS('opacity', '1');
  await expect(roTarget.locator('.loc-tsub')).toHaveCSS('opacity', '1');
  await roTarget.focus();
  await expect(roTarget).toBeFocused();
  await roTarget.click({ force: true });
  await expect(pop).toBeVisible();

  // Popover stays clamped inside viewport bounds.
  const box = (await pop.boundingBox())!;
  const vp = app.viewportSize()!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.y).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(vp.width + 1);
  expect(box.y + box.height).toBeLessThanOrEqual(vp.height + 1);

  // Manage folders link opens Settings > Projects.
  await pop.getByRole('button', { name: 'Manage folders (Settings > Projects)' }).click();
  await expect(pop).toHaveCount(0);
  await expect(app.locator('.settings')).toBeVisible();
});

// The start picker marks a machine "Pinned" only when Runs on pins it: This Mac has no alias, so an unpinned project must
// not read as pinned to it (null === null).
async function openStartPicker(app: Page, core: Core, runsOn: string) {
  openQuiet(core);
  const p = core.project('loc-pin');
  core.shell(p, 'main-run');
  const machines: MachineSpec[] = [
    { machine: 'macbook', access: 'full-access', online: true, projects: { [p]: '/remote/loc-pin' } },
    { machine: 'studio', access: 'full-access', online: true, projects: { [p]: '/studio/loc-pin' } },
  ];
  await setupHarness(app, { machines, runsOn });
  await openWindow(app, {}, core);
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));
  await expect(app.locator('.mfilter')).toBeVisible();
  const h = head(app, 'loc-pin');
  await h.hover({ position: { x: 30, y: 8 } });
  await h.locator('[data-loc-trigger]').click();
  const pop = app.locator(`[data-loc-popover="${p}"]`);
  await expect(pop).toBeVisible();
  await pop.getByRole('button', { name: '+ New session on…' }).click();
  return pop.locator('.loc-picker');
}

test('start_picker_shows_no_pinned_chip_when_nothing_is_pinned', async ({ app, core }) => {
  const picker = await openStartPicker(app, core, 'this');
  await expect(picker.locator('[data-start-target="this-mac"]')).toBeVisible();
  await expect(picker.locator('[data-start-target="macbook"]')).toBeVisible();
  await expect(picker.getByText('Pinned', { exact: true })).toHaveCount(0);
});

test('start_picker_marks_only_the_pinned_machine', async ({ app, core }) => {
  const picker = await openStartPicker(app, core, 'macbook');
  await expect(picker.locator('[data-start-target="macbook"]').getByText('Pinned', { exact: true })).toHaveCount(1);
  await expect(picker.locator('[data-start-target="this-mac"]').getByText('Pinned', { exact: true })).toHaveCount(0);
  await expect(picker.locator('[data-start-target="studio"]').getByText('Pinned', { exact: true })).toHaveCount(0);
});

test('location_popover_truncates_a_long_machine_name_and_keeps_the_path_column', async ({ app, core }) => {
  openQuiet(core);
  const p = core.project('loc-long');
  core.shell(p, 'main-run');
  const long = `studio-${'very-long-machine-name-'.repeat(3)}end`.slice(0, 80);
  const set = await setupHarness(app, { machines: [{ machine: long, access: 'full-access', online: true, projects: { [p]: '/remote/loc-long' } }], runsOn: 'any' });
  await openWindow(app, {}, core);
  set({ 'main-run': { st: 'work', kind: 'claude', age: 2 } });
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));
  await expect(app.locator('.mfilter')).toBeVisible();

  const h = head(app, 'loc-long');
  await h.hover({ position: { x: 30, y: 8 } });
  await h.locator('[data-loc-trigger]').click();
  const pop = app.locator(`[data-loc-popover="${p}"]`);
  await expect(pop).toBeVisible();

  // An 80 character name is cut with an ellipsis (its full text in the tooltip); the popover never scrolls sideways and the
  // path column keeps a real width.
  const row = pop.locator(`.loc-row[data-loc]`).filter({ hasText: long.slice(0, 20) });
  const name = row.locator('.loc-mname');
  await expect(name).toHaveAttribute('title', long);
  expect(await name.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
  expect(await pop.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect((await row.locator('.loc-path').boundingBox())!.width).toBeGreaterThan(40);
});
