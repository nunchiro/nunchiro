// Sidebar tree redesign (docs/design/tree-and-permissions.md): two levels by default (project head, then Leads and
// standalone rows; children live in the Inspector's Lineage), one row grammar (left bar or Lead face ring, provider mark,
// the static `[time] [mark]` slot), four header bars, and machine controls only with two or more machines. The window
// talks to a real core; the socket patches each snapshot by session label and answers the machine and worktree reads.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { openQuiet } from './tree-seed';

type St = 'need' | 'fail' | 'work' | 'idle' | 'ended' | 'dead' | 'shut';
/** A patch by label: `parent` names another label; `age` in minutes; `asks` pending permission asks. */
type P = { st?: St; parent?: string; kind?: 'claude' | 'codex'; machine?: string; asks?: number; age?: number; children?: number };
type Machine = string | { machine: string; access: string };
type Opts = { now?: number; listed?: { project: string; path: string; label: string }[]; machines?: Machine[]; gone?: { project: string; name: string }[] };

const MIN = 60_000;

async function harness(app: Page, opts: Opts = {}) {
  let patches: Record<string, P> = {};
  let last = '';
  const sockets: { send(m: string): void }[] = [];
  const apply = (raw: string) => {
    const msg = JSON.parse(raw);
    const now = opts.now ?? Date.now();
    const id = (label: string) => (msg.sessions ?? []).find((s: { label: string }) => s.label === label)?.id;
    for (const s of msg.sessions ?? []) {
      const p = patches[s.label];
      if (!p) continue;
      const at = now - (p.age ?? 5) * MIN;
      const st = p.st ?? 'idle';
      Object.assign(s.attention, { working: st === 'work', waiting: st === 'need', failed: st === 'fail', stale: false, input_blocked: false, last_activity: at, working_since: st === 'work' ? at : 0 });
      if (p.kind) s.kind = p.kind;
      if (p.parent) s.parent = id(p.parent);
      if (p.machine) s.machine = p.machine;
      // `dead`: the core's own failed state, the agent gone (not a live session with a failure flag).
      if (st === 'dead') Object.assign(s, { state: 'failed', ended_at: at });
      // `shut`: closed by hand earlier today; it is a done item at once, with no 10 minutes as a row.
      if (st === 'shut') Object.assign(s, { state: 'closed', ended_at: at, closed_at: at });
      if (p.children !== undefined) s.children = { running: p.children, needs_you: 0, failed: 0 };
      if (st === 'ended') Object.assign(s, { state: 'exited', ended_at: at, started_at: at - 4 * MIN });
      const n = p.asks ?? (st === 'need' ? 1 : 0);
      s.pending = Array.from({ length: n }, (_, i) => ({ id: `d-${s.label}-${i}`, session_id: s.id, scope: s.project, kind: 'permission', text: `Run step ${i}`, choices: [], observed_at: at, actionable: false }));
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
      if (r?.op === 'machine_status' && !r.label) return ok({ type: 'machines', machines: (opts.machines ?? []).map((m) => ({ status: 'x', channel: { state: 'up' }, ...(typeof m === 'string' ? { machine: m, access: 'full' } : m) })) });
      if (r?.op === 'worktree' && r.operation === 'list' && (opts.gone || opts.listed))
        return ok({ type: 'worktree', worktrees: opts.listed ?? (opts.gone ?? []).map((g) => ({ project: g.project, path: `${g.project}/.wt/${g.name}`, branch: `feat/${g.name}`, label: g.name, missing: true })) });
      server.send(m);
    });
    server.onMessage((m) => ws.send(typeof m === 'string' && JSON.parse(m).event === 'snapshot' ? apply((last = m)) : m));
  });
  return (next: Record<string, P>) => {
    patches = next;
    if (last) for (const ws of sockets) ws.send(apply(last));
  };
}

/** One project: a Lead with three children (one waits, one works, one ended) and two standalone sessions. */
function nunchiro(core: Core) {
  openQuiet(core);
  const p = core.project('nunchiro');
  const ids = Object.fromEntries(['Lead SP2d', 'perf-probe', 'split-fix', 'old-done', 'notes', 'build'].map((l) => [l, (l === 'notes' || l === 'build' ? core.wtShell(p, l) : core.shell(p, l)).id]));
  const patch: Record<string, P> = {
    'Lead SP2d': { st: 'work', kind: 'claude', age: 102 },
    'perf-probe': { st: 'need', parent: 'Lead SP2d', age: 12 },
    'split-fix': { st: 'work', parent: 'Lead SP2d', kind: 'codex', age: 3 },
    'old-done': { st: 'ended', parent: 'Lead SP2d', age: 2 },
    notes: { st: 'idle', kind: 'claude', age: 42 },
    build: { st: 'work', age: 2 },
  };
  return { p, ids, patch };
}

const row = (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"]`);
const head = (app: Page, name: string) => app.locator(`.tree .grp[data-project="${name}"] > .row.head`);
const bars = (app: Page, name: string) => head(app, name).locator('.hbars');

async function viewMenu(app: Page) {
  await app.getByRole('button', { name: 'View options' }).click();
  return app.getByRole('menu', { name: 'View options' });
}

test('two_levels_by_default: children leave the sidebar; the Lead carries a face, a ring and a count pill; the toggle shows running children under it', async ({ app, core }) => {
  const { ids, patch } = nunchiro(core);
  const set = await harness(app);
  await openWindow(app, {}, core);
  set(patch);
  const lead = row(app, ids['Lead SP2d']);
  await expect(lead).toBeVisible();
  for (const kid of ['perf-probe', 'split-fix', 'old-done']) await expect(row(app, ids[kid]), kid).toHaveCount(0);
  await expect(row(app, ids.notes)).toBeVisible();
  // The Lead: a face with a ring, no left bar, the count of live children after its name.
  await expect(lead).toHaveAttribute('data-lead', '');
  await expect(lead.locator('.lface .face')).toHaveCount(1);
  await expect(lead.locator('.lface')).toHaveAttribute('data-ring', 'need'); // a waiting child turns the ring orange
  await expect(lead.locator('.cpill')).toHaveText('· 2');
  await expect(lead.locator('.cpill')).toHaveAttribute('data-tone', 'need');
  // Own state and child state stay apart: the Lead's slot is its own working time and mark.
  await expect(lead.locator('.rslot')).toHaveAttribute('data-mark', 'work');
  // The toggle: running children show under the Lead, indented, with the same grammar; the ended one stays out.
  const menu = await viewMenu(app);
  const toggle = menu.getByRole('menuitemcheckbox', { name: 'Show running subagents in sidebar' });
  await expect(toggle).toHaveAttribute('aria-checked', 'false');
  await toggle.click();
  const block = app.locator(`.tree .l2[data-owner="${ids['Lead SP2d']}"]`);
  await expect(block.locator('button.row.wt2')).toHaveCount(2);
  await expect(row(app, ids['old-done'])).toHaveCount(0);
  const [l, k] = [(await lead.boundingBox())!, (await row(app, ids['perf-probe']).boundingBox())!];
  expect(k.x).toBeGreaterThan(l.x);
  expect(k.y).toBeGreaterThan(l.y);
  await expect(row(app, ids['perf-probe'])).toHaveAttribute('data-mark', 'need');
  await expect(row(app, ids['split-fix']).locator('.pm svg')).toHaveCount(1); // the provider mark
  // Sorting keeps the block under its Lead: the standalone working row never sits between them.
  const order = await app.locator('.tree .grp[data-project="nunchiro"] button.row.wt2').evaluateAll((els) => els.map((e) => e.getAttribute('data-menu-session')));
  expect(order.indexOf(ids['perf-probe'])).toBe(order.indexOf(ids['Lead SP2d']) + 1);
  expect(order.indexOf(ids['split-fix'])).toBe(order.indexOf(ids['Lead SP2d']) + 2);
  // Off again: the children leave.
  await (await viewMenu(app)).getByRole('menuitemcheckbox', { name: 'Show running subagents in sidebar' }).click();
  await expect(block).toHaveCount(0);
});

test('row_slot_is_time_then_static_mark: A2, W53, M04 and the check; a count for two asks; no hand emoji, no animation', async ({ app, core }) => {
  openQuiet(core);
  const p = core.project('slots');
  const ids = Object.fromEntries(['asker', 'two-asks', 'worker', 'sleeper', 'finished', 'broken'].map((l) => [l, core.wtShell(p, l).id]));
  const set = await harness(app);
  await openWindow(app, {}, core);
  set({ asker: { st: 'need', age: 12 }, 'two-asks': { st: 'need', asks: 2, age: 30 }, worker: { st: 'work', age: 134 }, sleeper: { st: 'idle', age: 42 }, finished: { st: 'ended', age: 4 }, broken: { st: 'fail', age: 27 } });
  const slot = (id: string) => app.locator(`.tree [data-menu-session="${id}"] .rslot`);
  await expect(slot(ids.asker)).toHaveAttribute('data-mark', 'need');
  await expect(slot(ids.asker)).toHaveText('12m');
  await expect(slot(ids.asker)).toHaveAttribute('aria-label', 'Needs you · 12m');
  await expect(slot(ids['two-asks'])).toHaveText('2');
  await expect(slot(ids.worker)).toHaveAttribute('data-mark', 'work');
  await expect(slot(ids.worker)).toHaveText('2:14');
  await expect(slot(ids.sleeper)).toHaveAttribute('data-mark', 'idle');
  await expect(slot(ids.sleeper)).toHaveText('42m');
  await expect(slot(ids.finished)).toHaveAttribute('data-mark', 'done');
  await expect(slot(ids.finished)).toHaveText('4m');
  await expect(slot(ids.broken)).toHaveAttribute('data-mark', 'fail');
  // The slot ends the row; every icon slot is 14 px wide, so the times end on one vertical line.
  const rights = await app.locator('.tree .grp[data-project="slots"] .rslot .rslot-t').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().right)));
  expect(new Set(rights).size).toBe(1);
  const marks = await app.locator('.tree .grp[data-project="slots"] .rslot .smark').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().width)));
  expect(marks.every((w) => w === 14)).toBe(true);
  // Quiet: no hand emoji, no hand icon, no spinning arc, and nothing in a row animates.
  await expect(app.locator('.tree')).not.toContainText('✋');
  await expect(app.locator('.tree [data-icon="hand"], .tree .arc, .tree .sw, .tree .two')).toHaveCount(0);
  const moving = await app.locator('.tree .row.wt2, .tree .row.wt2 *').evaluateAll((els) => els.filter((e) => getComputedStyle(e).animationName !== 'none' || getComputedStyle(e, '::before').animationName !== 'none').length);
  expect(moving).toBe(0);
});

test('head_bars: blue, orange, red, green in that order; 1 is a bare bar, 2+ has a number; dim open, full folded; jump, popover and Clean N merged', async ({ app, core }) => {
  const { p, ids, patch } = nunchiro(core);
  core.wtShell(p, 'crash');
  const set = await harness(app, { gone: [{ project: p, name: 'merged-a' }] });
  await openWindow(app, {}, core);
  set({ ...patch, crash: { st: 'fail', age: 27 } });
  const b = bars(app, 'nunchiro');
  // Working: the Lead, split-fix (a hidden child) and build: hidden children count.
  await expect(b.locator('.hb')).toHaveCount(4);
  expect(await b.locator('.hb').evaluateAll((els) => els.map((e) => e.getAttribute('data-tone')))).toEqual(['work', 'need', 'fail', 'done']);
  await expect(b.locator('.hb[data-tone="work"]')).toHaveText('3');
  await expect(b.locator('.hb[data-tone="need"]')).toHaveText(''); // 1: the bare bar
  await expect(b.locator('.hb[data-tone="fail"]')).toHaveText('');
  // Expanded: the bar glyphs dim to 40% while the counts (text) stay at full strength in --muted; folded: full, with the orange wash.
  const glyph = b.locator('.hb[data-tone="work"] > i');
  const count = b.locator('.hb[data-tone="work"] .hbn');
  await expect(glyph).toHaveCSS('opacity', '0.4');
  await expect(count).toHaveCSS('opacity', '1');
  await expect(count).toHaveCSS('color', await app.evaluate(() => { const e = document.createElement('i'); e.style.color = 'var(--muted)'; document.body.append(e); const c = getComputedStyle(e).color; e.remove(); return c; }));
  await head(app, 'nunchiro').locator('.chev').click();
  await expect(glyph).toHaveCSS('opacity', '1');
  await expect(head(app, 'nunchiro')).toHaveAttribute('data-wash', 'need');
  // One waiting item: the bar jumps to it; a hidden child opens its thread and its Lead row is the selected one.
  await b.locator('.hb[data-tone="need"]').click();
  await expect(app.locator(`[role="tab"][data-tab="${ids['perf-probe']}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(row(app, ids['Lead SP2d'])).toHaveAttribute('aria-current', 'true');
  // Two or more: a popover. Blue lists Level 1 rows only: the working child counts in the bar and shows as its Lead's pill.
  await b.locator('.hb[data-tone="work"]').click();
  const pop = app.getByRole('dialog', { name: /working/i });
  await expect(pop.locator('.hpop-row')).toHaveCount(2);
  await expect(pop.locator('.hpop-row[data-child]')).toHaveCount(0);
  await expect(pop.locator(`.hpop-row[data-row="${ids['Lead SP2d']}"] .cpill`)).toHaveCount(1);
  await expect(pop.locator(`.hpop-row[data-row="${ids['build']}"]`)).toHaveCount(1);
  await app.keyboard.press('Escape');
  await expect(pop).toHaveCount(0);
  // Done: always a popover, with one-click Clean N merged at its foot.
  await b.locator('.hb[data-tone="done"]').click();
  const done = app.getByRole('dialog', { name: /done/i });
  await expect(done.getByRole('button', { name: 'Clean 1 merged' })).toBeVisible();
});

test('machines: none of it with one Mac; with two, a filter that hides rows but never changes the bars, Group by Machine as a band, a pill on remote rows', async ({ app, core }) => {
  const { p, ids, patch } = nunchiro(core);
  const bench = core.wtShell(p, 'remote-bench');
  ids['remote-bench'] = bench.id;
  ids['remote-ask'] = core.wtShell(p, 'remote-ask').id;
  const machines: string[] = [];
  // This Mac also lists the same path. Its empty local row must not replace the remote session.
  const set = await harness(app, { machines, listed: [{ project: p, path: bench.cwd, label: 'local-bench' }] });
  await openWindow(app, {}, core);
  set({ ...patch, 'remote-bench': { st: 'work', age: 8 } });
  // One machine: no filter, no machine word, no pill; the View menu holds the toggle only.
  await expect(row(app, ids['Lead SP2d'])).toBeVisible();
  await expect(app.locator('.mfilter')).toHaveCount(0);
  await expect(app.locator('.tree .mach')).toHaveCount(0);
  await expect(app.locator('.tree .mach-pill')).toHaveCount(0);
  let menu = await viewMenu(app);
  await expect(menu.getByRole('menuitemradio')).toHaveCount(0);
  await app.keyboard.press('Escape');
  // Escape returns focus to View options. Release the tree before changing the fleet.
  await letGo(app);
  // A second machine links (the fleet is read again on a machine change).
  machines.push('macbook');
  set({ ...patch, 'remote-bench': { st: 'work', machine: 'macbook', age: 8 }, 'remote-ask': { st: 'need', machine: 'macbook', age: 4 }, 'split-fix': { ...patch['split-fix'], machine: 'macbook' } });
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));
  const filter = app.locator('.mfilter');
  await expect(filter).toHaveText(/All machines \(2\)/);
  // The top row's controls stay inside the sidebar with the filter added (they wrap rather than run past the edge).
  const over = await app.locator('.dock.l > .ph').evaluate((ph) => Math.round(Math.max(...[...ph.querySelectorAll('.r > *')].map((e) => e.getBoundingClientRect().right)) - ph.getBoundingClientRect().right));
  expect(over).toBeLessThanOrEqual(0);
  await expect(row(app, ids['remote-bench']).locator('.mach-pill')).toHaveText('macbook');
  await expect(row(app, ids['Lead SP2d']).locator('.mach-pill')).toHaveCount(0); // a Lead never takes a pill
  const before = await bars(app, 'nunchiro').innerText();
  // Filter to macbook: This Mac's rows hide; the Lead stays as a pin (one of its workers runs there); bars unchanged.
  await filter.click();
  await app.getByRole('menuitemradio', { name: /macbook/ }).click();
  await expect(row(app, ids.notes)).toHaveCount(0);
  await expect(row(app, ids['remote-bench'])).toBeVisible();
  await expect(row(app, ids['remote-bench']).locator('.mach-pill')).toHaveCount(0); // on the context machine
  await expect(row(app, ids['Lead SP2d'])).toHaveAttribute('data-pinned', '');
  expect(await bars(app, 'nunchiro').innerText()).toBe(before);
  // Back to all, then Group by Machine: a band per machine, no extra indent.
  await filter.click();
  await app.getByRole('menuitemradio', { name: /All machines/ }).click();
  // Measured from the tree's own left edge: the band must add no indent inside the tree.
  const inTree = () => row(app, ids.notes).evaluate((e) => Math.round(e.getBoundingClientRect().x - e.closest('nav')!.getBoundingClientRect().x));
  const x = await inTree();
  menu = await viewMenu(app);
  await menu.getByRole('menuitemradio', { name: 'Machine' }).click();
  await expect(app.locator('.tree .mach')).toHaveCount(2);
  expect(await inTree()).toBe(x);
  // A remote session's waiting row is drawn in its own machine's band only, never under This Mac's head.
  // The tree holds still under the pointer or focus; away from both, it takes the latest state.
  await letGo(app);
  await expect(app.getByRole('group', { name: 'macbook', exact: true }).locator(`[data-menu-session="${ids['remote-ask']}"]`)).toHaveAttribute('data-mark', 'need');
  await expect(app.getByRole('group', { name: 'This Mac', exact: true }).locator(`[data-menu-session="${ids['remote-ask']}"]`)).toHaveCount(0);
});

test('no_floating_pill_over_the_last_row: with urgent rows below the fold, nothing floats over the last visible row', async ({ app, core }) => {
  openQuiet(core);
  // Failed rows are never folded behind "+N": seven projects of four fill more than the tree's height.
  const labels = Array.from({ length: 28 }, (_, i) => `job-${String(i).padStart(2, '0')}`);
  const ids = labels.map((l, i) => core.wtShell(core.project(`many-${Math.floor(i / 4)}`), l).id);
  const set = await harness(app);
  await openWindow(app, {}, core);
  set(Object.fromEntries(labels.map((l, i) => [l, { st: 'fail' as St, age: 5 + i }])));
  await expect(row(app, ids[27])).toHaveCount(1);
  await app.locator('.tree').evaluate((e) => (e.scrollTop = 0));
  const nav = (await app.locator('.tree').boundingBox())!;
  // The last row wholly inside the tree's box takes the pointer at its centre and its right end: no pill over it.
  const seen = await app.locator('.tree button.row.wt2').evaluateAll((els, bottom) => {
    const inside = els.filter((e) => e.getBoundingClientRect().bottom <= bottom);
    const last = inside.at(-1)!;
    const r = last.getBoundingClientRect();
    const id = last.getAttribute('data-menu-session')!;
    const at = (x: number) => !!document.elementFromPoint(x, r.top + r.height / 2)?.closest(`[data-menu-session="${id}"]`);
    return { below: els.length - inside.length, centre: at(r.left + r.width / 2), right: at(r.right - 12) };
  }, nav.y + nav.height);
  expect(seen.below).toBeGreaterThan(0); // urgent rows are out of view below
  expect(seen).toMatchObject({ centre: true, right: true });
  await expect(app.locator('.tree .gat')).toHaveCount(0);
});

/** The sidebar's holds still under the pointer or focus: away from both, pending changes apply. */
async function letGo(app: Page) {
  await app.mouse.move(1200, 700);
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}
const link = (app: Page) => app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));
async function byMachine(app: Page) {
  await (await viewMenu(app)).getByRole('menuitemradio', { name: 'Machine' }).click();
}
async function filterTo(app: Page, name: RegExp) {
  await app.locator('.mfilter').click();
  await app.getByRole('menuitemradio', { name }).click();
}
const band = (app: Page, name: string) => app.locator('.tree').getByRole('group', { name, exact: true });

test('empty_machines_fold_into_one_note: a machine with no session draws no band; one note counts them', async ({ app, core }) => {
  const { patch } = nunchiro(core);
  const machines = ['macbook', 'mini', 'studio'];
  const set = await harness(app, { machines });
  await openWindow(app, {}, core);
  set({ ...patch, build: { st: 'work', machine: 'macbook', age: 2 } });
  await link(app);
  await byMachine(app);
  await expect(app.locator('.tree .mach')).toHaveCount(2);
  await expect(app.locator('.tree .mnote')).toHaveText(['Machines with no sessions: 2.']);
});

test('failed_child_bubbles: a child in the failed state turns its Lead red, counts on the pill and keeps its Level 2 row', async ({ app, core }) => {
  const { ids, patch } = nunchiro(core);
  const set = await harness(app);
  await openWindow(app, {}, core);
  set({ ...patch, 'perf-probe': { st: 'dead', parent: 'Lead SP2d', age: 9 } });
  const lead = row(app, ids['Lead SP2d']);
  await expect(lead.locator('.lface')).toHaveAttribute('data-ring', 'fail');
  await expect(lead.locator('.cpill')).toHaveText('· 2');
  await expect(lead.locator('.cpill')).toHaveAttribute('data-tone', 'fail');
  await (await viewMenu(app)).getByRole('menuitemcheckbox', { name: 'Show running subagents in sidebar' }).click();
  await expect(app.locator(`.tree .l2[data-owner="${ids['Lead SP2d']}"]`).locator(`[data-menu-session="${ids['perf-probe']}"]`)).toHaveAttribute('data-mark', 'fail');
});

test('filter_never_changes_done_counts: finished sessions and merged worktrees of other machines stay in the green bar', async ({ app, core }) => {
  const { p, ids, patch } = nunchiro(core);
  core.wtShell(p, 'far');
  core.shell(p, 'finished');
  // The closed seat is one minute old and must still be on today's local calendar day.
  const now = new Date().setHours(12, 0, 0, 0);
  await app.clock.setFixedTime(new Date(now));
  const set = await harness(app, { now, machines: ['macbook'], gone: [{ project: p, name: 'merged-a' }] });
  await openWindow(app, {}, core);
  set({ ...patch, far: { st: 'work', machine: 'macbook', age: 2 }, finished: { st: 'shut', age: 1 } });
  await link(app);
  const done = bars(app, 'nunchiro').locator('.hb[data-tone="done"]');
  await expect(done).toHaveAttribute('data-n', '2');
  await filterTo(app, /macbook/);
  await letGo(app);
  await expect(row(app, ids.notes)).toHaveCount(0);
  await expect(done).toHaveAttribute('data-n', '2');
});

test('machine_band_has_tag_and_bars: each band names its standing and counts every seat on it', async ({ app, core }) => {
  const { p, patch } = nunchiro(core);
  core.wtShell(p, 'far');
  const set = await harness(app, { machines: [{ machine: 'macbook', access: 'read-only' }] });
  await openWindow(app, {}, core);
  set({ ...patch, far: { st: 'need', machine: 'macbook', age: 2 } });
  await link(app);
  await byMachine(app);
  const here = band(app, 'This Mac').locator('.mach');
  const there = band(app, 'macbook').locator('.mach');
  await expect(here.locator('.mtag')).toHaveText('Home');
  await expect(there.locator('.mtag')).toHaveText('Read only');
  // This Mac: the Lead, split-fix and build work; perf-probe (a hidden child) waits.
  await expect(here.locator('.hb[data-tone="work"]')).toHaveText('3');
  await expect(here.locator('.hb[data-tone="need"]')).toHaveCount(1);
  await expect(there.locator('.hb')).toHaveCount(1);
  await expect(there.locator('.hb[data-tone="need"]')).toHaveCount(1);
});

test('lead_row_first: a waiting standalone row never rises above the Lead, under every filter and grouping', async ({ app, core }) => {
  const { ids, patch } = nunchiro(core);
  const set = await harness(app, { machines: ['macbook'] });
  await openWindow(app, {}, core);
  set({ ...patch, notes: { st: 'need', age: 50 }, 'split-fix': { ...patch['split-fix'], machine: 'macbook' } });
  await link(app);
  await letGo(app);
  const first = () => app.locator('.tree .grp[data-project="nunchiro"] button.row.wt2').first();
  await expect(row(app, ids.notes)).toHaveAttribute('data-mark', 'need');
  await expect(first()).toHaveAttribute('data-menu-session', ids['Lead SP2d']);
  await filterTo(app, /This Mac/);
  await expect(first()).toHaveAttribute('data-menu-session', ids['Lead SP2d']);
  await filterTo(app, /All machines/);
  await byMachine(app);
  await expect(band(app, 'This Mac').locator('.grp[data-project="nunchiro"] button.row.wt2').first()).toHaveAttribute('data-menu-session', ids['Lead SP2d']);
});

test('no_decision_sub_rows: a waiting row says it with its bar and slot; no command line or answer buttons in the tree', async ({ app, core }) => {
  const { ids, patch } = nunchiro(core);
  const set = await harness(app);
  await openWindow(app, {}, core);
  set({ ...patch, notes: { st: 'need', age: 12 } });
  await letGo(app);
  await expect(row(app, ids.notes).locator('.rslot')).toHaveText('12m');
  await expect(app.locator('.tree .q')).toHaveCount(0);
  await expect(app.locator('.tree')).not.toContainText('Run step 0', { useInnerText: true }); // a row's hover tip may still say it
});

test('level_2_follows_the_machine: each band lists only its own children of a Lead', async ({ app, core }) => {
  const { ids, patch } = nunchiro(core);
  const set = await harness(app, { machines: ['macbook'] });
  await openWindow(app, {}, core);
  set({ ...patch, 'split-fix': { ...patch['split-fix'], machine: 'macbook' } });
  await link(app);
  await (await viewMenu(app)).getByRole('menuitemcheckbox', { name: 'Show running subagents in sidebar' }).click();
  await byMachine(app);
  await letGo(app);
  const under = (name: string) => band(app, name).locator(`.l2[data-owner="${ids['Lead SP2d']}"] button.row.wt2`);
  await expect(under('This Mac')).toHaveCount(1);
  await expect(under('This Mac')).toHaveAttribute('data-menu-session', ids['perf-probe']);
  await expect(under('macbook')).toHaveCount(1);
  await expect(under('macbook')).toHaveAttribute('data-menu-session', ids['split-fix']);
});

test('core_children_count: a snapshot count makes a Lead and its pill while Level 2 is off', async ({ app, core }) => {
  const { ids, patch } = nunchiro(core);
  const set = await harness(app);
  await openWindow(app, {}, core);
  set({ ...patch, notes: { st: 'idle', kind: 'claude', age: 42, children: 3 } });
  await expect(row(app, ids.notes)).toHaveAttribute('data-lead', '');
  await expect(row(app, ids.notes).locator('.cpill')).toHaveText('· 3');
});

test('popover_lead_pill_opens_lineage: the failed popover names the Lead with its face, and its count opens the Inspector', async ({ app, core }) => {
  const { p, ids, patch } = nunchiro(core);
  core.wtShell(p, 'crash');
  const set = await harness(app);
  await openWindow(app, {}, core);
  set({ ...patch, 'perf-probe': { st: 'dead', parent: 'Lead SP2d', age: 9 }, crash: { st: 'fail', age: 27 } });
  await bars(app, 'nunchiro').locator('.hb[data-tone="fail"]').click();
  const pop = app.getByRole('dialog', { name: /failed/i });
  const lead = pop.locator(`.hpop-row[data-row="${ids['Lead SP2d']}"]`);
  await expect(lead.locator('.face')).toHaveCount(1);
  await lead.getByRole('button', { name: /Lineage/ }).click();
  await expect(pop).toHaveCount(0);
  await expect(app.locator('[data-sec="lineage"]').first()).toBeVisible();
});

test('machine_polish: search above 8 machines, the hidden note in bands, one machine pill on a remote-only head', async ({ app, core }) => {
  openQuiet(core);
  const here = core.wtShell(core.project('local'), 'mine').id;
  core.wtShell(core.project('remote'), 'theirs');
  const machines = ['macbook', 'm2', 'm3', 'm4', 'm5', 'm6', 'm7', 'm8'];
  const set = await harness(app, { machines });
  await openWindow(app, {}, core);
  set({ theirs: { st: 'work', machine: 'macbook', age: 2 } });
  await link(app);
  await byMachine(app);
  await filterTo(app, /macbook/);
  await letGo(app);
  await expect(row(app, here)).toHaveCount(0);
  await expect(app.locator('.tree .mnote')).toContainText('1 projects hidden by this filter');
  await expect(app.locator('.tree .row.head .mach-pill')).toHaveCount(0);
  await app.locator('.mfilter').click();
  const search = app.getByRole('searchbox', { name: 'Search machines' });
  await search.fill('m7');
  await expect(app.getByRole('menuitemradio', { name: /^m\d/ })).toHaveCount(1);
});
