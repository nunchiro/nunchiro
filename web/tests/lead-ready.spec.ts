// Static "ready to chat" UI for sessions at rest with active descendants (`attention.waiting_for_children`).
import type { Page } from '@playwright/test';
import { expect as pureExpect, test as pureTest } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { openQuiet } from './tree-seed';
import { tabStatus } from '../src/chat/conversation';
import { readyLine } from '../src/chat/readyLine';
import { makeT, type T } from '../src/i18n';
import { en as mainWindowEn } from '../src/i18n/areas/main-window';
import { rowState } from '../src/tree';
import { shownStatus, type Session } from '../src/types';

type ChildCounts = { running: number; needs_you: number; failed: number };
type Patch = {
  st?: 'need' | 'fail' | 'work' | 'idle';
  kind?: 'claude' | 'codex';
  cwd?: string;
  age?: number;
  parent?: string;
  waiting_for_children?: boolean;
  children?: ChildCounts;
  by_machine?: Record<string, ChildCounts>;
};

const MIN = 60_000;

pureTest('urgent_orders_ready_and_readyLine_formats_frozen_counts', () => {
  const mk = (id: string, extra: Partial<Session> = {}): Session => ({
    id,
    kind: 'claude',
    project: '/p',
    cwd: '/p',
    label: id,
    state: 'running',
    agent_version: null,
    untested: false,
    pid: null,
    attention: { working: false, waiting: false, stale: false, failed: false, last_activity: 0 },
    pending: [],
    ...extra,
  });

  const readySession = mk('lead-1', {
    attention: { working: false, waiting: false, stale: false, failed: false, last_activity: 0, waiting_for_children: true },
    children: { running: 3, needs_you: 1, failed: 1 },
  });
  pureExpect(shownStatus(readySession)).toBe('ready');
  // URGENT must yield a valid status for a tab with one ready session (never undefined).
  pureExpect(tabStatus([readySession])).toBe('ready');
  pureExpect(tabStatus([readySession, mk('idle-1')])).toBe('ready');
  const askedSession = mk('asked-1', {
    attention: { working: true, waiting: false, stale: false, failed: false, last_activity: 0, asking: true },
  });
  pureExpect(tabStatus([readySession, askedSession])).toBe('asked');

  const t: T = makeT('en', 'en', { en: mainWindowEn } as never);
  pureExpect(readyLine(t, readySession, true)).toBe('Lead ready to chat · 3 workers running · 1 needs you · 1 failed');
  pureExpect(readyLine(t, { children: { running: 1, needs_you: 2, failed: 0 } }, false)).toBe('Ready to chat · 1 agent running · 2 need you');
  pureExpect(readyLine(t, { children: undefined }, false)).toBe('Ready to chat');

  // When an idle session precedes a ready session in the same row, rowState tooltip aligns with slot.ready.
  const idleFirst = mk('idle-first');
  const st = rowState({ path: '/p/wt', name: 'wt', sessions: [idleFirst, readySession] }, [idleFirst, readySession], undefined, Date.now(), undefined, t, false);
  pureExpect(st.tip[0]).toBe('Ready to chat · 3 agents running · 1 needs you · 1 failed');
});

async function setupHarness(app: Page) {
  let patches: Record<string, Patch> = {};
  let last = '';
  const sockets: { send(m: string): void }[] = [];
  const sentPrompts: { id: string; text: string }[] = [];

  const apply = (raw: string) => {
    const msg = JSON.parse(raw);
    const now = Date.now();
    for (const s of msg.sessions ?? []) {
      const p = patches[s.label];
      if (!p) continue;
      const at = now - (p.age ?? 3) * MIN;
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
      if (p.waiting_for_children) s.attention.waiting_for_children = true;
      else delete s.attention.waiting_for_children;
      if (p.kind) s.kind = p.kind;
      if (p.cwd) s.cwd = p.cwd;
      if (p.parent !== undefined) s.parent = p.parent;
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
      if (typeof m === 'string') {
        const frame = JSON.parse(m) as { id?: number; request?: { op?: string; id?: string; text?: string } };
        const req = frame.request;
        if (req?.op === 'chat_open' || req?.op === 'chat_older') {
          ws.send(
            JSON.stringify({
              id: frame.id,
              response: { Ok: { type: 'chat_page', schema_version: 1, generation: 1, before: null, banner: null, skipped: 0, events: [] } },
            }),
          );
          return;
        }
        if (req?.op === 'send' || req?.op === 'send_text' || req?.op === 'agent_prompt') {
          sentPrompts.push({ id: req.id ?? '', text: req.text ?? '' });
          ws.send(
            JSON.stringify({
              id: frame.id,
              response: {
                Ok: {
                  type: 'delivery',
                  send: { id: `send-${sentPrompts.length}`, sender: 'user', at: Date.now(), content: req.text ?? '', keys: [], submit: true, status: 'delivered' },
                },
              },
            }),
          );
          return;
        }
      }
      server.send(m);
    });
    server.onMessage((m) => ws.send(typeof m === 'string' && JSON.parse(m).event === 'snapshot' ? apply((last = m)) : m));
  });

  return {
    set(next: Record<string, Patch>) {
      patches = next;
      if (last) for (const ws of sockets) ws.send(apply(last));
    },
    sentPrompts,
  };
}

test('lead_ready_surfaces_counts_pill_enter_no_stop_no_animation_and_lineage_click', async ({ app, core }) => {
  openQuiet(core);
  const proj = core.project('demo');
  const lead = core.shell(proj, 'Lead');
  core.shell(proj, 'w1');
  const harness = await setupHarness(app);
  await openWindow(app, {}, core);

  const counts: ChildCounts = { running: 3, needs_you: 1, failed: 1 };
  harness.set({
    Lead: {
      st: 'idle',
      kind: 'claude',
      age: 4,
      waiting_for_children: true,
      children: counts,
      by_machine: { 'This Mac': counts },
    },
    w1: {
      st: 'work',
      kind: 'claude',
      age: 2,
      parent: lead.id,
    },
  });

  const row = app.locator(`.row.wt2[data-menu-session="${lead.id}"]`);
  await expect(row).toBeVisible();

  // Sidebar pill total equals sum of core's frozen counts (3 + 1 + 1 = 5).
  await expect(row.locator('.cpill')).toHaveText('· 5');

  // Row keeps M04 idle mark (`data-mark="idle"`), slot tooltip carries core counts, and no running animation.
  const slot = row.locator('.rslot');
  await expect(slot).toHaveAttribute('data-mark', 'idle');
  await expect(slot.locator('svg.smark')).toHaveAttribute('data-mark', 'idle');
  const expectedLine = 'Ready to chat · 3 agents running · 1 needs you · 1 failed';
  await expect(slot).toHaveAttribute('aria-label', expectedLine);
  await expect(slot).toHaveAttribute('title', expectedLine);
  await expect(row.locator('.tip')).toContainText(expectedLine);

  const rowAnim = await slot.locator('svg.smark').evaluate((el) => getComputedStyle(el).animationName);
  expect(rowAnim).toBe('none');

  // Open the Lead tab and verify header, strip, dot, Enter, Stop button, and animation.
  await row.click();
  const shead = app.locator('.shead');
  await expect(shead.locator('.sdot')).toHaveAttribute('data-s', 'ready');
  await expect(shead.locator('.sdot')).toHaveAttribute('data-dot', 'idle');
  await expect(shead).toContainText(expectedLine);

  // Tab dot gets valid `ready` status via URGENT and renders idle dot.
  const tabDot = app.locator(`.tab[data-tab="${lead.id}"] .tdot`);
  await expect(tabDot).toHaveAttribute('data-s', 'ready');
  await expect(tabDot).toHaveAttribute('data-dot', 'idle');

  // Strip above composer: `<button class="wline ready">` outside `role="status"` `.wlive`, static idle mark, no animation.
  await expect(app.locator('.wlive button.wline.ready')).toHaveCount(0);
  const strip = app.locator('button.wline.ready');
  await expect(strip).toBeVisible();
  await expect(strip).toHaveText(expectedLine);
  await expect(strip.locator('svg.smark')).toHaveAttribute('data-mark', 'idle');
  const stripAnim = await strip.evaluate((el) => ({
    btn: getComputedStyle(el).animationName,
    svg: getComputedStyle(el.querySelector('svg')!).animationName,
  }));
  expect(stripAnim).toEqual({ btn: 'none', svg: 'none' });

  // No Stop button while ready (status() remains idle).
  await expect(app.locator('.composer .send.stop')).toHaveCount(0);

  // Enter sends at once.
  const ta = app.locator('.composer .cbox textarea').first();
  await expect(ta).toBeVisible();
  await ta.fill('status check');
  await ta.press('Enter');
  await expect.poll(() => harness.sentPrompts.length).toBeGreaterThanOrEqual(1);
  expect(harness.sentPrompts[0].text).toContain('status check');

  // Clicking the ready strip opens the Inspector Lineage section.
  await strip.click();
  await expect(app.locator('[data-sec="lineage"]').first()).toBeVisible();

  // When only running workers exist (no needs_you/failed), Lead face has NO ring colour.
  harness.set({
    Lead: {
      st: 'idle',
      kind: 'claude',
      age: 4,
      waiting_for_children: true,
      children: { running: 2, needs_you: 0, failed: 0 },
      by_machine: { 'This Mac': { running: 2, needs_you: 0, failed: 0 } },
    },
    w1: {
      st: 'work',
      kind: 'claude',
      age: 2,
      parent: lead.id,
    },
  });
  await expect(row.locator('.cpill')).toHaveText('· 2');
  await expect(row.locator('.lface')).not.toHaveAttribute('data-ring', /.+/);
  await expect(strip).toHaveText('Ready to chat · 2 agents running');
  await expect(shead).toContainText('Ready to chat · 2 agents running');
});

test('multi_session_worktree_row_urgent_need_keeps_needs_you_slot_label', async ({ app, core }) => {
  openQuiet(core);
  const proj = core.project('demo');
  core.shell(proj, 'NeedOne');
  core.shell(proj, 'ReadyOne');
  const harness = await setupHarness(app);
  await openWindow(app, {}, core);

  const sharedWt = `${proj}/wt-shared`;
  harness.set({
    NeedOne: {
      st: 'need',
      kind: 'claude',
      cwd: sharedWt,
      age: 1,
    },
    ReadyOne: {
      st: 'idle',
      kind: 'claude',
      cwd: sharedWt,
      age: 3,
      waiting_for_children: true,
      children: { running: 2, needs_you: 0, failed: 0 },
    },
  });

  const row = app.locator('.row.wt2', { hasText: 'NeedOne' });
  await expect(row).toBeVisible();
  const slot = row.locator('.rslot');
  await expect(slot).toHaveAttribute('data-mark', 'need');
  await expect(slot).toHaveAttribute('title', /Needs you/);
  await expect(slot).toHaveAttribute('aria-label', /Needs you/);
  await expect(slot).not.toHaveAttribute('title', /Ready to chat/);
  await expect(slot).not.toHaveAttribute('aria-label', /Ready to chat/);
});

test('split_pane_ready_strip_selects_its_own_session_and_opens_lineage', async ({ app, core }) => {
  openQuiet(core);
  const proj = core.project('demo');
  const other = core.shell(proj, 'Other');
  const lead = core.shell(proj, 'Lead');
  core.shell(proj, 'w1');
  const harness = await setupHarness(app);
  await openWindow(app, {}, core);
  await app.evaluate(
    ({ otherId, leadId }) => {
      localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [otherId]: [{ id: 'sp-lead', side: 'right', what: `session:${leadId}` }] }));
    },
    { otherId: other.id, leadId: lead.id },
  );
  await app.reload();
  await expect(app.locator(`.row.wt2[data-menu-session="${other.id}"]`)).toBeVisible();

  harness.set({
    Other: { st: 'idle', kind: 'claude', age: 2 },
    Lead: {
      st: 'idle',
      kind: 'claude',
      age: 4,
      waiting_for_children: true,
      children: { running: 1, needs_you: 0, failed: 0 },
      by_machine: { 'This Mac': { running: 1, needs_you: 0, failed: 0 } },
    },
    w1: { st: 'work', kind: 'claude', age: 1, parent: lead.id },
  });

  // Open `Other` as the active tab; `Lead` is rendered in the split pane beside it.
  await app.locator(`.row.wt2[data-menu-session="${other.id}"]`).click();
  await expect(app.locator('.shead')).toContainText('Other');

  const splitStrip = app.locator('[data-split-id="sp-lead"] button.wline.ready');
  await expect(splitStrip).toBeVisible();
  await expect(splitStrip).toHaveText('Ready to chat · 1 agent running');
  // `Other` is still the active session before clicking the split's ready strip.
  await expect(app.locator('.shead')).toContainText('Other');

  // Clicking the split's ready strip selects `Lead` first and opens Inspector Lineage for `Lead`.
  await splitStrip.click();
  await expect(app.locator('.shead')).toContainText('Lead');
  await expect(app.locator('[data-sec="lineage"]').first()).toBeVisible();
});
