// Project notes (crates/nunchiro-core/src/project_notes.rs; approved lead-structure mockup, frame F5): three Markdown files
// in the project's .nunchiro/notes/. The window reads them for the tree row and the tab, both from one store.
import { useEffect, useSyncExternalStore } from 'react';
import { askCore } from '../lead/lead';

export type NotesView = {
  place: string;
  started: string;
  updated: number;
  decisions: { date: string; text: string; source: string }[];
  roadmap: { n: string; title: string; status: string; state: 'done' | 'run' | 'idle' }[];
  progress: { at: string; text: string; who: string }[];
};
export const NOTES_DIR = '.nunchiro/notes';

let notes: Record<string, NotesView> = {};
let shownFor: string | null = null; // the project whose notes the tab shows
const subs = new Set<() => void>();
const ping = () => subs.forEach((f) => f());
const sub = (f: () => void) => (subs.add(f), () => void subs.delete(f));

/** Reads the notes of `projects` (those that have notes come back). */
export async function readNotes(projects: string[]) {
  if (!projects.length) return;
  const got = await askCore<{ notes: NotesView[] }>({ op: 'notes_read', projects });
  const next: Record<string, NotesView> = {};
  for (const n of got.notes) next[n.place] = n;
  notes = next;
  ping();
}
/** The notes by project, read again every 15 s and on a room change (the core's handovers write them). */
export function useProjectNotes(projects: string[]) {
  const key = projects.join('\n');
  useEffect(() => {
    const read = () => void readNotes(projects).catch(() => {});
    read();
    const timer = setInterval(read, 15_000);
    return () => clearInterval(timer);
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  return useSyncExternalStore(sub, () => notes);
}
export const useNotesNow = () => useSyncExternalStore(sub, () => notes);

/** The centre tab's id (as the Schedules tab: in no project's tab list). */
export const NOTES_TAB = 'notes:';
const tabAsks = new Set<() => void>();
export const onShowNotesTab = (f: () => void) => (tabAsks.add(f), () => void tabAsks.delete(f));
export function openNotes(project: string) {
  shownFor = project;
  ping();
  tabAsks.forEach((f) => f());
}
export const closeNotes = () => ((shownFor = null), ping());
export const useNotesShown = () => useSyncExternalStore(sub, () => shownFor);

/** The window's notes requests: the start line's Undo; design first's Approve and Just do it (from the coordinator). */
export const notesAct = (what: 'undo' | 'approve' | 'just-do-it', project: string, session?: string) =>
  askCore({ op: 'notes', what, project, ...(session ? { session } : {}) }).then((r) => (void readNotes(Object.keys(notes).concat(project)).catch(() => {}), r));

// The owner's cards as the window has them (App publishes them), for a card shown in a session's chat.
let owner: import('../types').Decision[] = [];
const ownerSubs = new Set<() => void>();
export const setOwnerItems = (list: import('../types').Decision[]) => ((owner = list), ownerSubs.forEach((f) => f()));
export const useOwnerItems = () => useSyncExternalStore((f) => (ownerSubs.add(f), () => void ownerSubs.delete(f)), () => owner);
