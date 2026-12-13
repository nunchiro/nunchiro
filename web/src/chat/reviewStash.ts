// Composer review stash & typing-deferral state for the Needs you tray:
// opening an ask from the tray saves the active composer's session, draft text, bash mode,
// cursor/selection offsets, and scroll offset; closing the review restores all of them cleanly.
import { useSyncExternalStore } from 'react';
import { setDraft } from '../composer-drafts';

export interface ReviewStashEntry {
  sessionId: string;
  text: string;
  bash: boolean;
  selectionStart: number;
  selectionEnd: number;
  selectionDirection: 'forward' | 'backward' | 'none';
  scrollTop: number;
}

export interface SelectionRange {
  start: number;
  end: number;
  direction: 'forward' | 'backward' | 'none';
  scrollTop: number;
}

interface State {
  stash: ReviewStashEntry | null;
  /** Pending restoration applied once the target session's composer mounts/switches in. */
  pendingRestore: ReviewStashEntry | null;
  /** Session whose docked ask card the user explicitly opened from the tray (overrides typing deferral). */
  revealedFor: string | null;
}

let state: State = { stash: null, pendingRestore: null, revealedFor: null };
const selections = new Map<string, SelectionRange>();
const subs = new Set<() => void>();
const emit = () => subs.forEach((fn) => fn());
const subscribe = (fn: () => void) => {
  subs.add(fn);
  return () => void subs.delete(fn);
};

export const useReviewStash = (): ReviewStashEntry | null =>
  useSyncExternalStore(subscribe, () => state.stash);

export const useDockRevealedFor = (): string | null =>
  useSyncExternalStore(subscribe, () => state.revealedFor);

export const getReviewStash = (): ReviewStashEntry | null => state.stash;

export function saveSelection(sessionId: string, el: HTMLTextAreaElement) {
  selections.set(sessionId, {
    start: el.selectionStart ?? el.value.length,
    end: el.selectionEnd ?? el.value.length,
    direction: (el.selectionDirection as SelectionRange['direction']) || 'none',
    scrollTop: el.scrollTop,
  });
}

export function getSavedSelection(sessionId: string): SelectionRange | undefined {
  return selections.get(sessionId);
}

/** Captures the active composer's draft and selection before opening a tray item for review.
 *  If a stash is already held (jumping from one review to another), the original draft stays preserved. */
export function captureReviewStash(el: HTMLTextAreaElement | null, sessionId: string | null): ReviewStashEntry | null {
  if (state.stash) return state.stash;
  if (!el || !sessionId) return null;
  const bash = !!el.closest('.cbox')?.hasAttribute('data-shell');
  const text = el.value;
  if (!text && !bash) return null;
  const entry: ReviewStashEntry = {
    sessionId,
    text,
    bash,
    selectionStart: el.selectionStart ?? text.length,
    selectionEnd: el.selectionEnd ?? text.length,
    selectionDirection: (el.selectionDirection as ReviewStashEntry['selectionDirection']) || 'none',
    scrollTop: el.scrollTop,
  };
  saveSelection(sessionId, el);
  setDraft(sessionId, (bash ? '!' : '') + text);
  state = { ...state, stash: entry, pendingRestore: null };
  emit();
  return entry;
}

/** Marks a session's docked card as explicitly opened from the tray (bypassing typing deferral). */
export function revealDockFor(sessionId: string | null) {
  if (state.revealedFor === sessionId) return;
  state = { ...state, revealedFor: sessionId };
  emit();
}

export function clearDockReveal() {
  if (state.revealedFor === null) return;
  state = { ...state, revealedFor: null };
  emit();
}

export function clearReviewStash() {
  if (!state.stash && !state.pendingRestore) return;
  state = { ...state, stash: null, pendingRestore: null };
  emit();
}

/** Applies a stashed draft + selection + focus directly onto a live textarea. */
export function applyRestoreToBox(el: HTMLTextAreaElement, entry: ReviewStashEntry, grow?: (el: HTMLTextAreaElement, user?: boolean, shell?: boolean) => void) {
  const cbox = el.closest('.cbox');
  if (cbox) {
    if (entry.bash) cbox.setAttribute('data-shell', '');
    else cbox.removeAttribute('data-shell');
  }
  el.value = entry.text;
  el.dataset.draftFor = entry.sessionId;
  setDraft(entry.sessionId, (entry.bash ? '!' : '') + entry.text);
  grow?.(el);
  el.focus();
  try {
    el.setSelectionRange(entry.selectionStart, entry.selectionEnd, entry.selectionDirection);
  } catch {
    // Ignore selection errors on detached/disabled inputs.
  }
  el.scrollTop = entry.scrollTop;
}

/** Consumes any pending restore that matches `sessionId`. */
export function takePendingRestore(sessionId: string): ReviewStashEntry | null {
  if (!state.pendingRestore || state.pendingRestore.sessionId !== sessionId) return null;
  const entry = state.pendingRestore;
  state = { ...state, pendingRestore: null };
  emit();
  return entry;
}

/** Ends the current review and restores the stashed session, draft text, cursor selection, and focus. */
export function restoreReviewStash(
  composerEl: HTMLTextAreaElement | null,
  currentSessionId: string | null,
  openSession: (id: string) => void,
  grow?: (el: HTMLTextAreaElement, user?: boolean, shell?: boolean) => void,
): boolean {
  const entry = state.stash;
  if (!entry) {
    clearDockReveal();
    return false;
  }
  if (currentSessionId === entry.sessionId && composerEl) {
    state = { stash: null, pendingRestore: null, revealedFor: null };
    emit();
    applyRestoreToBox(composerEl, entry, grow);
    requestAnimationFrame(() => {
      if (composerEl.isConnected && composerEl.dataset.draftFor === entry.sessionId) {
        applyRestoreToBox(composerEl, entry, grow);
      }
    });
    return true;
  }
  state = { stash: null, pendingRestore: entry, revealedFor: null };
  emit();
  openSession(entry.sessionId);
  return true;
}

/** Handles opening a tray item for review (stashing active draft + selection, opening the target thread, and
 *  revealing its docked card) so App.tsx stays composition-only. */
export function openTrayReview(
  d: { session_id?: string },
  composerEl: HTMLTextAreaElement | null,
  currentSessionId: string | null,
  onAction: (d: never) => void,
  focusDocked: () => void,
) {
  captureReviewStash(composerEl, currentSessionId);
  if (d.session_id) revealDockFor(d.session_id);
  onAction(d as never);
  if (d.session_id && d.session_id === currentSessionId) requestAnimationFrame(focusDocked);
}
