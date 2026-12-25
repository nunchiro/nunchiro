// What the window sends into a terminal of another Mac (web/src/terminal/keys.ts). Pure, no page: a fake core answers when told to.
import { expect, test } from '@playwright/test';
import { CoreRefusal } from '../src/api';
import { inTurn, isLost, knowSessions, ordered } from '../src/terminal/keys';
import type { Session } from '../src/types';

const far = (id: string) => ({ id, machine: 'macbook', pending: [{ id: `ask-${id}` }] as Session['pending'] });
knowSessions([...Array.from({ length: 14 }, (_, i) => far(`s${i + 1}`)), { id: 'local', pending: [] }]);

class FakeCore {
  sent: string[] = [];
  open: { ok: () => void; fail: (e: Error) => void }[] = [];
  /** As the client's `request`: keys show as their text, anything else as its kind. */
  request = (request: { op: string; [k: string]: unknown }) =>
    ordered(request, (r) => {
      this.sent.push(r.op === 'send_text' ? String(r.text) : r.op === 'send_keys' ? `<${r.keys}>` : `<${r.op}>`);
      return new Promise<unknown>((resolve, reject) => this.open.push({ ok: () => resolve({}), fail: reject }));
    });
  async answer(error?: Error) {
    const call = this.open.shift()!;
    if (error) call.fail(error);
    else call.ok();
    await new Promise((r) => setTimeout(r));
  }
}
const sendKey = (core: FakeCore, id: string, text: string) => core.request({ op: 'send_text', id, text }).then(() => 'sent', () => 'failed');
const stop = (core: FakeCore, id: string) => core.request({ op: 'send_keys', id, keys: ['esc'], seen: [] }).then(() => 'sent', () => 'failed');
/** The message box's words and their Enter, as useComposerSend sends them. */
const message = (core: FakeCore, id: string, text: string) =>
  inTurn(id, async () => {
    await core.request({ op: 'send_text', id, text, composer: true, seen: [] });
    await core.request({ op: 'send_keys', id, keys: ['enter'], composer: true, seen: [] });
  }).then(() => 'sent', () => 'failed');
const LOST = new CoreRefusal('machine macbook: SSH exit status: 255: Connection closed');

test('a failed key drops the keys that wait behind it, says so, and the next key is sent', async () => {
  const core = new FakeCore();
  for (const key of ['a', 'b', 'c']) void sendKey(core, 's1', key);
  expect(core.sent).toEqual(['a']);
  expect(isLost('s1')).toBe(false);
  await core.answer(LOST);
  expect(isLost('s1')).toBe(true);
  expect(isLost('other')).toBe(false);
  void sendKey(core, 's1', 'd');
  await core.answer();
  expect(core.sent).toEqual(['a', 'd']);
});

test('fifty quick keys arrive in order, the waiting ones together', async () => {
  const core = new FakeCore();
  const keys = Array.from({ length: 50 }, (_, i) => String.fromCharCode(65 + i));
  for (const [i, key] of keys.entries()) {
    void sendKey(core, 's2', key);
    if (i % 10 === 9) await core.answer();
  }
  while (core.open.length) await core.answer();
  expect(core.sent.join('')).toBe(keys.join(''));
  expect(core.sent.length).toBeLessThanOrEqual(6);
  expect(isLost('s2')).toBe(false);
});

test('a joined text stays below what a terminal takes at once, and a large paste goes alone', async () => {
  const core = new FakeCore();
  const paste = '한'.repeat(21_000); // 63,000 of the 65,536 bytes
  for (const text of ['a', 'b', paste, 'c', 'd']) void sendKey(core, 's3', text);
  while (core.open.length) await core.answer();
  expect(core.sent).toEqual(['a', 'b', paste, 'cd']);
});

test('a clear refusal drops the waiting keys without the note, a lost connection shows it', async () => {
  const core = new FakeCore();
  for (const key of ['a', 'b']) void sendKey(core, 's4', key);
  await core.answer(new CoreRefusal('read_only_link: this link is read only'));
  expect(core.sent).toEqual(['a']);
  expect(isLost('s4')).toBe(false);
  void sendKey(core, 's4', 'c');
  await core.answer(new Error('core disconnected'));
  expect(isLost('s4')).toBe(true);
});

test('one session does not wait for another, and a local terminal never waits', () => {
  const core = new FakeCore();
  for (const id of ['s5', 's6']) void sendKey(core, id, 'x');
  for (const key of ['1', '2', '3']) void sendKey(core, 'local', key);
  expect(core.sent).toEqual(['x', 'x', '1', '2', '3']);
});

test('Stop, a message with its Enter, an answer and a mode keep their place among the keys and are never joined', async () => {
  const core = new FakeCore();
  void sendKey(core, 's7', 'a');
  void sendKey(core, 's7', 'b');
  void stop(core, 's7');
  void sendKey(core, 's7', 'c');
  void message(core, 's7', 'hello');
  for (const key of ['d', 'e']) void sendKey(core, 's7', key);
  void core.request({ op: 'answer', item: 'ask-s7', answer: { type: 'allow_once' }, confirmed: false });
  void sendKey(core, 's7', 'f');
  void core.request({ op: 'set_mode', id: 's7', mode: 'plan' });
  void core.request({ op: 'remote', machine: 'macbook', request: { op: 'agent_prompt', id: 's7', text: 'hi' } });
  expect(core.sent).toEqual(['a']);
  while (core.open.length) await core.answer();
  expect(core.sent).toEqual(['a', 'b', '<esc>', 'c', 'hello', '<enter>', 'de', '<answer>', 'f', '<set_mode>', '<remote>']);
});

test('after a lost key Stop and the message still go, once, and only the waiting keys are dropped', async () => {
  const core = new FakeCore();
  const keys = [sendKey(core, 's8', 'a'), sendKey(core, 's8', 'b')];
  const whole = [stop(core, 's8'), message(core, 's8', 'hello')];
  keys.push(sendKey(core, 's8', 'c'));
  await core.answer(LOST);
  while (core.open.length) await core.answer();
  expect(core.sent).toEqual(['a', '<esc>', 'hello', '<enter>']);
  expect(await Promise.all(keys)).toEqual(['failed', 'failed', 'failed']);
  expect(await Promise.all(whole)).toEqual(['sent', 'sent']);
  expect(isLost('s8')).toBe(true);
});

test('a refused Stop keeps the keys behind it; one with an unknown end drops them and says so', async () => {
  const core = new FakeCore();
  void stop(core, 's9');
  void sendKey(core, 's9', 'a');
  await core.answer(new CoreRefusal('agent_blocked: a question is on the screen; answer it first'));
  await core.answer();
  expect(core.sent).toEqual(['<esc>', 'a']);
  void stop(core, 's9');
  await core.answer(LOST); // no key waited: the one who pressed Stop is told by its own note
  expect(isLost('s9')).toBe(false);
  void stop(core, 's9');
  void sendKey(core, 's9', 'b');
  await core.answer(LOST);
  expect(core.sent).toEqual(['<esc>', 'a', '<esc>', '<esc>']);
  expect(isLost('s9')).toBe(true);
});

test('the code uncertain, and a code that this window does not know, say that keys may be lost', async () => {
  const core = new FakeCore();
  for (const [id, code] of [['s10', 'uncertain'], ['s11', 'a_code_of_a_newer_mac']]) {
    void sendKey(core, id, 'a');
    await core.answer(new CoreRefusal(`${code}: text`, { code: code as never, params: {} }));
    expect(isLost(id)).toBe(true);
  }
});

test('what writes nothing into the terminal does not wait', () => {
  const core = new FakeCore();
  void sendKey(core, 's12', 'a');
  void sendKey(core, 's12', 'b');
  for (const op of ['resize', 'read', 'chat_page']) void core.request({ op, id: 's12' });
  expect(core.sent).toEqual(['a', '<resize>', '<read>', '<chat_page>']);
});

test('keys typed directly before a close arrive first, and a close behind a key without an answer still goes', async () => {
  const core = new FakeCore();
  const close = (id: string) => core.request({ op: 'close', id }).then(() => 'sent', () => 'failed');
  for (const key of ['a', 'b', '\r']) void sendKey(core, 's13', key);
  void close('s13');
  expect(core.sent).toEqual(['a']);
  while (core.open.length) await core.answer();
  expect(core.sent).toEqual(['a', 'b\r', '<close>']);

  const late = new FakeCore();
  for (const key of ['a', 'b']) void sendKey(late, 's14', key);
  const closed = late.request({ op: 'close', id: 's14' }).then(() => 'sent', () => 'failed');
  await late.answer(new CoreRefusal('machine macbook: SSH command timed out after 6000 ms'));
  expect(late.sent).toEqual(['a', '<close>']);
  await late.answer();
  expect(await closed).toBe('sent');
});
