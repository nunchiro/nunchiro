import type { AskView, BoardDecision, Decision, Session } from '../types';
import { boardId } from '../queue/board';

export type PeerList = {
  machine: string;
  offline: boolean;
  lists: { asks: AskView[]; owner_decisions: Decision[]; board_decisions: BoardDecision[] };
};

/** The owner and the item together identify a display-only row. Session prompts keep their original routing ids. */
export const peerKey = (machine: string, item: string) => JSON.stringify([machine, item]);

/** Display-only items have no action payload, even if a peer sent one. */
export function peerItems(peers: PeerList[], sessions: Session[]): Decision[] {
  const items = new Map<string, Decision>();
  for (const { machine, offline, lists } of peers) {
    const add = (item: string, text: string, scope = '', observed_at = 0) => {
      const id = peerKey(machine, item);
      if (items.has(id)) return;
      items.set(id, { id, peer: { machine, offline }, session_id: '', kind: 'owner', text, scope, observed_at, actionable: false, choices: [] });
    };
    const pending = new Set(sessions.filter(s => s.machine === machine).flatMap(s => s.pending.map(d => d.id)));
    for (const ask of lists.asks) {
      // A peer frame can arrive before the session rows. Only the row stream carries the full card and its answer path.
      if (ask.shape === 'receipt' || pending.has(ask.id) || ['permission', 'question', 'dialog'].includes(ask.kind)) continue;
      add(ask.id, [ask.title, ask.says].filter(Boolean).join(' '), ask.who.place ?? '');
    }
    for (const d of lists.owner_decisions) {
      if (!pending.has(d.id) && !lists.asks.some(a => a.id === d.id)) add(d.id, d.text, (d.owner as { place?: string })?.place ?? '', d.observed_at);
    }
    for (const b of lists.board_decisions) {
      // List filters ItemAsk from legacy owner_decisions. Match the exact projected task identity, never bare titles.
      if (b.source === 'item' && lists.asks.some(a => a.kind === 'item_ask' && a.who.place === b.project && a.title === `Task ${b.id} (${b.title}) asks you:`)) continue;
      add(boardId(b), b.question, b.project ?? '', b.updated_at);
    }
  }
  return [...items.values()];
}
