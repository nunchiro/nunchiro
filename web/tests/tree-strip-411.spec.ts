// Ticket 411 and ticket 419's tree items, on the head bars (HeadBars.tsx) that replaced the 388 strip. The bars end on the
// rows' slot column on every head, ungrouped or in a group; a project whose sessions just finished draws no bars; 419: the
// head count labels with a limited session. Ticket 462 (owner 11-12): the tree's failed red is the design book's, not the
// theme's.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { seed } from './tree-seed';

test.use({ deviceScaleFactor: 2 });

// The tree is a pure view of the snapshot: patch each session's attention by label (as tree-strip.spec does).
type Patch = { failed?: boolean; waiting?: boolean; stale?: boolean; working?: boolean; limited?: boolean; state?: string; at?: number };
async function patchSnapshots(app: Page) {
  const patches = new Map<string, Patch>();
  let last = '';
  const sockets: { send(m: string): void }[] = [];
  const apply = (raw: string) => {
    const msg = JSON.parse(raw);
    for (const s of msg.sessions ?? []) {
      const p = patches.get(s.label);
      if (!p) continue;
      Object.assign(s.attention, { working: !!p.working, stale: !!p.stale, failed: !!p.failed, waiting: !!p.waiting, last_activity: p.at ?? Date.now() - 600_000 });
      if (p.state) s.state = p.state;
      if (p.limited) s.limit = { resets: '15:00', until: Math.floor(Date.now() / 1000) + 3600 };
      if (p.waiting) s.pending = [{ id: `d-${s.label}`, session_id: s.id, scope: s.project, kind: 'question', text: `Run ${s.label}?`, choices: ['1. red', '2. blue'].map((label, i) => ({ label, keys: [String(i + 1)], changes_settings: false })), observed_at: p.at ?? Date.now() - 180_000, actionable: true }];
    }
    return JSON.stringify(msg);
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    sockets.push(ws);
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => ws.send(typeof m === 'string' && JSON.parse(m).event === 'snapshot' ? apply((last = m)) : m));
  });
  return {
    set(label: string, p: Patch) {
      patches.set(label, p);
      if (last) for (const ws of sockets) ws.send(apply(last));
    },
  };
}
const shells = (core: Core, project: string, ...labels: string[]) => Object.fromEntries(labels.map((l) => [l, core.wtShell(project, l).id as string]));
const head = (app: Page, name: string) => app.locator(`.grp[data-project="${name}"] > .row.head`);

test('strip_on_icon_column: every head\'s bars, ungrouped or in a group, end on the rows\' slot column', async ({ app, core }) => {
  // Real app 11-10 (ticket 411): the bars sat right of the icon column, and a group's 4px gutter made two columns.
  shells(core, core.project('solo'), 'a', 'b');
  const inner = core.project('inner');
  shells(core, inner, 'c', 'd');
  const other = core.project('other');
  shells(core, other, 'e');
  seed(core, { op: 'group_create', name: 'G', project: inner }, { op: 'project_move', project: other, group: 'G' });
  const patch = await patchSnapshots(app);
  await openWindow(app);
  for (const l of ['a', 'c', 'e']) patch.set(l, { failed: true });
  await expect(head(app, 'inner').locator('.hbars .hb')).toHaveCount(1);
  await expect(app.locator('.pgrp[data-group="G"] > .row.ghead .hbars .hb')).toHaveCount(1);
  const edges = await app.evaluate(() => {
    const seen = (e: Element) => e.getClientRects().length > 0;
    const right = (s: string) => [...document.querySelectorAll(s)].filter(seen).map((e) => e.getBoundingClientRect().right);
    return { bars: right('.tree .row:is(.head, .ghead) > .hbars > .hb:last-child > :last-child'), slots: right('.tree button.row.wt2 > .rslot') };
  });
  expect(edges.bars.length).toBe(4); // the last mark or number of solo, the group head, inner, other
  expect(edges.slots.length).toBeGreaterThanOrEqual(5);
  const column = edges.slots[0];
  for (const x of [...edges.bars, ...edges.slots]) expect(Math.abs(x - column)).toBeLessThanOrEqual(0.5);
});

test('strip_failed_uses_mock_red: a theme whose failed colour is tan keeps the mockup\'s red on the tree\'s bar and row icon', async ({ app, core }) => {
  const ids = shells(core, core.project('broke'), 'x', 'y');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('x', { failed: true });
  const red = head(app, 'broke').locator('.hb[data-tone="fail"] > .smark');
  await expect(red).toHaveCount(1);
  // A theme sets the failed token (themes/derive.ts: palette 1 -> --bad); the real app's theme has #d59a71. Ticket 462
  // (owner 11-12): the tree keeps the mockup's red (light #cf222e here); the tan stays for tabs and status dots.
  await app.evaluate(() => document.documentElement.style.setProperty('--bad', '#d59a71'));
  const mock = 'rgb(179, 68, 59)'; // the design book's failed light (--light-bad), was the mockup's #cf222e
  // Design book (tabs): the tab carries the tree's dot, so it takes the failed light too, not the theme's --bad.
  await expect(app.locator('.tab .tdot[data-s="failed"]').first()).toHaveCSS('background-color', mock);
  await expect(red).toHaveCSS('color', mock);
  const bar = await app.locator(`button.row.wt2[data-menu-session="${ids.x}"]`).evaluate((e) => getComputedStyle(e.querySelector('.ricon')!, '::after').backgroundColor);
  expect(bar).toBe(mock); // the line under the row's icon
});

test('strip_finished_only_draws_nothing: a project whose sessions just finished draws no bar', async ({ app, core }) => {
  const p = core.project('finished');
  shells(core, p, 'd1', 'd2');
  const q = core.project('mixed');
  shells(core, q, 'm1', 'm2');
  seed(core, { op: 'group_create', name: 'Done', project: p });
  const patch = await patchSnapshots(app);
  await openWindow(app);
  for (const l of ['d1', 'd2', 'm1']) patch.set(l, { state: 'exited' });
  const grp = app.locator('.grp[data-project="finished"]');
  await expect(grp.locator('.row.wt2.just')).toHaveCount(2); // ticket 1022: they just finished (no "N done" fold)
  // A "just finished" row stands for them for 10 minutes; the green bar counts them after that (tree-done-1022.spec.ts).
  await expect(head(app, 'finished').locator('.hbars .hb')).toHaveCount(0);
  // Its group head, which counts only that project, draws none either; a finished session beside an idle one adds nothing.
  await expect(app.locator('.pgrp[data-group="Done"] > .row.ghead .hbars .hb')).toHaveCount(0);
  await expect(head(app, 'mixed').locator('.hbars .hb')).toHaveCount(0);
});

test('strip_counts_limited_like_its_group: a limited session counts with waiting on its project head and its group head alike', async ({ app, core }) => {
  // Ticket 419: the limit lane (372 round 2) counted a limited session with waiting on the group head's label only.
  const p = core.project('repo');
  shells(core, p, 'ask', 'lim', 'calm');
  seed(core, { op: 'group_create', name: 'G', project: p });
  const patch = await patchSnapshots(app);
  await openWindow(app);
  const projectCounts = head(app, 'repo').locator('> .r[role="group"]');
  const groupCounts = app.locator('.pgrp[data-group="G"] > .row.ghead > .r[role="group"]');
  patch.set('lim', { limited: true });
  await expect(head(app, 'repo').locator('.hb[data-tone="need"]')).toHaveCount(1); // limited needs you: the orange bar
  await expect(groupCounts).toHaveAttribute('aria-label', '0 working, 1 waiting, 0 need attention');
  await expect(projectCounts).toHaveAttribute('aria-label', /, 0 working, 1 waiting, 0 need attention$/);
  patch.set('ask', { waiting: true });
  await expect(groupCounts).toHaveAttribute('aria-label', '0 working, 2 waiting, 0 need attention');
  await expect(projectCounts).toHaveAttribute('aria-label', /, 0 working, 2 waiting, 0 need attention$/);
  // A limited session that also asks is one waiting, not two.
  patch.set('lim', { limited: true, waiting: true });
  await expect(groupCounts).toHaveAttribute('aria-label', '0 working, 2 waiting, 0 need attention');
  await expect(projectCounts).toHaveAttribute('aria-label', /, 0 working, 2 waiting, 0 need attention$/);
});
