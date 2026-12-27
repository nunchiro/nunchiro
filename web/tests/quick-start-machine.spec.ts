// The quick start keys (New terminal, Claude, Codex) from a session of a linked machine start on that machine, in that
// session's project there. The machine and its core are stood in for on the window's socket, as in remote-start-980; a
// start for this Mac is recorded and refused, so a wrong one is seen and nothing runs here.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { startOf } from './start-op';

type Req = { op: string; id?: string; label?: string; machine?: string; request?: Record<string, unknown> };
type Row = Record<string, unknown>;
const KEYS = { shell: 'Control+Shift+Backquote', claude: 'Shift+Meta+KeyC', codex: 'Shift+Meta+KeyO' } as const;
const WORKTREE = '/srv/app-wt';

/** `refuse`: the machine's core (or its link) answers a start with this error. `localCwd`: where alpha works.
 *  `samePath`: the machine's project has the path of this Mac's. */
async function wire(app: Page, core: Core, opts: { refuse?: string; localCwd?: string; samePath?: boolean } = {}) {
  core.shell(core.project('local'), 'alpha');
  const remote: Req[] = [];
  const local: Req[] = [];
  const rows: Row[] = [{ id: 'remote-1', kind: 'claude', model: 'opus', project: '/srv/app', cwd: WORKTREE, label: 'remote agent' }];
  if (opts.samePath) rows[0].project = rows[0].cwd = core.project('local');
  let like: Row = {};
  let linked = false; // the machine's rows come once the window is ready: `openWindow` compares its tabs with this Mac's
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const answer = (response: unknown) => ws.send(JSON.stringify({ id: msg.id, response }));
      const r = msg.request as Req | undefined;
      if (r?.op === 'machine_status' && !r.label) return answer({ Ok: { type: 'machines', machines: [{ machine: 'macbook', status: 'up', channel: { state: 'up', since_ms: 0 }, access: 'auto', projects: {} }] } });
      const start = r?.op === 'remote' ? startOf(r.request) : null;
      if (r && start) {
        remote.push(r);
        if (opts.refuse) return answer({ Err: opts.refuse });
        const s = start.session as Row;
        const row = { id: `remote-${rows.length + 1}`, kind: s.kind, project: s.project, cwd: (start.folder as string) ?? s.project, label: '' };
        rows.push(row);
        return answer({ Ok: { type: 'started', session: { ...like, ...row } } }); // that core's own row, with no machine on it
      }
      if (r && startOf(r)) return (local.push(r), answer({ Err: 'a start on this Mac' }));
      if (msg.chat?.startsWith?.('remote-')) return answer({ Err: 'unsupported_version: macbook runs an older Nunchiro without remote chat support' });
      if (msg.watch?.startsWith?.('remote-') || r?.id?.startsWith('remote-')) return answer({ Ok: { type: 'ack' } });
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event !== 'snapshot') return ws.send(raw);
      like = msg.sessions[0];
      const here = (msg.sessions as Row[]).map((s) => (s.label === 'alpha' && opts.localCwd ? { ...s, cwd: opts.localCwd } : s));
      ws.send(JSON.stringify({ ...msg, sessions: [...here, ...(linked ? rows : []).map((x) => ({ ...like, state: 'running', pending: [], ...x, machine: 'macbook' }))] }));
    });
  });
  await openWindow(app);
  linked = true;
  core.shell(core.project('local'), 'beta'); // a local change makes the core push a snapshot, with the machine's rows in it
  return { remote, local };
}
const front = (app: Page) => app.locator('.tabs [role="tab"][aria-selected="true"]');
/** Brings a session to the front through the palette. */
async function show(app: Page, name: string) {
  await app.keyboard.press('Meta+KeyK');
  await app.getByRole('dialog').getByRole('combobox').fill(name);
  await app.locator('#palette-list [data-command^="session.open."]').filter({ hasText: name }).first().click();
  await expect(front(app)).toContainText(name);
}
const session = (kind: string, project: string) => ({ kind, project, model: null, effort: null, resume: null });

for (const kind of ['shell', 'claude', 'codex'] as const)
  test(`quick_start_${kind}_follows_the_machine_in_front: it starts there, in that project, and nothing starts on this Mac`, async ({ app, core }) => {
    const { remote, local } = await wire(app, core);
    await show(app, 'remote agent');
    await app.keyboard.press(KEYS[kind]);
    await expect.poll(() => remote.length + local.length).toBe(1);
    expect(local).toEqual([]);
    // A terminal opens in the worktree of the session in front, as on this Mac; an agent in the project's folder.
    const request = { op: 'start', session: session(kind, '/srv/app'), ...(kind === 'shell' ? { folder: WORKTREE } : {}) };
    expect(remote).toEqual([{ op: 'remote', machine: 'macbook', request }]);
    // The new session is in front and known as that machine's: the next start goes there too.
    await expect(front(app)).not.toContainText('remote agent');
    await app.keyboard.press(KEYS[kind]);
    await expect.poll(() => remote.length + local.length).toBe(2);
    expect(local).toEqual([]);
    expect(remote[1]).toEqual(remote[0]);
  });

for (const [name, refuse] of [
  ['read_only', 'read_only_link: The link to macbook is Read only. Change it with `nunchiro machines link macbook --access manual` or in Settings > Machines.'],
  ['offline', 'machine macbook: SSH exit status: 255'],
  ['low_memory', 'This Mac is low on memory, so the new session was not started. Close something and try again, or start it anyway'],
] as const)
  test(`quick_start_refused_${name}: the machine's refusal is shown, and nothing starts on this Mac instead`, async ({ app, core }) => {
    const { remote, local } = await wire(app, core, { refuse });
    await show(app, 'remote agent');
    await app.keyboard.press(KEYS.shell);
    await expect(app.getByText(/Not started:/)).toBeVisible();
    await expect(app.getByRole('button', { name: 'Start anyway' })).toHaveCount(0); // this Mac's hold only, as in New tab
    expect(remote).toHaveLength(1);
    expect(local).toEqual([]);
  });

test('quick_start_on_this_mac_is_unchanged: a linked machine changes nothing for a session of this Mac', async ({ app, core }) => {
  const cwd = '/tmp/alpha-wt';
  const { remote, local } = await wire(app, core, { localCwd: cwd });
  const project = (core.cli('snapshot', '--json').sessions as { label: string; project: string }[]).find((s) => s.label === 'alpha')!.project;
  await show(app, 'alpha');
  await app.keyboard.press(KEYS.shell);
  await expect.poll(() => local.length).toBe(1);
  await app.keyboard.press(KEYS.claude);
  await expect.poll(() => local.length).toBe(2);
  expect(local).toEqual([
    { op: 'start_or_wait', start: { op: 'start', session: session('shell', project), folder: cwd } },
    { op: 'start_or_wait', start: { op: 'start', session: session('claude', project) } },
  ]);
  expect(remote).toEqual([]);
});

test('tree_plus_of_this_mac_stays_here: with the same folder path on both machines, the + of this Mac starts on this Mac', async ({ app, core }) => {
  const { remote, local } = await wire(app, core, { samePath: true });
  await show(app, 'remote agent');
  await app.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menu', { name: 'View options' }).getByRole('menuitemradio', { name: 'Machine' }).click();
  await app.keyboard.press('Escape');
  const head = app.getByRole('navigation', { name: 'Projects' }).getByRole('group', { name: 'This Mac', exact: true }).locator('.grp[data-project="local"] .row.head');
  await head.hover();
  await head.locator('.padd:not(.wtadd)').click();
  await expect.poll(() => local.length + remote.length).toBe(1);
  expect(remote).toEqual([]);
});
