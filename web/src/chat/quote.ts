// Quote to chat: the Diff and the file viewer put a line or a line range into the active session's composer as a
// removable chip (nothing is sent). App names the window's state once (useQuoteHost); each view asks for the quote
// action of the session whose files it shows.
import { useEffect, useMemo, useSyncExternalStore, type RefObject } from 'react';
import type { Session } from '../types';
import { hasTranscript } from './ChatView';
import type { FoundNote } from '../diff/notes';
import { addRef } from './contextRefs';
import { agentName } from './conversation';
import { quoteTarget } from './quoteTarget';

/** Fired after a quote: Quick Look closes so the composer it covers can be seen. */
export const QUOTED_EVENT = 'nunchiro:quoted';

interface Window_ {
  sessions: Session[];
  current: Session | null;
  connected: boolean;
  termComposer: Record<string, boolean>;
}
interface Host extends Window_ {
  show: (id: string, focus?: boolean) => void;
}

let host: Host | null = null;
const subs = new Set<() => void>();
const subscribe = (f: () => void) => (subs.add(f), () => void subs.delete(f));

const target = (h: Window_, root: string) => (h.connected ? quoteTarget(h.sessions, h.current, root, (s) => hasTranscript(s) || !!h.termComposer[s.id]) : null);

export function useQuoteHost({ open, composer, setComposerHidden, ...window_ }: Window_ & { open: (id: string) => void; composer: RefObject<HTMLTextAreaElement | null>; setComposerHidden: (hidden: boolean) => void }) {
  useEffect(() => {
    host = {
      ...window_,
      show: (id, focus = true) => {
        if (focus && id !== window_.current?.id) open(id);
        setComposerHidden(false);
        if (!focus) return;
        // After the tab and its draft are on screen.
        setTimeout(() => composer.current?.focus(), 0);
      },
    };
    subs.forEach((f) => f());
  }, [window_.sessions, window_.current, window_.connected, window_.termComposer, open, composer, setComposerHidden]);
  // A window that is gone takes no quote.
  useEffect(
    () => () => {
      host = null;
      subs.forEach((f) => f());
    },
    [],
  );
}

/** Quotes lines `from` to `to` of `path` in `root`; undefined while no session can take it. */
export function useQuote(root: string, path: string): ((from: number, to: number) => void) | undefined {
  const id = useSyncExternalStore(subscribe, () => (host ? target(host, root) : null));
  return useMemo(() => {
    if (!id) return undefined;
    return (from: number, to: number) => {
      addRef(id, { kind: 'file', path, lines: [from, to] });
      host?.show(id);
      window.dispatchEvent(new Event(QUOTED_EVENT));
    };
  }, [id, path]);
}

/** Puts notes of `root`'s Diff into its own composer; undefined while that one takes no words. It comes forward with
 *  `focus`: not when the user went on to type in another place while the files were read. */
export function useAddNotes(root: string): ((notes: FoundNote[], focus: boolean) => void) | undefined {
  const id = useSyncExternalStore(subscribe, () => (host ? target({ ...host, current: null }, root) : null));
  if (!id) return undefined;
  return (notes, focus) => {
    if (notes.length) addRef(id, { kind: 'notes', notes });
    host?.show(id, focus);
    if (focus) window.dispatchEvent(new Event(QUOTED_EVENT));
  };
}

/** Quotes words of `session`'s agent into that session's composer; undefined while the core is away. */
export function useQuoteWords(session: Session): ((text: string) => void) | undefined {
  const on = useSyncExternalStore(subscribe, () => !!host?.connected);
  return useMemo(() => {
    if (!on) return undefined;
    return (text: string) => {
      addRef(session.id, { kind: 'quote', who: agentName(session.kind, session.acp_agent), text });
      host?.show(session.id);
    };
  }, [on, session.id, session.kind, session.acp_agent]);
}
