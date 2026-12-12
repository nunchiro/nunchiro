// CMD-CHAT-01: the list waits for the turn a release started to finish (the session's `completion_seq` passing the one at
// the send). A local slash command ends its command state in the core (CMD-CLASS-01) and so counts too; the 15 s timer
// that once freed the list behind a release that started no turn is gone. Model checks on queued.ts, no page.
import { expect, test } from '@playwright/test';
import type { Session } from '../src/types';

const store = new Map<string, string>();
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), removeItem: (k: string) => void store.delete(k) },
});
const { enqueue, nextRow, queueOf } = await import('../src/chat/queued');

const session = (over: { working?: boolean; seq?: number } = {}) =>
  ({ id: 's1', state: 'running', pending: [], attention: { working: over.working ?? false }, completion_seq: over.seq ?? 0 }) as unknown as Session;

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
