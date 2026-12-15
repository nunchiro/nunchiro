// CHAT-STOP: the one way the window stops an agent's running turn: the composer's Stop and Esc, and Pause everything.
import type { CoreClient } from '../api';
import { getDraft, setDraft } from '../composer-drafts';
import type { Session } from '../types';
import { cardHeldRows } from './held';
import { queueOf, recordStop, unsend } from './queued';
import { markStopped } from './stopped';

export const logRow = (s: Session, send: string) => (s as Session & { send_log?: { id: string; status: string }[] }).send_log?.find((r) => r.id === send);

/** One lone esc (the core's interrupt), with the session's queued rows held. A refused Esc takes the hold back and rejects. */
export async function interruptTurn(core: CoreClient, target: Session, onReturn?: (id: string, text: string) => void) {
  // shortcut: a stop pressed inside the terminal pane never comes through here, so the list still goes in after it; upgrade when the core reports an interrupted turn.
  const undo = recordStop(target); // before the Esc: the turn's end must find the list already held
  const cancelCore = (send: string) => core.request({ op: 'cancel_send', id: target.id, send });
  // Ticket 1056: a sent row the core still holds is taken back before the Esc, so it never goes in after the Stop.
  for (const r of queueOf(target.id)?.rows ?? [])
    if (r.sent && logRow(target, r.sent.send)?.status === 'queued') void cancelCore(r.sent.send).then(() => unsend(target.id, r.id), () => {});
  // UX-MID-01 §4.6: cancel any ACP stopping/stop_slow core row owned by the user BEFORE Esc, returning its words to the box.
  const waits = target.send_waits ?? {};
  const { own } = cardHeldRows((target as Session & { send_log?: Parameters<typeof cardHeldRows>[0] }).send_log);
  const stopping = own.filter((r) => waits[r.id] === 'stopping' || waits[r.id] === 'stop_slow');
  for (const r of stopping) {
    await cancelCore(r.id).then(
      () => {
        if (onReturn) return onReturn(target.id, r.content);
        const kept = getDraft(target.id);
        setDraft(target.id, kept ? `${r.content}\n${kept}` : r.content);
      },
      () => {},
    );
  }
  markStopped(target.id); // N27
  return core.sendKeys(target.id, ['esc'], target.pending.map((d) => d.id)).catch((e) => {
    // ticket 115: what this window has drawn
    undo();
    throw e;
  });
}
