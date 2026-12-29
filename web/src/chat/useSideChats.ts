// Chat: the pending handoff and side chats (split out of App.tsx, needs 183).
import { errorNote, heldNote, notePlain, startOp, type Note } from '../errors';
import { agentName } from './conversation';
import { useCallback, useEffect, useRef, useState } from 'react';
import { CoreClient } from '../api';
import { on as onMachine } from '../files/api';
import { sideChatArgs, sideChatShown, readSideChats, rememberSideChats, SIDE_CHAT_KEY } from './SideChat';
import { add as addSplit, bindSideSplit, SIDE_START, remove as removeSplit, splitsOf } from '../split/store';
import type { Session } from '../types';
import type { Pending as Handoff, Preview } from './HandoffChip';
import type { T } from '../i18n';

export type PendingHandoff = Handoff & { fork?: { id: string; through?: string } };
/** The session whose message box holds it: a fork's and a side chat's own, else the one that hands off. */
const boxOf = (h: PendingHandoff) => h.fork?.id ?? h.from;
export const handoffOf = (all: PendingHandoff[], id: string | undefined) => all.find((h) => boxOf(h) === id) ?? null;

type Deps = { core: CoreClient; sessions: Session[]; t: T; setPaneNote: (note: Note) => void };

/** v2-3b: the pending handoff and the window's side chats (kept in storage), and opening a side chat from a session. */
export function useSideChats({ core, sessions, t, setPaneNote }: Deps) {
  // v2-3b: the pending handoffs; nothing is sent until the composer's Enter. One at most goes to another agent (picker, palette
  // or chain link). The context of a side chat or a fork belongs to that session alone, so each keeps its own.
  const [handoffs, setHandoffs] = useState<PendingHandoff[]>([]);
  const putHandoff = useCallback((h: PendingHandoff) => setHandoffs((all) => [...all.filter((x) => boxOf(x) !== boxOf(h) && !!(x.fork || h.fork)), h]), []);
  /** Changes the handoff in the box of session `id`; null drops it. */
  const patchHandoff = useCallback((id: string, to: (h: PendingHandoff) => PendingHandoff | null) => setHandoffs((all) => all.flatMap((h) => (boxOf(h) === id ? (to(h) ?? []) : h))), []);
  const [sideChats, setSideChats] = useState<string[]>(readSideChats);
  useEffect(() => {
    const changed = (e: StorageEvent) => {
      if (e.key === SIDE_CHAT_KEY || e.key === null) setSideChats(readSideChats());
    };
    window.addEventListener('storage', changed);
    return () => window.removeEventListener('storage', changed);
  }, []);
  useEffect(() => {
    const marked = sessions.filter((s) => s.side_chat).map((s) => s.id);
    if (marked.some((id) => !sideChats.includes(id))) setSideChats((ids) => rememberSideChats([...ids, ...marked]));
  }, [sessions, sideChats]);
  const sideOpening = useRef(false);
  /** `anyway`: a low-memory hold's Start anyway, the same side chat past the hold. */
  const openSideChat = async (source: Session, anyway = false) => {
    if (!sideChatShown(source) || sideOpening.current) return;
    sideOpening.current = true;
    let slot: string | null = null;
    try {
      const preview = (await core.handoffPreview(source.id, { last_five: true })) as Preview;
      slot = addSplit(source.id, 'right', SIDE_START);
      const args = sideChatArgs(source, slot);
      const startReq = startOp({ op: 'start', session: { kind: source.kind, project: source.cwd, args, label: 'Side chat', resume: null, ...(source.account ? { account: source.account } : {}) } }, anyway);
      const reply = (await core.request(onMachine(source.machine, startReq))) as { session: Session };
      const id = reply.session.id;
      if (!bindSideSplit(source.id, slot, id)) {
        await core.request({ op: 'close', id });
        return;
      }
      setSideChats((ids) => rememberSideChats([...ids, id]));
      putHandoff({ from: source.id, fromKind: source.kind, to: source.kind, ...(source.acp_agent ? { acp: source.acp_agent } : {}), preview, text: preview.text, error: null, fork: { id } });
    } catch (e) {
      if (slot && splitsOf(source.id).some((s) => s.id === slot && s.what === SIDE_START)) removeSplit(source.id, slot);
      setPaneNote(heldNote(t, e, agentName(source.kind, source.acp_agent), () => void openSideChat(source, true)) ?? errorNote(t('chat.side.error', { error: notePlain(t, e) }), e));
    } finally {
      sideOpening.current = false;
    }
  };
  return { handoffs, putHandoff, patchHandoff, sideChats, setSideChats, openSideChat };
}
