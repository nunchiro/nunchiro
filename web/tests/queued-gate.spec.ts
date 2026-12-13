// CMD-CHAT-01: the list waits for the turn a release started to finish (the session's `completion_seq` passing the one at
// the send). A local slash command ends its command state in the core (CMD-CLASS-01) and so counts too; the 15 s timer
// that once freed the list behind a release that started no turn is gone for Claude's normal turns. Where the core counts
// no completion (another agent, a `!` shell row) an idle session still frees the list after a bound. Model checks on queued.ts, no page.
import { expect, test } from '@playwright/test';
import type { Session } from '../src/types';

const store = new Map<string, string>();
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), removeItem: (k: string) => void store.delete(k) },
});
const { enqueue, finishSteer, nextRow, queueOf } = await import('../src/chat/queued');

const session = (over: { working?: boolean; compacting?: boolean; seq?: number; kind?: string } = {}) =>
  ({ id: 's1', kind: over.kind ?? 'claude', state: 'running', pending: [], attention: { working: over.working ?? false, compacting: over.compacting }, completion_seq: over.seq ?? 0 }) as unknown as Session;

/** Runs `body` with a clock the test moves. */
function withClock(body: (at: (ms: number) => void) => void) {
  const real = Date.now;
  try {
    let now = 1_000_000;
    Date.now = () => now;
    body((ms) => void (now = 1_000_000 + ms));
  } finally {
    Date.now = real;
  }
}

test.beforeEach(() => store.clear());

test('gate_is_lifted_by_the_finished_turn_only', () => {
  const real = Date.now;
  try {
    let now = 1_000_000;
    Date.now = () => now;
    const s = session();
    enqueue(s, '/compact');
    enqueue(s, 'after the command');
    expect(nextRow(s).row?.text).toBe('/compact');
    // The release started no turn the window can see: idle, count unchanged. Time alone frees nothing.
    for (const wait of [1_000, 16_000, 120_000]) {
      now = 1_000_000 + wait;
      expect(nextRow(session()), `idle ${wait} ms after the release`).toEqual({});
    }
    expect(queueOf('s1')?.rows.map((r) => r.text)).toEqual(['after the command']);
    // The command ended in the core: its completion count passes the one at the send.
    expect(nextRow(session({ seq: 1 })).row?.text).toBe('after the command');
  } finally {
    Date.now = real;
  }
});

test('gate_holds_while_the_turn_works_and_frees_at_its_end', () => {
  const s = session();
  enqueue(s, 'one');
  enqueue(s, 'two');
  expect(nextRow(s).row?.text).toBe('one');
  expect(nextRow(session({ working: true })).row).toBeUndefined();
  expect(nextRow(session({ working: true, seq: 1 })).row).toBeUndefined(); // ready() waits for the turn to rest
  expect(nextRow(session({ seq: 1 })).row?.text).toBe('two');
});

test('claude_normal_turn_waits_for_its_completion_with_no_timer', () => {
  withClock((at) => {
    const s = session();
    enqueue(s, 'one');
    enqueue(s, 'two');
    expect(nextRow(s).row?.text).toBe('one');
    // A long Claude turn the window sees idle for a moment (a tool wait between snapshots): the count is the only word.
    for (const wait of [1_000, 16_000, 600_000, 86_400_000]) {
      at(wait);
      expect(nextRow(session()), `idle ${wait} ms`).toEqual({});
    }
    expect(queueOf('s1')?.rows.map((r) => r.text)).toEqual(['two']);
    expect(nextRow(session({ seq: 1 })).row?.text).toBe('two');
  });
});

test('core_restart_resetting_the_count_below_the_gate_frees_the_list_once_idle', () => {
  const s = session({ seq: 7 });
  enqueue(s, 'one');
  enqueue(s, 'two');
  expect(nextRow(s).row?.text).toBe('one'); // gate at 7
  // The core restarted: its count starts again from 0. A working session still waits; a rested one is freed.
  expect(nextRow(session({ seq: 0, working: true })).row).toBeUndefined();
  expect(nextRow(session({ seq: 0, compacting: true })).row).toBeUndefined();
  expect(queueOf('s1')?.gate).toEqual({ seq: 7 });
  expect(nextRow(session({ seq: 0 })).row?.text).toBe('two');
});

test('codex_release_cannot_wedge_the_list_forever', () => {
  withClock((at) => {
    const s = session({ kind: 'codex' });
    enqueue(s, '/status'); // a Codex local command: the core counts no completion for it
    enqueue(s, 'next');
    expect(nextRow(s).row?.text).toBe('/status');
    at(1_000);
    expect(nextRow(session({ kind: 'codex' })).row).toBeUndefined();
    expect(nextRow(session({ kind: 'codex' })).retryIn).toBeGreaterThan(0); // the window is told when to look again
    at(60_000);
    expect(nextRow(session({ kind: 'codex', working: true })).row, 'a working turn is never cut in on').toBeUndefined();
    expect(nextRow(session({ kind: 'codex' })).row?.text).toBe('next');
  });
});

test('shell_row_in_a_claude_session_cannot_wedge_the_list_forever', () => {
  withClock((at) => {
    const s = session();
    enqueue(s, '!ls'); // a shell escape: no local_command record, no completion
    enqueue(s, 'next');
    expect(nextRow(s).row?.text).toBe('!ls');
    at(1_000);
    expect(nextRow(session()).row).toBeUndefined();
    at(60_000);
    expect(nextRow(session()).row?.text).toBe('next');
  });
});

test('codex_send_now_gate_is_bounded_too', () => {
  withClock((at) => {
    const s = session({ kind: 'codex', working: true });
    enqueue(s, 'steer me');
    enqueue(s, 'then');
    const row = queueOf('s1')!.rows[0];
    finishSteer('s1', row.id, s);
    expect(nextRow(session({ kind: 'codex' })).row).toBeUndefined();
    at(60_000);
    expect(nextRow(session({ kind: 'codex' })).row?.text).toBe('then');
  });
});

test('queued_rows_wait_while_the_session_is_compacting', () => {
  const s = session();
  enqueue(s, 'later');
  expect(nextRow(session({ compacting: true })).row).toBeUndefined();
  expect(queueOf('s1')?.rows).toHaveLength(1);
  expect(nextRow(session()).row?.text).toBe('later');
});
