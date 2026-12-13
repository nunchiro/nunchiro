// The Session Inspector (inspector/): it replaced the Context widget (saved layouts and icon bars migrate), the composer's
// context ring opens it at Context, and its Lineage section draws the session's children in the shared row grammar
// (tree/RowIcon.tsx). The window talks to a real core; the socket answers the reads a test needs (children, machines,
// editors, git) and adds child sessions to each snapshot.
import type { Page } from '@playwright/test';
import { expect, openChat, test } from './fixtures/chat/harness';
import { cleanBars, DEFAULT_BARS } from '../src/layout/bars';
import { migrateNode, type Node } from '../src/layout/model';
import { fold, order, sessionRow, split } from '../src/inspector/rows';
import type { Session } from '../src/types';

type Req = { op: string; [k: string]: unknown };
type Child = { id: string; label: string; state?: 'need' | 'fail' | 'work' | 'idle' | 'ended'; machine?: string; age?: number };
type Opts = { children?: Child[]; machines?: string[] };

const MIN = 60_000;
/** A child session as the snapshot would carry it, made from its parent's row. */
function child(parent: Session, c: Child, now: number): Session {
  const ago = now - (c.age ?? 5) * MIN;
  const st = c.state ?? 'work';
  return {
    ...parent,
    id: c.id,
    label: c.label,
    parent: parent.id,
    machine: c.machine,
    pending: [],
    state: st === 'ended' ? 'exited' : 'running',
    started_at: ago - MIN,
    ended_at: st === 'ended' ? ago : undefined,
    attention: { ...parent.attention, working: st === 'work', waiting: st === 'need', failed: st === 'fail', stale: false, last_activity: ago, working_since: st === 'work' ? ago : 0 },
  };
}

async function seed(page: Page, opts: Opts = {}) {
  const sent: Req[] = [];
  const now = Date.now();
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ok = (id: number, body: unknown) => ws.send(JSON.stringify({ id, response: { Ok: body } }));
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { id: number; request?: Req }) : null;
      const r = frame?.request;
      if (r) sent.push(r);
      if (!frame || !r) return server.send(m);
      if (r.op === 'session_context') ok(frame.id, { type: 'session_context', used: 201_500, window: 1_000_000, model: 'claude-fable-5-2' });
      else if (r.op === 'subagents') ok(frame.id, { type: 'subagents', kids: [] });
      else if (r.op === 'machine_status' && !r.label) ok(frame.id, { type: 'machines', machines: (opts.machines ?? []).map((machine) => ({ machine, status: 'x', channel: { state: 'up' }, access: 'full' })) });
      else if (r.op === 'editor_apps') ok(frame.id, { type: 'editor_apps', apps: ['Visual Studio Code', 'Cursor', 'Zed'] });
      else if (r.op === 'open_in_editor') ok(frame.id, { type: 'ack' }); // the real core would start an app
      else if (r.op === 'diff_list') ok(frame.id, { type: 'diff', base: null, files: [{ path: 'a.ts', status: 'modified', additions: 420, deletions: 18 }], truncated: false, git: { branch: 'feat/design-fnd-01-app', dirty: true, upstream: true, ahead: 0, behind: 0 } });
      else if (r.op === 'pr_branch') ok(frame.id, { type: 'pr_branch', pr: { url: 'https://github.com/nunchiro/nunchiro/pull/563', number: 563, state: 'checks_pass', failed: [] } });
      else if (r.op === 'worktree' && r.operation === 'list') ok(frame.id, { type: 'worktree', worktrees: [] });
      else server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.event === 'snapshot' && opts.children?.length && frame.sessions?.length) {
        const parent = frame.sessions[0] as Session;
        ws.send(JSON.stringify({ ...frame, sessions: [...frame.sessions, ...opts.children.map((c) => child(parent, c, now))] }));
      } else ws.send(m);
    });
  });
  return { sent, count: (op: string) => sent.filter((r) => r.op === op).length };
}

/** Opens the chat, then the Inspector through the composer's context ring (it lands on the right bar). */
async function inspector(page: Page, id: string) {
  await openChat(page, id);
  await page.locator('.composer .context-ring-btn').click();
  const w = page.locator('.sbar[data-widget="inspector"] .insp');
  await expect(w).toBeVisible();
  return w;
}

test('inspector_widget_mounts_from_context_ring_on_context', async ({ page, chatCore }) => {
  const s = chatCore.chat('ring');
  await seed(page);
  const w = await inspector(page, s.id);
  const head = w.locator('[data-sec="context"] .insp-acc');
  await expect(head).toHaveAttribute('aria-expanded', 'true');
  await expect(head).toBeFocused();
  await expect(head).toContainText('20% · 201.5K / 1M');
  await expect(w.locator('[data-sec="context"] .ctxw-head b')).toHaveText('20% used');
  // The bar icon is the Inspector's, named in the right bar.
  await expect(page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Inspector', exact: true })).toBeVisible();
});

test('context_layout_migrates_to_inspector', () => {
  const old: Node = { id: 'side', widgets: ['context', 'context@review-03', 'terminal'] } as Node;
  expect((migrateNode(old) as { widgets: string[] }).widgets).toEqual(['inspector', 'inspector@review-03', 'terminal']);
  // A stored icon arrangement keeps the renamed icon's slot, its open sidebar and its width (it was reset whole before).
  const right = [...DEFAULT_BARS.right];
  right[right.indexOf(null)] = 'context';
  const bars = cleanBars({ ...DEFAULT_BARS, right, active: { left: 'tree', right: 'context' }, widgetW: { context: 320 }, placed: 3 });
  expect(bars?.right).toContain('inspector');
  expect(bars?.right).not.toContain('context');
  expect(bars?.active.right).toBe('inspector');
  expect(bars?.widgetW).toEqual({ inspector: 320 });
});

test('no_account_quota_bars_in_inspector', async ({ page, chatCore }) => {
  const s = chatCore.chat('quota');
  await seed(page);
  const w = await inspector(page, s.id);
  await expect(w.locator('[data-sec="context"]')).toBeVisible();
  await expect(w).not.toContainText(/\b(7d|5h)\b/);
  await expect(w.locator('.usage, [data-usage]')).toHaveCount(0);
});

test('lineage_row_opens_child_thread', async ({ page, chatCore }) => {
  const s = chatCore.chat('lead');
  const f = await seed(page, { children: [{ id: 'kid-work', label: 'build-dl-a4', state: 'work', age: 65 }] });
  const w = await inspector(page, s.id);
  const lin = w.locator('[data-sec="lineage"]');
  const row = lin.locator('.lrow[data-row="kid-work"]');
  await expect(row).toHaveAttribute('data-mark', 'work');
  await expect(row.locator('.rslot')).toHaveAttribute('aria-label', 'Working · 1:05');
  await expect(row.locator('.smark')).toHaveAttribute('data-mark', 'work');
  await expect(row.locator('.smark')).toHaveCSS('animation-name', 'none');
  // The parent's subagents read runs only while the section is open. The sidebar reads the same session for a few
  // seconds after a change (tree/kids.tsx SETTLE_MS), so the count is taken once that has passed.
  const reads = () => f.sent.filter((r) => r.op === 'subagents' && r.id === s.id).length;
  await lin.locator('.insp-head .insp-acc').click();
  await expect(row).toHaveCount(0);
  await page.waitForTimeout(9_000);
  const closed = reads();
  await page.waitForTimeout(5_500);
  expect(reads()).toBe(closed);
  await lin.locator('.insp-head .insp-acc').click();
  await expect.poll(reads).toBeGreaterThan(closed);
  await lin.locator('.lrow[data-row="kid-work"]').click();
  await expect(page.locator('.tab[data-tab="kid-work"]')).toHaveAttribute('aria-selected', 'true');
});

test('waiting_child_is_never_behind_show_more', async ({ page, chatCore }) => {
  const s = chatCore.chat('many');
  const working = Array.from({ length: 10 }, (_, i): Child => ({ id: `w${i}`, label: `worker-${i}`, state: 'work', age: 20 + i }));
  await seed(page, { children: [...working, { id: 'ask', label: 'rev-dl-a4', state: 'need', age: 12 }, { id: 'bad', label: 'probe-acp', state: 'fail', age: 27 }] });
  const w = await inspector(page, s.id);
  const rows = w.locator('[data-sec="lineage"] .lin-list .lrow');
  await expect(rows).toHaveCount(8);
  await expect(rows.nth(0)).toHaveAttribute('data-row', 'ask');
  await expect(rows.nth(0).locator('.rslot')).toHaveAttribute('aria-label', 'Needs you · 12m');
  await expect(rows.nth(1)).toHaveAttribute('data-row', 'bad');
  await expect(rows.nth(2)).toHaveAttribute('data-row', 'w9'); // longest running first
  await expect(w.locator('[data-sec="lineage"] .insp-count')).toHaveText('12');
  await w.getByRole('button', { name: '+ Show 4 more' }).click();
  await expect(rows).toHaveCount(12);
  // Pure: with more waiting rows than the fold, every one stays shown.
  const many = order(Array.from({ length: 10 }, (_, i) => sessionRow(child({ id: 'p', attention: {}, pending: [] } as unknown as Session, { id: `n${i}`, label: `n${i}`, state: 'need' }, Date.now()), Date.now())));
  expect(fold(many, false)).toMatchObject({ more: 0 });
  expect(fold(many, false).shown).toHaveLength(10);
});

test('previous_agents_pages_by_five', async ({ page, chatCore }) => {
  const s = chatCore.chat('history');
  await seed(page, { children: Array.from({ length: 12 }, (_, i): Child => ({ id: `old${i}`, label: `done-${i}`, state: 'ended', age: 30 + i })) });
  const w = await inspector(page, s.id);
  const prev = w.getByRole('button', { name: /^Previous agents/ });
  await expect(prev).toHaveAttribute('aria-expanded', 'false');
  await expect(prev).toContainText('12');
  await expect(w.locator('[data-sec="lineage"] .lrow')).toHaveCount(0);
  await prev.click();
  const rows = w.locator('[data-sec="lineage"] .lrow');
  await expect(rows).toHaveCount(5);
  await expect(rows.first()).toHaveAttribute('data-row', 'old0'); // newest first
  await expect(rows.first()).toHaveAttribute('data-mark', 'old');
  await w.getByRole('button', { name: '+ Show 7 more' }).click();
  await expect(rows).toHaveCount(10);
  await w.getByRole('button', { name: '+ Show 2 more' }).click();
  await expect(rows).toHaveCount(12);
  await expect(w.getByRole('button', { name: /^\+ Show/ })).toHaveCount(0);
  // Pure: a child that ended within 10 minutes is Done (✓); an older one is quiet history with an empty slot.
  const now = Date.now();
  const p = { id: 'p', attention: {}, pending: [] } as unknown as Session;
  const { previous } = split([sessionRow(child(p, { id: 'a', label: 'a', state: 'ended', age: 4 }, now), now), sessionRow(child(p, { id: 'b', label: 'b', state: 'ended', age: 40 }, now), now)]);
  expect(previous.map((r) => r.mark)).toEqual(['done', 'old']);
});

test('lineage_pill_only_on_remote_rows', async ({ page, chatCore }) => {
  const s = chatCore.chat('fleet');
  await seed(page, { machines: ['macbook'], children: [{ id: 'remote', label: 'rev-remote', machine: 'macbook' }, { id: 'local', label: 'build-local' }] });
  const w = await inspector(page, s.id);
  await expect(w.locator('.lrow[data-row="remote"] .mach-pill')).toHaveText('macbook');
  await expect(w.locator('.lrow[data-row="local"] .mach-pill')).toHaveCount(0);
  // With 2 machines the location strip shows Machine · Branch and the full path.
  await expect(w.locator('.insp-loc')).toContainText('feat/design-fnd-01-app');
  await expect(w.locator('.insp-loc .insp-path')).toHaveText(s.cwd);
});

test('one_machine_shows_no_inspector_strip', async ({ page, chatCore }) => {
  const s = chatCore.chat('alone');
  await seed(page, { children: [{ id: 'remote', label: 'rev-remote', machine: 'macbook' }] });
  const w = await inspector(page, s.id);
  await expect(w.locator('.lrow[data-row="remote"]')).toBeVisible();
  await expect(w.locator('.insp-loc')).toHaveCount(0);
  await expect(w.locator('.mach-pill')).toHaveCount(0);
});

test('switchable_ide_dropdown', async ({ page, chatCore }) => {
  const s = chatCore.chat('ide');
  const f = await seed(page);
  const w = await inspector(page, s.id);
  await w.getByRole('button', { name: 'Choose editor' }).click();
  const menu = w.getByRole('group', { name: 'Choose editor' });
  await expect(menu.getByRole('button')).toContainText(['VS Code', 'Cursor', 'Zed', 'Finder', 'Terminal', 'Other app…']);
  await menu.getByRole('button', { name: /^Cursor/ }).click();
  await expect(w.getByRole('button', { name: 'Open in Cursor' })).toBeVisible();
  expect(f.sent.some((r) => r.op === 'quit_settings' && (r.patch as { features?: Record<string, unknown> })?.features?.['editor.app'] === 'Cursor')).toBe(true);
  await w.getByRole('button', { name: 'Open in Cursor' }).click();
  await expect.poll(() => f.sent.filter((r) => r.op === 'open_in_editor').map((r) => [r.path, r.app ?? null])).toEqual([[s.cwd, null]]);
  // Finder opens once and is never stored as the editor.
  await w.getByRole('button', { name: 'Choose editor' }).click();
  await menu.getByRole('button', { name: /^Finder/ }).click();
  await expect.poll(() => f.sent.filter((r) => r.op === 'open_in_editor').length).toBe(2);
  expect(f.sent.filter((r) => r.op === 'open_in_editor')[1].app).toBe('Finder');
  await expect(w.getByRole('button', { name: 'Open in Cursor' })).toBeVisible();
});

test('project_scripts_add_edit_and_run', async ({ page, chatCore }) => {
  const s = chatCore.chat('scripts');
  const f = await seed(page);
  const w = await inspector(page, s.id);
  await w.getByRole('button', { name: '+ Add project script' }).click();
  await w.getByRole('textbox', { name: 'Name' }).fill('check');
  await w.getByRole('textbox', { name: 'Command' }).fill('echo inspector-script');
  await w.getByRole('button', { name: 'Save' }).click();
  const run = w.getByRole('button', { name: 'Run check' });
  await expect(run).toBeVisible();
  await w.getByRole('button', { name: 'Edit check' }).click();
  await w.getByRole('textbox', { name: 'Command' }).fill('echo inspector-edited');
  await w.getByRole('button', { name: 'Save' }).click();
  await run.click();
  // A shell starts in the session's folder and the command is typed there, once.
  await expect.poll(() => f.sent.filter((r) => r.op === 'start' && (r.session as { kind?: string })?.kind === 'shell').length).toBe(1);
  await expect.poll(() => f.sent.filter((r) => r.op === 'send_text').map((r) => r.text)).toEqual(['echo inspector-edited\r']);
});

test('git_ref_pr_commit_block', async ({ page, chatCore }) => {
  const s = chatCore.chat('git');
  const f = await seed(page);
  const w = await inspector(page, s.id);
  const ref = w.getByRole('button', { name: 'Select ref' });
  await expect(ref).toContainText('feat/design-fnd-01-app');
  await ref.click();
  const refs = w.getByRole('group', { name: 'Select ref' });
  await expect(refs.getByRole('button')).toHaveCount(1); // the project's checkout (no worktrees)
  await refs.getByRole('textbox', { name: 'Search refs…' }).fill('zzz');
  await expect(refs.getByText('No match.')).toBeVisible();
  expect(f.sent.some((r) => r.op === 'worktree' && r.operation === 'list')).toBe(true);
  await ref.click();
  const pr = w.locator('.insp-pr');
  await expect(pr).toContainText('#563');
  await expect(pr).toHaveAttribute('data-state', 'checks_pass');
  const changes = w.getByRole('button', { name: /^Changes/ });
  await expect(changes).toContainText('Uncommitted');
  await expect(changes).toContainText('+420');
  await expect(changes).toContainText('-18');
  await w.getByRole('button', { name: 'Commit', exact: true }).click();
  await expect(w.getByRole('form', { name: 'Commit' })).toBeVisible();
  await w.getByRole('form', { name: 'Commit' }).getByRole('button', { name: 'Cancel' }).click();
  await changes.click();
  await expect(page.locator('.sbar[data-widget="diff"]')).toBeVisible();
});
