// SET-PARITY-01: Pause everything. Mac app control stops first and on its own: it acts on the screen now, and no other
// stop that fails or hangs may hold it back. The core has no global pause, so then this runs the stops it already has: the composer's
// Stop on every agent mid-turn, and the Schedules view's own switch on every schedule and trigger of this Mac. Nothing
// is remembered and nothing is held back: each schedule and trigger goes on again where it is switched off, and a later
// start (a person's, a lead's, another session's) still runs.
import type { CoreClient } from '../api';
import { interruptTurn } from '../chat/interrupt';
import { STOP_RETURN_EVENT } from '../chat/stopped';
import { getDraft, setDraft } from '../composer-drafts';
import { errorNote, notePlain, rawError, UNSAVED_HANDS_STOP, type Note } from '../errors';
import { sendHands } from '../hands/send';
import type { T } from '../i18n';
import { listSchedules, pauseSchedule, scheduleList, triggerOp } from '../schedule/schedules';
import type { Session } from '../types';

/** `hands`: why Mac app control could not stop or save the stop; absent when it did. */
export type Paused = { agents: number; schedules: number; triggers: number; failed: unknown[]; hands?: unknown };

/** No answer for this long counts as not stopped, and the other stops go on. */
const HANDS_WAIT_MS = 3_000;
let running: Promise<Paused> | null = null;

/** A second press while one runs (a held Enter, the palette beside the button) joins it. */
export function pauseEverything(core: CoreClient, sessions: Session[]): Promise<Paused> {
  return (running ??= run(core, sessions).finally(() => (running = null)));
}

/** Ends every Mac app lease and holds new ones until Resume. Answers why it did not, or undefined. */
function stopHands(core: CoreClient): Promise<unknown> {
  const asked = sendHands(core, 'hands_kill_switch', { reason: 'pause_everything' }).then(
    () => undefined,
    (e: unknown) => e ?? new Error('hands stop failed'),
  );
  return Promise.race([asked, new Promise((done) => setTimeout(() => done(new Error('core did not answer')), HANDS_WAIT_MS))]);
}

async function run(core: CoreClient, sessions: Session[]): Promise<Paused> {
  const hands = await stopHands(core);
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
  // The agents go first of the rest, so their Esc is on the wire before either list is read.
  const [agents, off, held] = await Promise.all([
    all(sessions.filter((s) => s.state === 'running' && s.kind !== 'shell' && s.attention.working).map((s) => interruptTurn(core, s, mergeLiveDraft))),
    schedules(),
    triggers(),
  ]);
  return { agents, schedules: off, triggers: held, failed, hands };
}

/** The result in words: Mac app control first, then the rest; with a refusal, what was not stopped and why. `say` words the
 *  refusal for the place it shows in: the default is a status note, which copies on a click. */
export function pausedNote(t: T, r: Paused, say: (t: T, e: unknown) => string = notePlain): Note {
  const words = [
    r.hands === undefined
      ? t('hands.pause.done')
      : UNSAVED_HANDS_STOP.test(rawError(r.hands))
        ? t('step.err.handsStopUnsaved')
        : t('hands.pause.failed', { error: say(t, r.hands) }),
    t('approvals.pause.done', { agents: r.agents, schedules: r.schedules, triggers: r.triggers }),
    r.failed.length > 0 && t('approvals.pause.failed', { error: say(t, r.failed[0]) }),
  ].filter(Boolean).join(' · ');
  const why = r.hands ?? r.failed[0];
  return why === undefined ? words : errorNote(words, why);
}
