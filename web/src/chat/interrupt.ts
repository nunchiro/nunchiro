// CHAT-STOP: the one way the window stops an agent's running turn: the composer's Stop and Esc, and Pause everything.
import type { CoreClient } from '../api';
import type { Session } from '../types';
import { queueOf, recordStop, unsend } from './queued';
import { markStopped } from './stopped';

export const logRow = (s: Session, send: string) => (s as Session & { send_log?: { id: string; status: string }[] }).send_log?.find((r) => r.id === send);

/** One lone esc (the core's interrupt), with the session's queued rows held. A refused Esc takes the hold back and rejects. */
export function interruptTurn(core: CoreClient, target: Session) {
  // shortcut: a stop pressed inside the terminal pane never comes through here, so the list still goes in after it; upgrade when the core reports an interrupted turn.
  const undo = recordStop(target); // before the Esc: the turn's end must find the list already held
  // Ticket 1056: a sent row the core still holds is taken back before the Esc, so it never goes in after the Stop.
  for (const r of queueOf(target.id)?.rows ?? [])
    if (r.sent && logRow(target, r.sent.send)?.status === 'queued') void core.request({ op: 'cancel_send', id: target.id, send: r.sent.send }).then(() => unsend(target.id, r.id), () => {});
  markStopped(target.id); // N27
  return core.sendKeys(target.id, ['esc'], target.pending.map((d) => d.id)).catch((e) => {
    // ticket 115: what this window has drawn
    undo();
    throw e;
  });
}
