// SET-PARITY-01: Pause everything. The core has no global pause, so this runs the stops it already has: the composer's
// Stop on every agent mid-turn, and the Schedules view's own switch on every schedule and trigger of this Mac. Nothing
// is remembered and nothing is held back: each schedule and trigger goes on again where it is switched off, and a later
// start (a person's, a lead's, another session's) still runs.
import type { CoreClient } from '../api';
import { interruptTurn } from '../chat/interrupt';
import { STOP_RETURN_EVENT } from '../chat/stopped';
import { getDraft, setDraft } from '../composer-drafts';
import { errorNote, notePlain, type Note } from '../errors';
import type { T } from '../i18n';
import { listSchedules, pauseSchedule, scheduleList, triggerOp } from '../schedule/schedules';
import type { Session } from '../types';

export type Paused = { agents: number; schedules: number; triggers: number; failed: unknown[] };

let running: Promise<Paused> | null = null;

/** A second press while one runs (a held Enter, the palette beside the button) joins it. */
export function pauseEverything(core: CoreClient, sessions: Session[]): Promise<Paused> {
  return (running ??= run(core, sessions).finally(() => (running = null)));
}

async function run(core: CoreClient, sessions: Session[]): Promise<Paused> {
  const failed: unknown[] = [];
  /** Runs every stop, keeps the refusals and answers how many went through. */
  const all = async (stops: Promise<unknown>[]) => {
    const done = await Promise.allSettled(stops);
    for (const d of done) if (d.status === 'rejected') failed.push(d.reason);
    return done.filter((d) => d.status === 'fulfilled').length;
  };
  /** A list that cannot be read is a failure, never an empty list. */
  const read = <R>(list: Promise<R[]>) => list.catch((e): R[] => (failed.push(e), []));
  const schedules = async () => {
    const on = await read(listSchedules(core).then(() => scheduleList().filter((s) => !s.paused)));
    return all(on.map((s) => pauseSchedule(core, s.id, true)));
  };
  const triggers = async () => {
    const on = await read(triggerOp<{ name: string; paused?: boolean }>(core, { do: 'list' }).then((list) => list.filter((x) => !x.paused)));
    return all(on.map((x) => triggerOp(core, { do: 'pause', name: x.name, paused: true })));
  };
  const mergeLiveDraft = (id: string, text: string) => {
    if (typeof window !== 'undefined' && typeof CustomEvent === 'function') {
      const ev = new CustomEvent(STOP_RETURN_EVENT, { detail: { id, text, merge: true }, cancelable: true });
      if (!window.dispatchEvent(ev)) return;
    }
    const box = typeof document !== 'undefined' ? document.querySelector<HTMLTextAreaElement>(`textarea[data-draft-for="${CSS.escape(id)}"]`) : null;
    const kept = box ? box.value : getDraft(id);
    const merged = kept ? `${text}\n${kept}` : text;
    if (box) box.value = merged;
    setDraft(id, merged);
  };
  // The agents go first in this list, so their Esc is on the wire before either list is read.
  const [agents, off, held] = await Promise.all([
    all(sessions.filter((s) => s.state === 'running' && s.kind !== 'shell' && s.attention.working).map((s) => interruptTurn(core, s, mergeLiveDraft))),
    schedules(),
    triggers(),
  ]);
  return { agents, schedules: off, triggers: held, failed };
}

/** The result in words; with a refusal, what was not paused and why. `say` words the refusal for the place it shows in:
 *  the default is a status note, which copies on a click. */
export function pausedNote(t: T, r: Paused, say: (t: T, e: unknown) => string = notePlain): Note {
  const done = t('approvals.pause.done', { agents: r.agents, schedules: r.schedules, triggers: r.triggers });
  if (!r.failed.length) return done;
  return errorNote(`${done} · ${t('approvals.pause.failed', { error: say(t, r.failed[0]) })}`, r.failed[0]);
}
