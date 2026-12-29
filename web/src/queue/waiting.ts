// Messages of other senders that wait for a gap in a session (crates/nunchiro-core: the gap rule). Pure: the tree's rows
// are drawn in Node by the specs, so nothing here loads a stylesheet.
import type { Key } from '../i18n';
import { status, type SendRow, type Session } from '../types';

/** Another sender's queued row of `s`, with why it waits (`send_waits`). */
export type Knock = SendRow & { wait?: string };
export const waitingOf = (s: Session): Knock[] =>
  (s.send_queue ?? []).filter((r) => r.status === 'queued' && r.sender !== 'user').map((r) => ({ ...r, wait: s.send_waits?.[r.id] }));

/** The words of each reason of the core (`send_waits`). `stop_slow` has the words of `stopping`:
 *  the composer's own say "your message", and this one is another sender's. */
export const WHY: Record<string, Key> = {
  typing: 'knock.why.typing',
  turn: 'knock.why.turn',
  direct: 'knock.why.direct',
  terminal_text: 'knock.why.terminal_text',
  later: 'knock.why.later',
  attached: 'knock.why.attached',
  stuck: 'knock.why.stuck',
  dialog: 'knock.why.dialog',
  switch: 'chat.held.switch',
  stopping: 'chat.held.stopping',
  stop_slow: 'chat.held.stopping',
  mode: 'chat.held.mode',
};

/** It waits because the owner chose so. */
export const byChoice = (r: Knock) => r.wait === 'later' || r.wait === 'attached';

const LATE_MS = 10 * 60_000;
// When this window first saw each message of another Mac: that Mac's clock can be wrong, and a late envelope is better than
// a false one. A reload counts again.
const seen = new Map<string, Map<string, number>>();
/** The messages that should go in by themselves while the agent does nothing and waits for nobody (a stale turn still runs,
 *  and red and orange rows say their own trouble), and when the first of them is late: after more than 10 minutes. */
export function lateOf(s: Session, now = Date.now()): { n: number; at: number } {
  const rows = waitingOf(s);
  const was = seen.get(s.id);
  const from = new Map(rows.map((r) => [r.id, s.machine ? (was?.get(r.id) ?? now) : r.at]));
  if (s.machine && rows.length) seen.set(s.id, from);
  else seen.delete(s.id);
  const due = ['idle', 'done'].includes(status(s)) ? rows.filter((r) => !byChoice(r)) : [];
  return { n: due.length, at: Math.min(...due.map((r) => from.get(r.id)!)) + LATE_MS + 1 };
}
