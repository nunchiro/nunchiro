// No key goes to a Mac over a Read only link, whoever sends it (terminal/keys.ts, pane/store.ts, machines/watch.ts).
import { expect, test } from '@playwright/test';
import { CoreRefusal } from '../src/api';
import { fleetFrom, setFleet } from '../src/machines/fleet';
import { mayWrite, setWatched, watchOnly } from '../src/machines/watch';
import { blocked } from '../src/pane/store';
import { inTurn, isLost, knowSessions, ordered } from '../src/terminal/keys';
import type { Decision, Session } from '../src/types';

const session = (pending: Decision[], machine?: string) =>
  ({ id: machine ? `far-${machine}` : 'local', state: 'running', machine, pending }) as Session;

const dialog: Decision = {
  id: 'd-dialog',
  session_id: 's',
  scope: '',
  kind: 'dialog',
  text: 'Continue?',
  choices: [{ label: 'Continue', keys: ['enter'], changes_settings: false }],
  observed_at: 0,
  actionable: true,
};

const screenPerm = (actionable: boolean): Decision => ({
  id: actionable ? 'd-screen-live' : 'd-screen-restored',
  session_id: 's',
  scope: '',
  kind: 'permission',
  text: 'Run command?',
  choices: [],
  observed_at: 0,
  actionable,
  sources: ['screen'],
});

const refusal = (p: Promise<unknown>) => p.then(() => null, (e: unknown) => e);

test.afterEach(() => {
  setWatched([]);
  knowSessions([]);
});

test('unknown link right stays writable until a snapshot marks it Read only, and mayWrite follows watchOnly', () => {
  expect(watchOnly('studio')).toBe(false);
  expect(mayWrite({ machine: 'studio' })).toBe(true);
  expect(mayWrite(null)).toBe(true);
  expect(mayWrite(undefined)).toBe(true);
  expect(mayWrite({})).toBe(true);

  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'read-only' }, { machine: 'macbook', access: 'auto' }, { machine: 'unset' }] }));
  expect(watchOnly('studio')).toBe(true);
  expect(mayWrite({ machine: 'studio' })).toBe(false);
  expect(mayWrite({ machine: 'macbook' })).toBe(true);
  expect(mayWrite({ machine: 'unset' })).toBe(true);
  expect(mayWrite({ machine: 'unlisted' })).toBe(true);
  expect(mayWrite({ machine: undefined })).toBe(true);

  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'auto' }] }));
  expect(watchOnly('studio')).toBe(false);
  expect(mayWrite({ machine: 'studio' })).toBe(true);
});

test('ordered blocks every write to a Read only Mac without calling send, allows close, reads and writable Macs', async () => {
  knowSessions([
    { id: 'far-ro', machine: 'studio', pending: [{ id: 'ask-ro' }] as Session['pending'] },
    { id: 'far-rw', machine: 'macbook', pending: [{ id: 'ask-rw' }] as Session['pending'] },
    { id: 'local', pending: [{ id: 'ask-local' }] as Session['pending'] },
  ]);
  const sent: string[] = [];
  const send = (r: { op: string; [k: string]: unknown }) => {
    sent.push(r.op === 'remote' ? `remote:${(r.request as { op: string }).op}` : r.op);
    return Promise.resolve({});
  };

  // Before the fleet snapshot arrives, the link's right is not known yet: keeps today's pass-through.
  await ordered({ op: 'send_text', id: 'far-ro', text: 'early' }, send);
  expect(sent).toEqual(['send_text']);
  sent.length = 0;

  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'read-only' }, { machine: 'macbook', access: 'auto' }] }));
  const writes: { op: string; [k: string]: unknown }[] = [
    { op: 'send_text', id: 'far-ro', text: 'a' },
    { op: 'send_text', id: 'far-ro', text: 'hello', composer: true, seen: [] },
    { op: 'send_keys', id: 'far-ro', keys: ['enter'], composer: true, seen: [] },
    { op: 'send_keys', id: 'far-ro', keys: ['esc'], seen: [] },
    { op: 'set_mode', id: 'far-ro', mode: 'plan' },
    { op: 'answer', item: 'ask-ro', answer: { type: 'allow_once' }, confirmed: false },
    { op: 'remote', machine: 'studio', request: { op: 'agent_prompt', id: 'far-ro', text: 'hi' } },
  ];
  for (const req of writes) {
    const err = await refusal(ordered(req, send));
    expect(err).toBeInstanceOf(CoreRefusal);
    expect((err as CoreRefusal).knownCode).toBe('read_only_link');
    expect((err as CoreRefusal).message).toContain('studio');
  }
  const composerErr = await refusal(
    inTurn('far-ro', async () => {
      await ordered({ op: 'send_text', id: 'far-ro', text: 'hi', composer: true, seen: [] }, send);
      await ordered({ op: 'send_keys', id: 'far-ro', keys: ['enter'], composer: true, seen: [] }, send);
    }),
  );
  expect(composerErr).toBeInstanceOf(CoreRefusal);
  expect((composerErr as CoreRefusal).knownCode).toBe('read_only_link');
  expect(isLost('far-ro')).toBe(false);
  expect(sent).toEqual([]);

  // Close, non-writes, writable Macs and local sessions still go through.
  await ordered({ op: 'close', id: 'far-ro' }, send);
  await ordered({ op: 'read', id: 'far-ro' }, send);
  await ordered({ op: 'send_text', id: 'far-rw', text: 'ok' }, send);
  await ordered({ op: 'send_text', id: 'local', text: 'ok' }, send);
  expect(sent).toEqual(['close', 'read', 'send_text', 'send_text']);

  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'auto' }] }));
  await ordered({ op: 'send_text', id: 'far-ro', text: 'after' }, send);
  expect(sent).toEqual(['close', 'read', 'send_text', 'send_text', 'send_text']);
});

test('blocked stays false over a Read only link for dialogs and screen-only prompts, and returns when writable', () => {
  expect(blocked(session([dialog]))).toBe(true);
  expect(blocked(session([dialog], 'studio'))).toBe(true);
  expect(blocked(session([screenPerm(false)], 'studio'))).toBe(true);
  expect(blocked(session([screenPerm(true)], 'studio'))).toBe(false);

  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'read-only' }, { machine: 'macbook', access: 'auto' }] }));
  expect(blocked(session([dialog], 'studio'))).toBe(false);
  expect(blocked(session([screenPerm(false)], 'studio'))).toBe(false);
  expect(blocked(session([screenPerm(true)], 'studio'))).toBe(false);
  expect(blocked(session([dialog], 'macbook'))).toBe(true);
  expect(blocked(session([dialog]))).toBe(true);

  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'auto' }] }));
  expect(blocked(session([dialog], 'studio'))).toBe(true);
});
