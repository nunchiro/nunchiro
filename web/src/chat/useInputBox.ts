// Chat: which sessions have an input box on the screen, and text put into that box (split out of App.tsx, needs 183).
import { useCallback, type RefObject } from 'react';
import { count } from '../layout/store';
import { kindOf, leaves, pinOf, type Layout } from '../layout/model';
import { isViewTab } from '../schedule/schedules';
import { sessionName } from '../Sidebar';
import { agentState, type Session } from '../types';
import { hasTranscript } from './ChatView';

type Deps = {
  sessions: Session[];
  current: Session | null;
  active: string | null;
  layout: Layout;
  composerHidden: boolean;
  setComposerHidden: (hidden: boolean) => void;
  termComposer: Record<string, boolean>;
  olderRemote: ReadonlySet<string>;
  composer: RefObject<HTMLTextAreaElement | null>;
};

export function useInputBox({ sessions, current, active, layout, composerHidden, setComposerHidden, termComposer, olderRemote, composer }: Deps) {
  // A pin names a session by id or by its shown name; it may be one that is not running yet.
  const pinned = useCallback((pin: string) => sessions.find((s) => s.id === pin || sessionName(s) === pin) ?? null, [sessions]);
  // As ComposerWidget: a pinned composer is its own session's only, and in the one that follows the open chat a running terminal
  // and a chat of an older remote have no input box until the user asks for one.
  const boxless = useCallback(
    (s: Session) => {
      const pins = composerHidden ? [] : leaves(layout.root).flatMap((z) => z.widgets.filter((w) => kindOf(w) === 'composer').map(pinOf));
      const follows = (hasTranscript(s) && !olderRemote.has(s.id)) || agentState(s) !== 'running' || termComposer[s.id];
      return !pins.some((pin) => (pin ? pinned(pin)?.id === s.id : follows));
    },
    [composerHidden, layout, olderRemote, termComposer, pinned],
  );
  const front = current && !composerHidden && !isViewTab(active) && count(layout, 'composer') > 0 && ((hasTranscript(current) && !olderRemote.has(current.id)) || agentState(current) !== 'running' || termComposer[current.id]) ? current.id : null; // as ComposerWidget: an older remote has no composer, so Decisions keeps its requests
  const pastePath = useCallback((p: string) => {
    setComposerHidden(false);
    setTimeout(() => {
      const el = composer.current;
      if (!el) return;
      el.focus();
      el.setRangeText(p, el.selectionStart, el.selectionEnd, 'end');
    }, 0);
  }, []);
  return { pinned, boxless, front, pastePath };
}
