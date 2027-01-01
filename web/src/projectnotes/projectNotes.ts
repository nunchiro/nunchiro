// Project notes (crates/nunchiro-core/src/project_notes.rs; approved lead-structure mockup, frame F5): three Markdown files
// in the project's .nunchiro/notes/. The window reads them for the tree row and the tab, both from one store.
import { useEffect, useSyncExternalStore } from 'react';
import type { T } from '../i18n';
import type { Command } from '../keys';
import { askCore } from '../lead/lead';
import { notePlain } from '../errors';

export type NotesView = {
  place: string;
  started: string;
  updated: number;
  // `state`: against the core's own record, `core` (its line, `source` from the record), `changed` (a recorded line
  // edited in the file), `removed` (a recorded line gone from the file) or `file` (written in the file, not through
  // Nunchiro; never shown as the user's).
  // `quote`: the user's own words a decision rests on; `text` is the coordinator's summary of them.
  decisions: { date: string; text: string; source: string; quote?: string; state: LineState }[];
  roadmap: { n: string; title: string; status: string; state: 'done' | 'run' | 'idle' }[];
  progress: { at: string; text: string; who: string; state: LineState }[];
  has_road?: boolean;
};
export type LineState = 'core' | 'changed' | 'removed' | 'file';
export const NOTES_DIR = '.nunchiro/notes';

let notes: Record<string, NotesView> = {};
let off: string[] = []; // the places whose notes the user undid
let shownFor: string | null = null; // the project whose notes the tab shows
const subs = new Set<() => void>();
const ping = () => subs.forEach((f) => f());
const sub = (f: () => void) => (subs.add(f), () => void subs.delete(f));

/** Reads the notes of `projects` (those that have notes come back). */
export async function readNotes(projects: string[]) {
  if (!projects.length) return;
  const got = await askCore<{ notes: NotesView[]; off?: string[] }>({ op: 'notes_read', projects });
  const next: Record<string, NotesView> = {};
  for (const n of got.notes) next[n.place] = n;
  notes = next;
  const nextOff = got.off ?? [];
  if (nextOff.join('\n') !== off.join('\n')) off = nextOff; // same list, same array: the commands are not rebuilt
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
export const useNotesOff = () => useSyncExternalStore(sub, () => off);
/** The shell's link to the notes: it hands them the owner cards (design first's card shows in the coordinator's chat)
 *  and gets back the places whose notes are off (the place menu's Turn on follows them). */
export function useNotesBridge(ownerList: import('../types').Decision[]) {
  useEffect(() => setOwnerItems(ownerList), [ownerList]);
  return useNotesOff();
}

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

/** The window's notes requests, for a place: the start line's Undo, the place menu's Turn on, and design first's
 *  Approve and Just do it. */
export const notesAct = (what: 'undo' | 'on' | 'approve' | 'just-do-it', project: string) =>
  askCore({ op: 'notes', what, project }).then((r) => (void readNotes([...new Set([...Object.keys(notes), ...off, project])]).catch(() => {}), r));

/** The place menu's "Project notes are off for this place · Turn on", only while the shown project's notes are off. */
export function notesCommands(shown: string | undefined, t: T, note: (text: string) => void): Command[] {
  if (!shown || !off.includes(shown)) return [];
  return [{ id: 'notes.on', title: t('pnotes.turnOn'), run: (arg) => void notesAct('on', arg ?? shown).catch((e: unknown) => note(notePlain(t, e))) }];
}

// The owner's cards as the window has them (App publishes them), for a card shown in a session's chat.
let owner: import('../types').Decision[] = [];
const ownerSubs = new Set<() => void>();
export const setOwnerItems = (list: import('../types').Decision[]) => ((owner = list), ownerSubs.forEach((f) => f()));
export const useOwnerItems = () => useSyncExternalStore((f) => (ownerSubs.add(f), () => void ownerSubs.delete(f)), () => owner);
