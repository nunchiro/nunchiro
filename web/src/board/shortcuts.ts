// M2 BRD-3: macOS-native board card shortcuts (⌘[ left, ⌘] right, ⌘↩ done, ⇧⌘R inline rename).
// Imported at module load by cardMenu.ts so its window capture listener sits ahead of useGlobalKeys, preventing
// ⌘[ (decision.back) and ⌘↩ (composer.backgroundSend) from firing behind an active board card shortcut.
import { composing } from '../keys';

export type BoardShortcut = { kind: 'move'; dx: -1 | 1 } | { kind: 'done' } | { kind: 'rename' };
type Handler = (shortcut: BoardShortcut, e: KeyboardEvent) => boolean;

const handlers = new Set<Handler>();

/** True when the event target or active element is a text input, textarea, select or contenteditable host. */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.closest('.tdrawer-term')) return false; // a terminal to read only: its textarea takes no words
  return !!target.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"])') || target.isContentEditable;
}

/** Matches physical key codes so shortcuts keep working under Korean / non-Latin input sources. */
export function matchBoardShortcut(e: Pick<KeyboardEvent, 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): BoardShortcut | null {
  if (!e.metaKey || e.ctrlKey || e.altKey) return null;
  if (!e.shiftKey && e.code === 'BracketLeft') return { kind: 'move', dx: -1 };
  if (!e.shiftKey && e.code === 'BracketRight') return { kind: 'move', dx: 1 };
  if (!e.shiftKey && (e.code === 'Enter' || e.code === 'NumpadEnter')) return { kind: 'done' };
  if (e.shiftKey && e.code === 'KeyR') return { kind: 'rename' };
  return null;
}

function dispatchBoardKey(e: KeyboardEvent) {
  if (!handlers.size || composing(e)) return;
  const shortcut = matchBoardShortcut(e);
  if (!shortcut) return;
  if (isTypingTarget(e.target) || isTypingTarget(document.activeElement)) return;
  for (const run of handlers) {
    if (run(shortcut, e)) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
  }
}

if (typeof window !== 'undefined') window.addEventListener('keydown', dispatchBoardKey, true);

/** Registers an active Board instance's shortcut handler; returns its cleanup function. */
export function registerBoardShortcuts(handler: Handler) {
  handlers.add(handler);
  return () => void handlers.delete(handler);
}
