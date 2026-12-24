// Keys typed in a terminal. A session on another Mac gets one text at a time: keys typed meanwhile wait here and go together
// as the next one. When one fails, nobody knows whether it arrived, so the waiting ones are dropped (a command with a hole is
// another command), the terminal says so, and nothing is sent again. A local terminal sends each key at once.
import { useSyncExternalStore } from 'react';
import { CoreRefusal, type CoreClient } from '../api';

/** A terminal takes 64 KiB at once (pty.rs INPUT_BYTES), and a UTF-16 unit is at most 3 bytes: a longer text goes alone. */
const JOIN_MAX = 21_000;
/** What waits, for each session with a text on its way. */
const waiting = new Map<string, string[]>();
const lost = new Map<string, ReturnType<typeof setTimeout>>();
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());

export async function sendKey(core: Pick<CoreClient, 'sendText'>, id: string, text: string, remote: boolean) {
  if (!remote) return void core.sendText(id, text).catch(() => {});
  if (waiting.has(id)) return void waiting.get(id)!.push(text);
  const queue = [text];
  waiting.set(id, queue);
  try {
    while (queue.length) {
      let next = queue.shift()!;
      while (queue.length && next.length + queue[0].length <= JOIN_MAX) next += queue.shift();
      await core.sendText(id, next);
    }
  } catch (e) {
    // A refusal with a code is a clear answer: nothing was typed there.
    if (!(e instanceof CoreRefusal && e.wireCode)) {
      clearTimeout(lost.get(id));
      lost.set(id, setTimeout(() => (lost.delete(id), emit()), 10_000));
      emit();
    }
  }
  waiting.delete(id);
}
export const isLost = (id: string) => lost.has(id);
export const useLost = (id: string) => useSyncExternalStore((f) => (subs.add(f), () => void subs.delete(f)), () => isLost(id));
