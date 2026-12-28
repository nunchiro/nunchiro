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
type Child = { id: string; label: string; state?: 'need' | 'fail' | 'work' | 'idle' | 'ended'; machine?: string; age?: number; teammate?: string; asks?: number };
/** `reply` answers a request in the core's place (`{ Err }` refuses it); `patch` changes the session in view. */
type Opts = { children?: Child[]; machines?: string[]; reply?: (r: Req) => object | undefined; patch?: Partial<Session> };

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
    teammate: c.teammate,
    pending: Array.from({ length: c.asks ?? 0 }, (_, i) => ({ id: `${c.id}-${i}`, session_id: c.id, scope: 'turn', kind: 'permission' as const, text: 'Run a command', choices: [], observed_at: ago, actionable: false })),
    state: st === 'ended' ? 'exited' : 'running',
    started_at: ago - MIN,
    ended_at: st === 'ended' ? ago : undefined,
    attention: { ...parent.attention, working: st === 'work', waiting: st === 'need', failed: st === 'fail', stale: false, last_activity: ago, working_since: st === 'work' ? ago : 0 },
  };
}

/** The real core sends a list's git facts only when the request asks for them (diff/mod.rs), so the stand-in does too. */
function asCore(r: Req, reply: object | undefined): object | undefined {
  if (r.op !== 'diff_list' || r.git === true || !reply) return reply;
  const { git: _unasked, ...list } = reply as { git?: unknown };
  return list;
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
      const own = asCore(r, opts.reply?.(r));
      if (own) ws.send(JSON.stringify({ id: frame.id, response: 'Err' in own ? own : { Ok: own } }));
      else if (r.op === 'session_context') ok(frame.id, { type: 'session_context', used: 201_500, window: 1_000_000, model: 'claude-fable-5-2' });
      else if (r.op === 'subagents') ok(frame.id, { type: 'subagents', kids: [] });
      else if (r.op === 'machine_status' && !r.label) ok(frame.id, { type: 'machines', machines: (opts.machines ?? []).map((machine) => ({ machine, status: 'x', channel: { state: 'up' }, access: 'full' })) });
      else if (r.op === 'editor_apps') ok(frame.id, { type: 'editor_apps', apps: ['Visual Studio Code', 'Cursor', 'Zed'] });
      else if (r.op === 'open_in_editor') ok(frame.id, { type: 'ack' }); // the real core would start an app
      else if (r.op === 'diff_list') ok(frame.id, asCore(r, { type: 'diff', base: null, files: [{ path: 'a.ts', status: 'modified', additions: 420, deletions: 18 }], truncated: false, git: { branch: 'feat/design-fnd-01-app', dirty: true, upstream: true, ahead: 0, behind: 0 } })!);
      else if (r.op === 'pr_branch') ok(frame.id, { type: 'pr_branch', pr: { url: 'https://github.com/nunchiro/nunchiro/pull/563', number: 563, state: 'checks_pass', failed: [] } });
      else if (r.op === 'worktree' && r.operation === 'list') ok(frame.id, { type: 'worktree', worktrees: [] });
      else server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.event === 'snapshot' && (opts.children?.length || opts.patch) && frame.sessions?.length) {
        const [first, ...others] = frame.sessions as Session[];
        const parent = { ...first, ...opts.patch };
        ws.send(JSON.stringify({ ...frame, sessions: [parent, ...others, ...(opts.children ?? []).map((c) => child(parent, c, now))] }));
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
  const right = DEFAULT_BARS.right.map((x) => (x === 'inspector' ? null : x)); // a store from before the Inspector had a slot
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

test('lineage_row_drops_the_role_whole_before_it_cuts_the_name', async ({ page, chatCore }) => {
  const s = chatCore.chat('narrow');
  await seed(page, { machines: ['macbook'], children: [{ id: 'long', label: 'test-runner-webkit', machine: 'macbook', teammate: 'adversarial-reviewer' }] });
  const w = await inspector(page, s.id);
  const row = w.locator('.lrow[data-row="long"]');
  await expect(row.locator('.lrow-n')).toBeVisible();
  const m = await row.evaluate((el) => {
    const box = (q: string) => el.querySelector(q)!.getBoundingClientRect();
    const label = box('.lrow-label');
    const role = box('.lrow-role');
    const name = el.querySelector('.lrow-n')!;
    return { roleShown: role.top < label.bottom - 1, roleCut: role.right > label.right + 0.5 && role.top < label.bottom - 1, nameCut: name.scrollWidth > name.clientWidth, lines: Math.round(label.height / name.getBoundingClientRect().height) };
  });
  expect(m.roleCut, 'the role is whole or gone').toBe(false);
  expect(m.lines).toBe(1);
  if (m.nameCut) expect(m.roleShown, 'the role goes before the name is cut').toBe(false);
  expect(m.roleShown, 'this pair cannot fit one row').toBe(false);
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

// The session records the agent's whole `--version` line; the updates list holds the bare number.
for (const [name, running, installed, from] of [
  ['the same version', '2.1.310 (Claude Code)', '2.1.310', null],
  ['an unknown version', 'unknown', '2.1.310', null],
  ['an older install', '2.1.310 (Claude Code)', '2.1.300', null],
  ['a newer patch of more digits', '2.1.9 (Claude Code)', '2.1.10', '2.1.9'],
  ['a name before the number', 'codex-cli 0.41.0', '0.42.0', '0.41.0'],
] as const) {
  test(`restart_hint_with_${name.replaceAll(' ', '_')}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('version');
    const row = { tool: 'claude', path: '/x/claude', installed, latest: null, newer: false, can_update: false, command: null, installer: null };
    const f = await seed(page, { patch: { agent_version: running }, reply: (r) => (r.op === 'agent_update_state' ? { type: 'agent_updates', rows: [row], checked: true } : undefined) });
    const w = await inspector(page, s.id);
    await expect.poll(() => f.count('agent_update_state')).toBeGreaterThan(0);
    await expect(w.locator('[data-sec="context"]')).toBeVisible();
    await page.waitForTimeout(300); // a hidden mark is only proven after the reply has drawn
    if (from) await expect(w.locator('.insp-restart')).toContainText(`Restart to apply ${installed} (running ${from})`);
    else await expect(w.locator('.insp-restart')).toHaveCount(0);
  });
}

test('inspector_asks_for_the_git_facts', async ({ page, chatCore }) => {
  const s = chatCore.chat('facts');
  await seed(page);
  const w = await inspector(page, s.id);
  await expect(w.getByRole('button', { name: 'Select ref' })).toHaveText('feat/design-fnd-01-app');
  await expect(w.getByRole('button', { name: 'Commit', exact: true })).toBeEnabled();
});

test('inspector_asks_another_machine_for_the_git_facts', async ({ page, chatCore }) => {
  const s = chatCore.chat('far');
  const list = { type: 'diff', base: null, files: [], truncated: false, git: { branch: 'far-branch', dirty: true, upstream: true, ahead: 0, behind: 0 } };
  await seed(page, {
    machines: ['mac-b', 'mac-c'],
    patch: { machine: 'mac-c' },
    reply: (r) => (r.op === 'remote' && r.machine === 'mac-c' && (r.request as Req).op === 'diff_list' ? asCore(r.request as Req, list) : undefined),
  });
  const w = await inspector(page, s.id);
  await expect(w.locator('.insp-loc-cells')).toContainText('far-branch');
  await expect(w.getByRole('button', { name: 'Commit', exact: true })).toHaveCount(0); // it commits on this Mac only
});

test('commit_form_is_styled_and_git_reads_again_after_commit', async ({ page, chatCore }) => {
  const s = chatCore.chat('commit');
  let done = false;
  await seed(page, {
    reply: (r) => {
      if (r.op === 'commit_draft') return { type: 'commit_draft', head: 'a1', changes: 'c1' };
      if (r.op === 'git_commit') return ((done = true), { type: 'git_committed', commit: 'b2b2b2b2', subject: 'x' });
      if (r.op === 'diff_list' && done) return { type: 'diff', base: null, files: [], truncated: false, git: { branch: 'main', dirty: false, upstream: true, ahead: 1, behind: 0 } };
      return undefined;
    },
  });
  const w = await inspector(page, s.id);
  await w.getByRole('button', { name: 'Commit', exact: true }).click();
  const form = w.getByRole('form', { name: 'Commit' });
  await expect(form).toHaveCSS('display', 'flex');
  await expect(form.getByRole('textbox')).toHaveCSS('min-height', '72px');
  await expect(form.locator('.dbtns')).toHaveCSS('flex-wrap', 'nowrap');
  await form.getByRole('textbox').fill('a message');
  await form.getByRole('button', { name: 'Commit', exact: true }).click(); // this core sends no list of files
  // The next timed read is 30 s away.
  await expect(w.getByRole('button', { name: /^Changes/ })).toContainText('+0');
  await expect(w.getByRole('button', { name: 'Commit', exact: true })).toBeDisabled();
});

test('commit_is_off_on_a_clean_tree', async ({ page, chatCore }) => {
  const s = chatCore.chat('clean');
  // The session's files differ from where it started, but every change is committed.
  await seed(page, { reply: (r) => (r.op === 'diff_list' ? { type: 'diff', base: null, files: [{ path: 'a.ts', status: 'modified', additions: 1, deletions: 0 }], truncated: false, git: { branch: 'main', dirty: false, upstream: true, ahead: 0, behind: 0 } } : undefined) });
  const w = await inspector(page, s.id);
  await expect(w.getByRole('button', { name: /^Changes/ })).toContainText('+1');
  await expect(w.getByRole('button', { name: 'Commit', exact: true })).toBeDisabled();
});

test('custom_editor_name_is_capped_and_a_refused_save_is_said', async ({ page, chatCore }) => {
  const s = chatCore.chat('refused');
  await seed(page, { reply: (r) => (r.op === 'quit_settings' && (r.patch as { features?: object } | undefined)?.features ? { Err: 'settings are read only' } : undefined) });
  const w = await inspector(page, s.id);
  await w.getByRole('button', { name: 'Choose editor' }).click();
  await w.getByRole('button', { name: 'Other app…' }).click();
  const box = w.getByRole('textbox', { name: 'Other app…' });
  await expect(box).toBeFocused();
  await expect(box).toHaveAttribute('maxlength', '64');
  await box.fill('My Editor');
  await box.press('Enter');
  await expect(w.getByRole('alert')).toHaveAttribute('title', /settings are read only/);
});

test('popups_close_on_escape_and_outside_press', async ({ page, chatCore }) => {
  const s = chatCore.chat('popups');
  await seed(page);
  const w = await inspector(page, s.id);
  const outside = w.locator('[data-sec="context"] .insp-body');
  const editor = w.getByRole('group', { name: 'Choose editor' });
  const pick = w.getByRole('button', { name: 'Choose editor' });
  await pick.click();
  await editor.getByRole('button', { name: 'Other app…' }).click();
  await page.keyboard.press('Escape');
  await expect(editor).toHaveCount(0);
  await pick.click();
  await expect(editor.getByRole('textbox')).toHaveCount(0); // the name box starts closed again
  await outside.click();
  await expect(editor).toHaveCount(0);
  const ref = w.getByRole('button', { name: 'Select ref' });
  const refs = w.getByRole('group', { name: 'Select ref' });
  await ref.click();
  await expect(refs.getByRole('textbox')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(refs).toHaveCount(0);
  await ref.click();
  await expect(refs).toBeVisible();
  await outside.click();
  await expect(refs).toHaveCount(0);
});

test('project_scripts_stop_at_twenty', async ({ page, chatCore }) => {
  const s = chatCore.chat('cap');
  await seed(page);
  const w = await inspector(page, s.id);
  const add = w.getByRole('button', { name: '+ Add project script' });
  for (let i = 0; i < 20; i++) {
    await add.click();
    await w.getByRole('textbox', { name: 'Name' }).fill(`s${i}`);
    await w.getByRole('textbox', { name: 'Command' }).fill('true');
    await w.getByRole('button', { name: 'Save' }).click();
  }
  await expect(w.locator('[data-script]')).toHaveCount(20);
  await expect(add).toHaveCount(0);
  await expect(w.getByText('20 scripts is the limit for a project.')).toBeVisible();
});

const nightly = (project: string) => ({ type: 'schedules', schedules: [{ id: 'n1', run: { kind: 'claude', project, label: '' }, at: '09:00', daily: true, next_ms: Date.now() + MIN }] });

test('schedule_switch_is_a_24px_target', async ({ page, chatCore }) => {
  const s = chatCore.chat('switch');
  await seed(page, { reply: (r) => (r.op === 'schedule_list' ? nightly(s.cwd) : undefined) });
  const w = await inspector(page, s.id);
  const sw = w.getByRole('switch', { name: 'claude on' }); // no label: the kind names it
  await expect(sw).toBeVisible();
  expect((await sw.boundingBox())!.height).toBeGreaterThanOrEqual(24);
  for (const name of ['Edit claude', 'Run claude now']) await expect(w.getByRole('button', { name })).toBeVisible();
});

test('a_remote_session_reads_nothing_of_this_mac', async ({ page, chatCore }) => {
  const s = chatCore.chat('away');
  const f = await seed(page, { patch: { machine: 'macbook' }, reply: (r) => (r.op === 'schedule_list' ? nightly(s.cwd) : undefined) });
  const w = await inspector(page, s.id);
  await expect(w.locator('.insp-note').first()).toContainText('macbook');
  await expect.poll(() => f.count('schedule_list')).toBeGreaterThan(0);
  await page.waitForTimeout(500);
  await expect(w.locator('[data-sec="schedules"]')).toHaveCount(0);
  expect([f.count('editor_apps'), f.count('extensions_list')]).toEqual([0, 0]);
});

test('a_locked_home_seat_lists_the_home_only_servers', async ({ page, chatCore }) => {
  const s = chatCore.chat('home');
  const server = (name: string, more: object) => ({ name, agent: 'nunchiro', command: 'x', args: [], ...more });
  await seed(page, { patch: { home_lock: true, effective_grants: undefined }, reply: (r) => (r.op === 'extensions_list' ? { type: 'extensions', items: [], mcp: [], own: [server('mail-home', { home_only: true }), server('everywhere', {})] } : undefined) });
  const w = await inspector(page, s.id);
  const mcp = w.locator('[data-tool="mcp"]').first();
  await mcp.getByRole('button').click();
  await expect(mcp.locator('li')).toContainText(['mail-home']);
  await expect(mcp.locator('li')).toHaveCount(1); // the lock mounts no other own server
});

test('a_closed_parent_leaves_no_empty_lineage', async ({ page, chatCore }) => {
  const s = chatCore.chat('orphan');
  await seed(page, { patch: { parent: 'gone' } });
  const w = await inspector(page, s.id);
  await expect(w.locator('[data-sec="context"]')).toBeVisible();
  await expect(w.locator('[data-sec="lineage"]')).toHaveCount(0);
});

test('a_new_session_has_no_row_time', () => {
  const p = { id: 'p', attention: {}, pending: [] } as unknown as Session;
  const now = Date.now();
  for (const state of ['idle', 'need', 'fail'] as const) {
    const base = child(p, { id: state, label: state, state }, now);
    expect(sessionRow({ ...base, attention: { ...base.attention, last_activity: 0 } }, now).ms).toBeUndefined();
  }
});

test('two_asks_are_read_as_asks', async ({ page, chatCore }) => {
  const s = chatCore.chat('asks');
  await seed(page, { children: [{ id: 'two', label: 'rev-two', state: 'need', asks: 2 }] });
  const w = await inspector(page, s.id);
  await expect(w.locator('.lrow[data-row="two"] .rslot')).toHaveAttribute('aria-label', 'Needs you · 2 asks');
  await expect(w.locator('.lrow[data-row="two"] .rslot-t')).toHaveText('2');
});

test('closing_a_peek_returns_focus_to_its_lineage_row', async ({ page, chatCore }) => {
  const s = chatCore.chat('peek');
  const kids = [{ id: 'sub1', label: 'explore', state: 'working', started_at: Math.floor(Date.now() / 1000) - 60 }];
  await seed(page, { reply: (r) => (r.op === 'subagents' ? { type: 'subagents', kids, ...(r.open ? { opened: { source: 'child', events: [], truncated: false } } : {}) } : undefined) });
  const w = await inspector(page, s.id);
  const row = w.locator('.lrow[data-row="sub1"]');
  await row.click();
  await expect(page.locator('[data-kidpeek="sub1"]')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(row).toBeFocused();
});

test('a_long_role_never_widens_the_inspector', async ({ page, chatCore }) => {
  const s = chatCore.chat('narrow');
  await seed(page, { machines: ['macbook'], children: [{ id: 'long', label: 'reviewer-of-the-whole-lane', teammate: 'a-very-long-bot-name-that-goes-on-and-on', machine: 'macbook' }] });
  const w = await inspector(page, s.id);
  await expect(w.locator('.lrow[data-row="long"]')).toBeVisible();
  await w.evaluate((el: HTMLElement) => (el.style.width = '200px'));
  expect(await w.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
  expect(await w.locator('.lrow[data-row="long"]').evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
});

test('placed_by_readout_shows_in_multi_machine_location_strip', async ({ page, chatCore }) => {
  const s = chatCore.chat('placed');
  await seed(page, {
    machines: ['macbook'],
    patch: { placed_by: { rule: 'balanced', reason: '1 of 4, prefer' } },
  });
  const w = await inspector(page, s.id);
  const placed = w.locator('.insp-loc .insp-placed');
  await expect(placed).toBeVisible();
  await expect(placed).toHaveAttribute('data-placed-rule', 'balanced');
  await expect(placed).toContainText('Placed by');
  await expect(placed).toContainText('Balanced');
  await expect(placed).toContainText('1 of 4, prefer');
});

test('placed_by_is_hidden_when_absent_even_with_multiple_machines', async ({ page, chatCore }) => {
  const s = chatCore.chat('placed-absent');
  await seed(page, {
    machines: ['macbook'],
    patch: { placed_by: undefined },
  });
  const w = await inspector(page, s.id);
  await expect(w.locator('.insp-loc')).toBeVisible();
  await expect(w.locator('.insp-loc .insp-placed')).toHaveCount(0);
});

test('placed_by_default_local_is_hidden_even_with_multiple_machines', async ({ page, chatCore }) => {
  const s = chatCore.chat('placed-default');
  await seed(page, {
    machines: ['macbook'],
    patch: { placed_by: { rule: 'default_local' } },
  });
  const w = await inspector(page, s.id);
  await expect(w.locator('.insp-loc')).toBeVisible();
  await expect(w.locator('.insp-loc .insp-placed')).toHaveCount(0);
});

test('effective_grants_surfaces_only_granted_mcp_servers_for_acp_and_respects_native_off', async ({ page, chatCore }) => {
  const s = chatCore.chat('acp-mcp');
  const server = (name: string, more: object = {}) => ({ name, agent: 'nunchiro', command: 'x', args: [], ...more });
  await seed(page, {
    patch: {
      kind: 'acp',
      acp_agent: 'demo-acp',
      effective_grants: {
        mcp_servers: ['granted-docs'],
        skills: [],
        native_mcp: 'off',
        home_connectors: false,
      },
    },
    reply: (r) =>
      r.op === 'extensions_list'
        ? {
            type: 'extensions',
            items: [],
            mcp: [{ name: 'native-claude', agent: 'claude', command: 'x', args: [] }],
            own: [server('granted-docs'), server('ungranted-other')],
          }
        : undefined,
  });
  await openChat(page, s.id);
  await page.getByRole('button', { name: 'Open command palette' }).click();
  await page.getByRole('combobox', { name: 'Command palette search' }).fill('Open Inspector');
  await page.getByRole('option', { name: /Open Inspector/ }).first().click();
  const w = page.locator('.sbar[data-widget="inspector"] .insp');
  await expect(w).toBeVisible();
  const mcp = w.locator('[data-tool="mcp"]').first();
  await expect(mcp).toContainText('1 on');
  await mcp.getByRole('button').click();
  await expect(mcp.locator('[data-native-mcp="off"]')).toHaveText('Native MCP: off');
  await expect(mcp.locator('li')).toHaveCount(1);
  await expect(mcp.locator('li')).toContainText(['granted-docs']);
});

test('acp_native_mcp_inherit_shows_inherited_and_never_zero_on', async ({ page, chatCore }) => {
  const s = chatCore.chat('acp-inherit');
  await seed(page, {
    patch: {
      kind: 'acp',
      acp_agent: 'demo-acp',
      effective_grants: {
        mcp_servers: [],
        skills: [],
        native_mcp: 'inherit',
        home_connectors: false,
      },
    },
    reply: (r) =>
      r.op === 'extensions_list'
        ? {
            type: 'extensions',
            items: [],
            mcp: [],
            own: [],
          }
        : undefined,
  });
  await openChat(page, s.id);
  await page.getByRole('button', { name: 'Open command palette' }).click();
  await page.getByRole('combobox', { name: 'Command palette search' }).fill('Open Inspector');
  await page.getByRole('option', { name: /Open Inspector/ }).first().click();
  const w = page.locator('.sbar[data-widget="inspector"] .insp');
  await expect(w).toBeVisible();
  const mcp = w.locator('[data-tool="mcp"]').first();
  await expect(mcp).toContainText('Native MCP: inherited');
  await expect(mcp).not.toContainText('0 on');
  await mcp.getByRole('button').click();
  await expect(mcp.locator('[data-native-mcp="inherit"]')).toHaveText('Native MCP: inherited');
  await expect(mcp.locator('li')).toHaveCount(0);
});

test('lineage advances elapsed time without a new snapshot', async ({ page, chatCore }) => {
  const s = chatCore.chat('lead');
  await page.clock.install();
  await seed(page, { children: [{ id: 'elapsed', label: 'worker', state: 'work', age: 65 }] });
  const w = await inspector(page, s.id);
  const time = w.locator('.lrow[data-row="elapsed"] .rslot-t');
  await expect(time).toHaveText('1:05');
  await page.clock.fastForward(60_000);
  await expect(time).toHaveText('1:06');
});
