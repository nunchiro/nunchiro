// CHAT-STOP: the one way the window stops an agent's running turn: the composer's Stop and Esc, and Pause everything.
import type { CoreClient } from '../api';
import { getDraft, setDraft } from '../composer-drafts';
import type { Session } from '../types';
import { cardHeldRows } from './held';
import { queueOf, recordStop, unsend } from './queued';
import { markStopped } from './stopped';

export const logRow = (s: Session, send: string) => (s as Session & { send_log?: { id: string; status: string }[] }).send_log?.find((r) => r.id === send);

type PendingSteer = { id: string; content: string };
const pendingSteers = new Map<string, PendingSteer[]>();

/** Records a freshly submitted ACP steer `send_id` before the next snapshot arrives so Stop cancels it too (§4.6). */
export function trackPendingSteer(sessionId: string, sendId: string, content: string) {
  const list = pendingSteers.get(sessionId) ?? [];
  if (list.some((r) => r.id === sendId)) return;
  pendingSteers.set(sessionId, [...list, { id: sendId, content }]);
}

/** Removes one or all tracked pending steer rows for `sessionId` once canceled or cleared. */
export function clearPendingSteer(sessionId: string, sendId?: string) {
  if (!sendId) return void pendingSteers.delete(sessionId);
  const next = (pendingSteers.get(sessionId) ?? []).filter((r) => r.id !== sendId);
  if (next.length) pendingSteers.set(sessionId, next);
  else pendingSteers.delete(sessionId);
}

/** Drops tracked pending steers that have reached a terminal status or whose session is gone. */
export function syncPendingSteers(sessions: Session[]) {
  if (!pendingSteers.size) return;
  const byId = new Map(sessions.map((s) => [s.id, s]));
  for (const [sid, list] of [...pendingSteers.entries()]) {
    const s = byId.get(sid);
    if (!s || s.state !== 'running') {
      pendingSteers.delete(sid);
      continue;
    }
    const kept = list.filter((r) => {
      const status = logRow(s, r.id)?.status;
      return !status || status === 'queued' || status === 'attempting';
    });
    if (kept.length) pendingSteers.set(sid, kept);
    else pendingSteers.delete(sid);
  }
}

/** One lone esc (the core's interrupt), with the session's queued rows held. A refused Esc takes the hold back and rejects. */
export async function interruptTurn(core: CoreClient, target: Session, onReturn?: (id: string, text: string) => void) {
  // shortcut: a stop pressed inside the terminal pane never comes through here, so the list still goes in after it; upgrade when the core reports an interrupted turn.
  const undo = recordStop(target); // before the Esc: the turn's end must find the list already held
  const cancelCore = (send: string) => core.request({ op: 'cancel_send', id: target.id, send });
  // Ticket 1056: a sent row the core still holds is taken back before the Esc, so it never goes in after the Stop.
  for (const r of queueOf(target.id)?.rows ?? [])
    if (r.sent && logRow(target, r.sent.send)?.status === 'queued') void cancelCore(r.sent.send).then(() => unsend(target.id, r.id), () => {});
  // UX-MID-01 §4.6: cancel any ACP stopping/stop_slow core rows (plus any freshly submitted steer row before its
  // snapshot arrived) ahead of Esc on the wire, without blocking Esc on a hung cancel reply.
  const waits = target.send_waits ?? {};
  const { own } = cardHeldRows((target as Session & { send_log?: Parameters<typeof cardHeldRows>[0] }).send_log);
  const stopping: PendingSteer[] = own
    .filter((r) => waits[r.id] === 'stopping' || waits[r.id] === 'stop_slow')
    .map((r) => ({ id: r.id, content: r.content }));
  const seenIds = new Set(stopping.map((r) => r.id));
  for (const r of pendingSteers.get(target.id) ?? []) {
    const status = logRow(target, r.id)?.status;
    if (!seenIds.has(r.id) && (!status || status === 'queued' || status === 'attempting')) {
      stopping.push(r);
      seenIds.add(r.id);
    }
  }
  pendingSteers.delete(target.id);
  if (stopping.length) {
    // Dispatch every cancel_send in parallel synchronously before sendKeys(['esc']) so wire order cancels rows before
    // Esc while a stalled cancel_send reply cannot block Stop; restore canceled rows in chronological order.
    const cancels = stopping.map((r) => cancelCore(r.id).then(() => r, () => null));
    void Promise.all(cancels).then((results) => {
      const canceled = results.filter((r): r is PendingSteer => r !== null);
      for (const r of [...canceled].reverse()) {
        if (onReturn) onReturn(target.id, r.content);
        else {
          const kept = getDraft(target.id);
          setDraft(target.id, kept ? `${r.content}\n${kept}` : r.content);
        }
      }
    });
  }
  markStopped(target.id); // N27
  return core.sendKeys(target.id, ['esc'], target.pending.map((d) => d.id)).catch((e) => {
    // ticket 115: what this window has drawn
    undo();
    throw e;
  });
}
