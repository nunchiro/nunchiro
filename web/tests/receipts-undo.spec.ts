// Receipts & 24h Undo in Digest (Desktop): Loop, Roadmap, Tidy, Stall and failed Schedule items leave the interactive
// Decisions card list and render as Receipts in Digest with Undo only when core can restore within 24h, showing
// "Changed after this. Not undone." when target data moved, and retiring the "Answer it on its card in Decisions" route.
import { expect, openWindow, test } from './fixtures';
import { plan } from '../src/queue/answer';
import { hasCard } from '../src/tree/decisions';
import { makeT } from '../src/i18n';

const ownerItem = (id: string, text: string, own: object) => ({
  id,
  session_id: 's',
  scope: 'owner',
  kind: 'owner',
  text,
  choices: [],
  sources: ['owner'],
  observed_at: Date.now() - 60_000,
  actionable: true,
  reconciled: false,
  hook_event_id: null,
  owner: own,
});

test('receipts_leave_decisions_and_render_with_honest_undo_in_digest', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  const now = Date.now();
  const receiptItems = [
    ownerItem('o-loop', 'keep open loop: promised to Mina: notes', {
      type: 'loop',
      change: 'add',
      row: { id: 'L1', kind: 'promise', who: 'Mina', what: 'notes', source: 'Chief', at: now - 30_000 },
      from: 'Chief',
    }),
    ownerItem('o-roadmap', 'propose roadmap', { type: 'roadmap', place: alpha, text: '1. Ship · open' }),
    ownerItem('o-tidy', "Scout's USER.md is over 6 KB", { type: 'tidy', teammate: 'm1', name: 'Scout', file: 'USER.md', place: alpha }),
    ownerItem('o-stall', 'task t1 is stuck', { type: 'stall', task: 't1', title: 'Add tax', place: alpha, seat: 'Builder' }),
    ownerItem('o-sched-fail', 'schedule failed', {
      type: 'schedule',
      change: 'failed',
      id: 'e1',
      run: { kind: 'claude', project: alpha, label: 'Nightly' },
      when: { at: '09:00', daily: true },
      place: alpha,
      line: 'Nightly · Every day 9:00 AM',
      reason: 'exit 1',
    }),
  ];
  const receipts = [
    {
      id: 'rcpt-loop-add',
      at: now - 120_000,
      group: 'notes',
      kind: 'loop_add',
      text: 'Added open loop L1: promised to Mina: send Q4 notes',
      detail: 'from Chief',
      taint: 'tool',
      undoable: true,
      undo_until: now + 24 * 60 * 60 * 1000 - 120_000,
    },
    {
      id: 'rcpt-tidy-notice',
      at: now - 100_000,
      group: 'notes',
      kind: 'tidy',
      text: "Scout's MEMORY.md is over the 6 KB its brief quotes",
      place: alpha,
      can_tidy: true,
      undoable: false,
    },
    {
      id: 'rcpt-roadmap-moved',
      at: now - 180_000,
      group: 'notes',
      kind: 'roadmap',
      text: "Updated alpha's roadmap",
      place: alpha,
      undoable: true,
      undo_until: now + 24 * 60 * 60 * 1000 - 180_000,
    },
    {
      id: 'rcpt-expired',
      at: now - 25 * 60 * 60 * 1000,
      group: 'notes',
      kind: 'loop_close',
      text: 'Closed open loop L0: waiting for Alex: reply',
      undoable: false,
    },
    {
      id: 'rcpt-unknown',
      at: now - 60_000,
      group: 'notes',
      kind: 'unknown',
      text: 'Recorded an unrecognized effect',
      undoable: false,
    },
    {
      id: 'rcpt-sched-fail',
      at: now - 30_000,
      group: 'schedules',
      kind: 'schedule_failed',
      text: 'Schedule failed: Nightly · Every day 9:00 AM',
      detail: 'exit 1',
      place: alpha,
      entry: 'e1',
      undoable: false,
      wrong: true,
    },
  ];
  const undoneIds = new Set<string>();
  const tidiedIds = new Set<string>();
  const undoCalls: string[] = [];
  const tidyCalls: string[] = [];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const msg = JSON.parse(m);
      if (msg.event === 'snapshot') {
        msg.owner_decisions = [...(msg.owner_decisions ?? []), ...receiptItems];
      }
      if (msg.response?.Ok?.type === 'daily') {
        msg.response.Ok.digest.shows = 'off';
        msg.response.Ok.digest.modes.notes = 'card';
        msg.response.Ok.digest.lines.push({
          at: now - 90_000,
          group: 'notes',
          text: 'Legacy pre-upgrade roadmap line',
          item: 'o-legacy-roadmap',
          kind: 'roadmap',
        });
        msg.response.Ok.digest.receipts = receipts
          .filter((r) => !tidiedIds.has(r.id))
          .map((r) => (undoneIds.has(r.id) ? { ...r, undoable: false, undone_at: now } : r));
      }
      ws.send(JSON.stringify(msg));
    });
    ws.onMessage((m) => {
      if (typeof m !== 'string') return server.send(m);
      const parsed = JSON.parse(m);
      if (parsed?.request?.op === 'receipt_undo') {
        const id = parsed.request.id as string;
        undoCalls.push(id);
        if (id === 'rcpt-roadmap-moved') {
          return ws.send(JSON.stringify({ id: parsed.id, response: { Err: 'Changed after this. Not undone.' } }));
        }
        undoneIds.add(id);
        return ws.send(JSON.stringify({ id: parsed.id, response: { Ok: { type: 'ack' } } }));
      }
      if (parsed?.request?.op === 'task' && parsed?.request?.operation === 'digest-tidy') {
        const id = String(parsed.request.text ?? '').trim();
        tidyCalls.push(id);
        tidiedIds.add(id);
        return ws.send(
          JSON.stringify({
            id: parsed.id,
            response: {
              Ok: {
                type: 'daily',
                digest: {
                  since: 0,
                  modes: { notes: 'card', merged: 'digest', reviews: 'digest', schedules: 'digest', stalls: 'digest', suggestions: 'digest' },
                  shows: 'off',
                  counts: { merged: 0, reviews: 0, passed: 0, schedules: 0, wrong: 1 },
                  lines: [],
                  cards: 0,
                  receipts: receipts
                    .filter((r) => !tidiedIds.has(r.id))
                    .map((r) => (undoneIds.has(r.id) ? { ...r, undoable: false, undone_at: now } : r)),
                },
              },
            },
          }),
        );
      }
      server.send(m);
    });
  });

  await openWindow(app, {}, core);

  // None of Loop, Roadmap, Tidy, Stall, or failed Schedule appear in the interactive Decisions card list.
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw')).toContainText('Nothing waiting');
  await expect(app.locator('.dw [data-loop], .dw [data-tidy], .dw [data-stall], .dw [data-schedule-card="failed"]')).toHaveCount(0);

  // Activity in the Board shows the Receipts section with timestamp/age and native <button type="button"> Undo ONLY when undoable.
  await expect(app.locator('[data-digest-tab]')).toHaveCount(0);
  await expect(app.locator('[data-digest-row]')).toHaveCount(0);
  await app.keyboard.press('Meta+KeyK');
  await app.locator('#palette-list [data-command="digest.open"]').click();
  await expect(app.locator('.board .road-panel[data-panel-kind="act"]')).toBeVisible();
  const sec = app.locator('.dgv [data-receipts-section]');
  await expect(sec).toBeVisible();
  await expect(sec).not.toContainText(/\bcore\b/i);

  // Legacy pre-upgrade receipt-kind line still renders in Digest even when modes.notes === 'card'.
  await expect(app.locator('.dgv')).toContainText('Legacy pre-upgrade roadmap line');

  const loopRow = sec.locator('[data-receipt="rcpt-loop-add"]');
  await expect(loopRow).toContainText('Added open loop L1: promised to Mina: send Q4 notes');
  await expect(loopRow).toContainText('after reading: a tool');
  const loopUndo = loopRow.locator('button[type="button"][data-act="undo"]');
  await expect(loopUndo).toBeVisible();
  await expect(loopUndo).toHaveText('Undo');
  // With an Undo on the page, the foot no longer claims that nothing here needs a press.
  await expect(app.locator('.dgv .dg-foot')).toHaveText('Nothing here needs you. Undo stays here if you change your mind.');

  // Pending oversize-memory Tidy receipt exposes native <button type="button"> "Tidy now" and invokes digest-tidy.
  const tidyRow = sec.locator('[data-receipt="rcpt-tidy-notice"]');
  const tidyBtn = tidyRow.locator('button[type="button"][data-act="tidy-now"]');
  await expect(tidyBtn).toBeVisible();
  await expect(tidyBtn).toHaveText('Tidy now');
  await expect(tidyRow.locator('[data-act="undo"]')).toHaveCount(0);
  await tidyBtn.click();
  await expect.poll(() => tidyCalls).toContain('rcpt-tidy-notice');
  await expect(sec.locator('[data-receipt="rcpt-tidy-notice"]')).toHaveCount(0);

  // Expired, unknown, and non-reversible receipts offer NO Undo button.
  await expect(sec.locator('[data-receipt="rcpt-expired"] [data-act="undo"]')).toHaveCount(0);
  await expect(sec.locator('[data-receipt="rcpt-unknown"] [data-act="undo"]')).toHaveCount(0);
  await expect(sec.locator('[data-receipt="rcpt-sched-fail"] [data-act="undo"]')).toHaveCount(0);

  // Clicking Undo on Loop-add calls receipt_undo and removes the Undo button cleanly.
  await loopUndo.click();
  await expect.poll(() => undoCalls).toContain('rcpt-loop-add');
  await expect(loopRow.locator('[data-act="undo"]')).toHaveCount(0);
  await expect(loopRow).toHaveAttribute('data-undone', 'true');

  // Clicking Undo when data moved shows "Changed after this. Not undone." cleanly.
  const movedRow = sec.locator('[data-receipt="rcpt-roadmap-moved"]');
  await movedRow.locator('button[type="button"][data-act="undo"]').click();
  await expect.poll(() => undoCalls).toContain('rcpt-roadmap-moved');
  await expect(movedRow).toContainText('Changed after this. Not undone.');
  await expect(movedRow).not.toHaveAttribute('data-undone', 'true');
});

test('retired_on_card_in_decisions_route_is_removed', () => {
  const t = makeT('en', 'en');
  const mk = (owner: object) =>
    ({
      id: 'x',
      kind: 'owner',
      session_id: 's',
      text: 'x',
      choices: [],
      sources: [],
      actionable: true,
      observed_at: 0,
      owner,
    }) as never;

  // Receipt kinds are never Decisions cards.
  for (const owner of [
    { type: 'loop', change: 'add' },
    { type: 'roadmap' },
    { type: 'tidy' },
    { type: 'stall' },
    { type: 'schedule', change: 'failed' },
  ]) {
    expect(hasCard(mk(owner)), JSON.stringify(owner)).toBe(false);
  }

  // No ask kind routes users with "Answer it on its card in Decisions" or any "in Decisions" bounce note.
  for (const owner of [
    { type: 'merge' },
    { type: 'schedule', change: 'add' },
    { type: 'schedule', change: 'failed' },
    { type: 'session_close' },
    { type: 'goal_end' },
    { type: 'loop', change: 'add' },
    { type: 'playbook' },
    { type: 'bot' },
    { type: 'outward' },
    { type: 'night_tidy' },
    { type: 'trigger' },
    { type: 'goal' },
    { type: 'install' },
    { type: 'skill_diff' },
    { type: 'step' },
    { type: 'lease' },
    { type: 'handoff' },
    { type: 'face_offer' },
    { type: 'machine_policy' },
    { type: 'effect_unknown' },
    { type: 'a_future_kind' },
  ]) {
    const p = plan(mk(owner), undefined, t);
    expect(p.note ?? '', JSON.stringify(owner)).not.toMatch(/in Decisions/i);
  }
});
