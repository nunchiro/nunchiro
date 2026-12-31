// What the window sends into a terminal of another Mac goes there one at a time, in the order in which the user did it.
// Keys typed meanwhile wait here and go together as the next text. When one may not have arrived, the waiting keys are
// dropped (a command with a hole is another command) and the terminal says so. Everything else (Stop, a message with its
// Enter, an answer, a mode, a close) goes alone, also after a failure. Nothing is sent again. A session of this Mac never waits.
import { useEffect, useSyncExternalStore } from 'react';
import { CoreRefusal } from '../api';
import { mayWrite, onWatched, recheckFleet } from '../machines/watch';
import type { Session } from '../types';

type Req = { op: string; [k: string]: unknown };
/** `keys`: typed text, which may be joined with the next and dropped. */
type Turn = { keys?: string; run: (keys: string) => Promise<unknown>; ok: (reply: unknown) => void; fail: (e: unknown) => void };

/** The requests that write into a terminal of another Mac (`remote` carries `agent_prompt` there), and its close: what was typed before goes first. */
const WRITES = ['send_text', 'send_keys', 'set_mode', 'answer', 'agent_prompt', 'close'];
/** A terminal takes 64 KiB at once (pty.rs INPUT_BYTES), and a UTF-16 unit is at most 3 bytes: a longer text goes alone. */
const JOIN_MAX = 21_000;
/** What waits, for each session with something on its way. */
const waiting = new Map<string, Turn[]>();
/** The last snapshot's sessions; they stay while the window connects again. */
let sessions: Pick<Session, 'id' | 'machine' | 'pending'>[] = [];
export const knowSessions = (list: typeof sessions) => {
  sessions = list;
  emit();
};

/** The session of another Mac with this id, or where this item waits. */
const farSession = (to: string) => sessions.find((s) => s.machine && (s.id === to || s.pending.some((d) => d.id === to)));

/** A request of the client, in its turn when it writes into a terminal of another Mac. The message box's two sends
 *  (`composer`) are inside the turn that the box took for both. */
export function ordered(request: Req, send: (request: Req) => Promise<unknown>): Promise<unknown> {
  const r = request.op === 'remote' ? (request.request as Req) : request;
  if (!WRITES.includes(r.op)) return send(request);
  // Over a Read only link nothing goes, whichever part of the window sends it; the core of this Mac would refuse it too.
  const far = r.op === 'close' ? undefined : farSession(String(r.id ?? r.item));
  if (far && !mayWrite(far)) {
    recheckFleet();
    return Promise.reject(new CoreRefusal(`read_only_link: The link to ${far.machine} is Read only. Change it in Settings > Machines.`));
  }
  if (r.composer) return send(request);
  const typed = request.op === 'send_text';
  return inTurn(String(r.id ?? r.item), (keys) => send(typed ? { ...request, text: keys } : request), typed ? String(r.text) : undefined);
}

/** Runs `run` when all that the user sent before it into this terminal has its answer. `to`: a session, or an item that waits there. */
export function inTurn<T>(to: string, run: (keys: string) => Promise<T>, keys?: string): Promise<T> {
  const id = farSession(to)?.id ?? to;
  const queue = waiting.get(id);
  if (!queue && !sessions.some((s) => s.id === id && s.machine)) return run(keys ?? '');
  return new Promise((ok, fail) => {
    const turn = { keys, run, ok: ok as Turn['ok'], fail };
    if (queue) return void queue.push(turn);
    waiting.set(id, [turn]);
    void drain(id, waiting.get(id)!);
  });
}

async function drain(id: string, queue: Turn[]) {
  while (queue.length) {
    const now = [queue.shift()!];
    let keys = now[0].keys;
    while (keys !== undefined && queue[0]?.keys !== undefined && keys.length + queue[0].keys.length <= JOIN_MAX) {
      keys += queue[0].keys;
      now.push(queue.shift()!);
    }
    try {
      const reply = await now[0].run(keys ?? '');
      now.forEach((t) => t.ok(reply));
    } catch (e) {
      // A core refusal on a link this window still thought writable refreshes the fleet immediately.
      if (e instanceof CoreRefusal && e.knownCode === 'read_only_link') recheckFleet();
      // A refusal with a code is a clear answer, nothing was typed there; but `uncertain`, or a code of a newer Mac, is not.
      const unsure = !(e instanceof CoreRefusal && e.knownCode && e.knownCode !== 'uncertain');
      const dropped = keys !== undefined || unsure ? queue.filter((t) => t.keys !== undefined) : [];
      queue.splice(0, queue.length, ...queue.filter((t) => !dropped.includes(t)));
      if (unsure && (keys !== undefined || dropped.length)) {
        lost.set(id, (lost.get(id) ?? 0) + 1);
        emit();
      }
      [...now, ...dropped].forEach((t) => t.fail(e));
    }
  }
  waiting.delete(id);
}

/** The terminals that say that keys may be lost, with how often it happened. */
const lost = new Map<string, number>();
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());
const subscribe = (f: () => void) => (subs.add(f), () => void subs.delete(f));
const onVisible = (f: () => void) => (document.addEventListener('visibilitychange', f), () => document.removeEventListener('visibilitychange', f));
export const isLost = (id: string) => lost.has(id);
/** Whether the terminal says so: until it has shown (`shows`, in a visible window) for 10 seconds without a break. */
export function useLost(id: string, shows: boolean) {
  const times = useSyncExternalStore(subscribe, () => lost.get(id) ?? 0);
  const visible = useSyncExternalStore(onVisible, () => !document.hidden);
  useEffect(() => {
    if (!times || !shows || !visible) return;
    const timer = setTimeout(() => (lost.delete(id), emit()), 10_000);
    return () => clearTimeout(timer);
  }, [id, times, shows, visible]);
  return times > 0;
}
/** Whether this terminal's Mac is currently Read only: re-renders only when that changes. */
export function useReadOnly(id: string) {
  return useSyncExternalStore(
    (f) => {
      const a = subscribe(f);
      const b = onWatched(f);
      return () => (a(), b());
    },
    () => {
      const far = farSession(id);
      return !!far && !mayWrite(far);
    },
  );
}
