// Notes on lines of the Diff: kept per session until the message with them was sent, and how each finds its line again.
import { useSyncExternalStore } from 'react';
import type { T } from '../i18n';
import type { DiffLine } from './patch';

/** An open field keeps its words and closes: before another opens, before the bar takes the notes, and, with a session, before
 *  the notes of that one move. */
export const KEEP = 'nunchiro:notes.keep';
export const closeFields = (sid?: string) => window.dispatchEvent(new CustomEvent(KEEP, { detail: sid }));

/** A note and its line as it was: `near` is a hash of the line with its two neighbours, `nth` its place among the `of` lines
 *  with the same hash. `branch`: written in the Branch scope, whose patches differ. */
export type Note = { id: string; path: string; side: 'old' | 'new'; branch: boolean; n: number; text: string; near: string; nth: number; of: number; words: string };
/** A note with its line of now; null when the line has changed. */
export type FoundNote = { note: Note; at: DiffLine | null };

const short = (s: string) => {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 0x01000193);
  return (h >>> 0).toString(36);
};
/** The line's number on that side; null when it has none there. */
export const lineNo = (l: DiffLine, side: Note['side']) => (l.kind !== 'context' && l.kind !== (side === 'old' ? 'del' : 'add') ? null : side === 'old' ? l.oldNumber : l.newNumber);
const sideOf = (lines: DiffLine[], side: Note['side']) => lines.filter((l) => lineNo(l, side) !== null);
const near = (lines: DiffLine[], i: number) => short([lines[i - 1]?.text, lines[i].text, lines[i + 1]?.text].join('\n'));

export function noteAt(lines: DiffLine[], l: DiffLine, path: string, branch: boolean): Note {
  const side = l.kind === 'del' ? 'old' : 'new';
  const n = lineNo(l, side)!;
  const own = sideOf(lines, side);
  const i = own.findIndex((x) => lineNo(x, side) === n);
  const same = own.flatMap((_, j) => (near(own, j) === near(own, i) ? [j] : []));
  // The text is only for reading: a long line is cut, its hash is of all of it.
  return { id: crypto.randomUUID(), path, side, branch, n, text: l.text.replace(/^([^]{500})[^]+$/u, '$1…'), near: near(own, i), nth: same.indexOf(i), of: same.length, words: '' };
}

/** The note's line in a newer patch: the only one with its words and its neighbours. Null when that is not sure, or the agent
 *  would get a wrong line without a word. */
export function findNote(note: Note, lines: DiffLine[]): DiffLine | null {
  const own = sideOf(lines, note.side);
  const same = own.filter((_, i) => near(own, i) === note.near);
  const l = same.length === note.of ? same[note.nth] : null;
  // One of several equal places is sure only where it was.
  return l && (note.of === 1 || lineNo(l, note.side) === note.n) ? l : null;
}
/** The words that name a line's side after its number: a removed and an added line can have the same one. */
export const sideWord = (t: T, side: Note['side']) => (side === 'old' ? ` · ${t('mw.diff.removed')}` : '');

const KEY = 'nunchiro.diff.notes.v1';
const NONE: Note[] = [];
type All = Record<string, Note[]>;
const subs = new Set<() => void>();
const subscribe = (f: () => void) => (subs.add(f), () => void subs.delete(f));
const read = (): All => {
  try {
    const got = JSON.parse(localStorage.getItem(KEY) ?? '{}') as All;
    return Object.fromEntries(Object.entries(got).filter(([, l]) => Array.isArray(l) && l.every((n) => [n?.id, n?.path, n?.text, n?.words].every((v) => typeof v === 'string'))));
  } catch {
    return {}; // no storage, or not ours
  }
};
let all = read();
export let unsaved: unknown = null; // why the storage took no write: only this window's memory has the notes then
if (typeof window !== 'undefined')
  window.addEventListener('storage', (e) => {
    if (e.key === KEY || e.key === null) (all = read()), subs.forEach((f) => f());
  });

export const notesOf = (sid: string) => all[sid] ?? NONE;
export const useNotes = (sid: string | null) => useSyncExternalStore(subscribe, () => (sid ? notesOf(sid) : NONE));

export function changeNotes(sid: string, change: (now: Note[]) => Note[]) {
  const { [sid]: now = NONE, ...rest } = unsaved ? all : read(); // storage first: another window may have written
  const next = change(now);
  all = Object.fromEntries([...Object.entries(rest), ...(next.length ? [[sid, next] as const] : [])]);
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
    unsaved = null;
  } catch (e) {
    unsaved = e;
  }
  subs.forEach((f) => f());
}
/** Adds the notes, or gives those already there their new words. */
export const keepNotes = (sid: string, list: Note[]) =>
  changeNotes(sid, (now) => [...now.map((n) => list.find((x) => x.id === n.id) ?? n), ...list.filter((x) => !now.some((n) => n.id === x.id))]);
/** The words of a field that opened with `from`. Another window wrote others since: both stay, the user decides. */
export const keepWords = (sid: string, note: Note, from: string) =>
  changeNotes(sid, (now) => {
    const old = now.find((n) => n.id === note.id);
    if (!old || (old.words !== from && old.words !== note.words)) return [...now, old ? { ...note, id: crypto.randomUUID() } : note];
    return now.map((n) => (n === old ? note : n));
  });
/** The notes of a chip, which may be older: those already there keep their words. */
export const returnNotes = (sid: string, list: Note[]) => changeNotes(sid, (now) => [...now, ...list.filter((x) => !now.some((n) => n.id === x.id))]);
/** Their message was sent; words changed since then (another window) stay. */
export const sentNotes = (sid: string, list: Note[]) => changeNotes(sid, (now) => now.filter((n) => !list.some((x) => x.id === n.id && x.words === n.words)));
export function moveNotes(from: string, to: string) {
  if (from === to) return;
  closeFields(from);
  const list = notesOf(from);
  if (!list.length) return;
  changeNotes(from, () => NONE);
  keepNotes(to, list);
}
