// Keys typed in a terminal of another Mac (web/src/terminal/keys.ts). Pure, no page: a fake core answers when told to.
import { expect, test } from '@playwright/test';
import { CoreRefusal } from '../src/api';
import { isLost, sendKey } from '../src/terminal/keys';

class FakeCore {
  sent: string[] = [];
  open: { ok: () => void; fail: (e: Error) => void }[] = [];
  sendText = (_id: string, text: string) => {
    this.sent.push(text);
    return new Promise<unknown>((resolve, reject) => this.open.push({ ok: () => resolve({}), fail: reject }));
  };
  async answer(error?: Error) {
    const call = this.open.shift()!;
    if (error) call.fail(error);
    else call.ok();
    await new Promise((r) => setTimeout(r));
  }
}
const LOST = new CoreRefusal('machine macbook: SSH exit status: 255: Connection closed');

test('a failed key drops the keys that wait behind it, says so, and the next key is sent', async () => {
  const core = new FakeCore();
  for (const key of ['a', 'b', 'c']) void sendKey(core, 's1', key, true);
  expect(core.sent).toEqual(['a']);
  expect(isLost('s1')).toBe(false);
  await core.answer(LOST);
  expect(isLost('s1')).toBe(true);
  expect(isLost('other')).toBe(false);
  void sendKey(core, 's1', 'd', true);
  await core.answer();
  expect(core.sent).toEqual(['a', 'd']);
});

test('fifty quick keys arrive in order, the waiting ones together', async () => {
  const core = new FakeCore();
  const keys = Array.from({ length: 50 }, (_, i) => String.fromCharCode(65 + i));
  for (const [i, key] of keys.entries()) {
    void sendKey(core, 's2', key, true);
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
  for (const text of ['a', 'b', paste, 'c', 'd']) void sendKey(core, 's3', text, true);
  while (core.open.length) await core.answer();
  expect(core.sent).toEqual(['a', 'b', paste, 'cd']);
});

test('a clear refusal drops the waiting keys without the note, a lost connection shows it', async () => {
  const core = new FakeCore();
  for (const key of ['a', 'b']) void sendKey(core, 's4', key, true);
  await core.answer(new CoreRefusal('read_only_link: this link is read only'));
  expect(core.sent).toEqual(['a']);
  expect(isLost('s4')).toBe(false);
  void sendKey(core, 's4', 'c', true);
  await core.answer(new Error('core disconnected'));
  expect(isLost('s4')).toBe(true);
});

test('one session does not wait for another, and a local terminal never waits', () => {
  const core = new FakeCore();
  for (const id of ['s5', 's6']) void sendKey(core, id, 'x', true);
  for (const key of ['1', '2', '3']) void sendKey(core, 'local', key, false);
  expect(core.sent).toEqual(['x', 'x', '1', '2', '3']);
});
