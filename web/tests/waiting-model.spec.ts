// When a waiting message is late, and what the line says about each reason. Pure, no page.
import { readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { expect, test } from '@playwright/test';
import type { Session } from '../src/types';

registerHooks({ load: (url, context, next) => (url.endsWith('.css') ? { format: 'module', source: '', shortCircuit: true } : next(url, context)) });
const { lateOf, WHY } = await import('../src/queue/waiting');
const { en } = await import('../src/i18n/areas/chat');

const MIN = 60_000;
const NOW = 1_800_000_000_000;
let n = 0;
const session = (over: Partial<Session>, at = NOW): Session =>
  ({ id: `w${++n}`, kind: 'claude', state: 'running', pending: [], attention: { working: false, waiting: false, stale: false, failed: false, last_activity: 0 }, send_queue: [{ id: 'm', sender: 'core', at, content: 'x', status: 'queued' }], ...over }) as unknown as Session;
const isLate = (s: Session, now: number) => lateOf(s, now).at <= now;

test('late_is_more_than_ten_minutes: exactly 10 minutes is not', () => {
  const s = session({});
  expect(isLate(s, NOW + 10 * MIN)).toBe(false);
  expect(isLate(s, NOW + 10 * MIN + 1)).toBe(true);
  expect(lateOf(s, NOW).at).toBe(NOW + 10 * MIN + 1); // the tree draws again then
});

test('late_never_while_a_turn_runs: also when the turn is called stale after a long silence', () => {
  for (const attention of [{ working: true, stale: false }, { working: true, stale: true }])
    expect(isLate(session({ attention: { waiting: false, failed: false, last_activity: 0, ...attention } }), NOW + 60 * MIN), JSON.stringify(attention)).toBe(false);
});

for (const [name, at] of [['12 minutes behind', NOW - 12 * MIN], ['12 minutes ahead', NOW + 12 * MIN]] as const)
  test(`late_on_another_mac: its clock is ${name}; the 10 minutes run from the moment this window saw the message`, () => {
    const s = session({ machine: 'macbook' }, at);
    expect(isLate(s, NOW)).toBe(false);
    expect(isLate(s, NOW + 10 * MIN)).toBe(false);
    expect(isLate(s, NOW + 10 * MIN + 1)).toBe(true);
    // Seen while the agent worked: the time ran.
    const busy = session({ machine: 'macbook', attention: { working: true, waiting: false, stale: false, failed: false, last_activity: 0 } }, at);
    expect(isLate(busy, NOW)).toBe(false);
    expect(isLate({ ...busy, attention: { ...busy.attention, working: false } }, NOW + 11 * MIN)).toBe(true);
    // Another message in its place begins anew.
    expect(isLate({ ...s, send_queue: [{ ...s.send_queue![0], id: 'next' }] }, NOW + 11 * MIN)).toBe(false);
  });

test('every_reason_of_the_core_has_words: the attached one is a chip', () => {
  const core = (file: string, from: string, to: string) => {
    const text = readFileSync(new URL(`../../crates/nunchiro-core/src/sessions/${file}`, import.meta.url), 'utf8');
    const start = text.indexOf(from);
    expect(start, `${file}: ${from}`).toBeGreaterThan(-1);
    const body = text.slice(start, text.indexOf(to, start));
    return [...body.matchAll(/(?:Some\(|then_some\(|=> )"([a-z_]+)"/g)].map((m) => m[1]);
  };
  const reasons = new Set([...core('read.rs', 'fn send_waits_of', '\n}'), ...core('acp_steer.rs', 'fn send_wait(', '\n}'), ...core('next_switch.rs', 'fn send_wait(', '\n}'), ...core('deliver.rs', 'fn gap_hold(', '\n    }')]);
  expect([...reasons].sort()).toEqual(['attached', 'dialog', 'direct', 'later', 'mode', 'stop_slow', 'stopping', 'stuck', 'switch', 'terminal_text', 'turn', 'typing']);
  for (const why of reasons) if (why !== 'attached') expect(en[WHY[why] as keyof typeof en], why).toBeTruthy();
});
