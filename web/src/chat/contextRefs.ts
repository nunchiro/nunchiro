// Removable context chips (design "Variant D"): files (whole, or lines of one), open desktop apps/windows, and sessions
// attached to one session's next message. The send appends them as text the agent reads (`@path`, `@path:42-61`,
// `app "<name>" (open on this Mac)`, `app "<name>", window "<title>" (open on this Mac)`,
// `#name (Nunchiro session <id>)`), and a quoted part of an answer as `> ` lines under who wrote it, so nothing new
// crosses the wire.
// Window memory only: a reload drops the chips, as it drops image chips.
import { useMemo, useSyncExternalStore } from 'react';
import { notesOf, returnNotes, sentNotes, useNotes, type FoundNote, type Note } from '../diff/notes';

export type Ref =
  | { kind: 'file'; path: string; lines?: [number, number] }
  | { kind: 'session'; id: string; name: string }
  | { kind: 'quote'; who: string; text: string }
  | { kind: 'notes'; notes: FoundNote[] }
  | { kind: 'app'; bundleId: string; name: string; windowId?: number; windowTitle?: string; iconDataUrl?: string };

/** `:42` or `:42-61` after a quoted file; empty for a whole file, app, or session. */
export const refLines = (r: Ref) => (r.kind !== 'file' || !r.lines ? '' : r.lines[0] === r.lines[1] ? `:${r.lines[0]}` : `:${r.lines[0]}-${r.lines[1]}`);
export const refKey = (r: Ref) =>
  r.kind === 'notes'
    ? 'notes' // one chip for all of them
    : r.kind === 'file'
    ? `file:${r.path}${refLines(r)}`
    : r.kind === 'session'
      ? `session:${r.id}`
      : r.kind === 'quote'
      ? `quote:${r.text}`
      : r.windowId !== undefined
        ? `app:${r.bundleId}:${r.windowId}`
        : `app:${r.bundleId}`;
export const refName = (r: Ref) =>
  r.kind === 'notes' ? [...new Set(r.notes.map((x) => x.note.path.split('/').pop()))].join(', ') : r.kind === 'file' ? (r.path.split('/').pop() || r.path) + refLines(r) : r.kind === 'session' ? r.name : r.kind === 'quote' ? `“${r.text.replace(/\s+/g, ' ').slice(0, 80)}”` : r.windowTitle ? `${r.name} — ${r.windowTitle}` : r.name;

/** At most this many chips on one session's next message: past it, a pick adds nothing. */
export const MAX_REFS = 20;

const refs = new Map<string, Ref[]>();
const subs = new Set<() => void>();
const NONE: Ref[] = [];
const emit = () => subs.forEach((f) => f());
const subscribe = (f: () => void) => (subs.add(f), () => void subs.delete(f));

export const refsOf = (sid: string) => refs.get(sid) ?? NONE;

/** Adds a chip once; the same file or session twice stays one chip, and a full list takes no more. */
export function addRef(sid: string, r: Ref) {
  const now = refsOf(sid);
  if (r.kind === 'notes') {
    returnNotes(sid, r.notes.map((x) => x.note)); // without room for a chip they stay in the Diff
    const had = now.flatMap((x) => (x.kind === 'notes' ? x.notes.filter((o) => !r.notes.some((n) => n.note.id === o.note.id)) : []));
    if (now.some((x) => x.kind === 'notes')) return refs.set(sid, now.map((x) => (x.kind === 'notes' ? { ...r, notes: [...had, ...r.notes] } : x))), emit();
  }
  if (now.length >= MAX_REFS || now.some((x) => refKey(x) === refKey(r))) return;
  refs.set(sid, [...now, r]);
  emit();
}

export function dropRef(sid: string, key: string) {
  const left = refsOf(sid).filter((x) => refKey(x) !== key);
  if (left.length) refs.set(sid, left);
  else refs.delete(sid); // no empty entry stays behind for a closed session
  emit();
}

const notesIn = (list: Ref[]) => list.flatMap((r) => (r.kind === 'notes' ? r.notes : []));
/** The chips of `list` that `other` has too (`has`), or has not. The one chip of the notes is compared
 *  attachment by attachment, not by the note's id: a note taken away and added again, with other words, is another one. */
const compare = (list: Ref[], other: Ref[], has: boolean) =>
  list.flatMap((r): Ref[] => {
    if (r.kind !== 'notes') return other.includes(r) === has ? [r] : [];
    const notes = r.notes.filter((x) => notesIn(other).includes(x) === has);
    return notes.length ? [{ ...r, notes }] : [];
  });
/** Of the chips at the press of Send, those that the user did not take away since. Those added since go with the next one. */
export const pressedRefs = (sid: string, pressed: Ref[]) => compare(pressed, refsOf(sid), true);

/** The chips a send took, all of them without `list`; a refused send puts them back with `putRefs`. */
export function takeRefs(sid: string, list = refsOf(sid)) {
  const left = compare(refsOf(sid), list, false);
  if (notesIn(list).length) sentNotes(sid, notesIn(list).map((x) => x.note));
  if (left.length) refs.set(sid, left);
  else refs.delete(sid);
  if (list.length) emit();
  return list;
}

export function putRefs(sid: string, list: Ref[]) {
  for (const r of list) addRef(sid, r);
}

/** Sanitizes untrusted app names / window titles before embedding in prompt context: strips control & format
 *  characters (including bidi overrides and newlines), `@`, `"`, and leading `/`/`!`/`#` trigger characters. */
function cleanAppText(raw: string): string {
  return raw
    .replace(/\p{C}+/gu, ' ')
    .replace(/[@"]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/^[/!#\s]+/, '')
    .trim();
}

const BREAK = /\r\n|[\n\r\v\f\x85\u{2028}\u{2029}]/u;
const marked = (l: string) => `> ${l.replace(/[\u{202a}-\u{202e}\u{2066}-\u{2069}]|(?!\t)\p{Cc}/gu, '')}`.trimEnd();
/** One quote as the agent reads it. Every line gets its mark, also after the breaks that only some readers take as one, so
 *  no quoted word stands outside the quote and passes as the user's. Control and direction characters go. */
function quoteBlock(who: string, text: string) {
  const lines = text.split(BREAK).map(marked);
  return `Quoted from this chat, ${lines.length} line${lines.length === 1 ? '' : 's'}. ${cleanAppText(who)} wrote:\n${lines.join('\n')}`;
}
const QUOTES = /(^|\n|^\/\S+ )Quoted from this chat, (\d+) lines?\. ([^\n]+) wrote:\n((?:>[^\n]*(?:\n|$))+)/g;

/** A path as it is; one that could read as another is quoted, with its hidden characters written out. */
const exactPath = (p: string) =>
  /^[^\s"\\\p{C}]+( [^\s"\\\p{C}]+)*$/u.test(p) ? p : JSON.stringify(p).replace(/[^\S ]|\p{C}/gu, (c) => c.split('').map((u) => '\\u' + u.charCodeAt(0).toString(16).padStart(4, '0')).join(''));

/** The notes as the agent reads them: each value on one marked line, so no line of a file passes as a note. */
function notesBlock(list: FoundNote[]) {
  const one = (s: string) => s.split(BREAK).join(' ').trim();
  const line = ({ note, at }: FoundNote) =>
    !at
      ? `Line ${note.n} (number in the ${note.side} file) has changed since this note. It was`
      : at.kind === 'del'
        ? `Line ${at.oldNumber} (removed, number in the old file)`
        : `Line ${at.newNumber} (${at.kind === 'add' ? 'added' : 'unchanged'})`;
  const notes = list.map((x) => [`File: ${exactPath(x.note.path)}`, `${line(x)}: ${one(x.note.text)}`, `Note: ${one(x.note.words)}`].map(marked).join('\n'));
  return `${list.length} note${list.length === 1 ? '' : 's'} on lines of the diff:\n${notes.join('\n>\n')}`;
}

/** The quotes in a sent message, and the message without them. Marked lines that are more or fewer than the head says were
 *  changed by the user (a recalled message): they stay as typed, not as the words of the agent. */
export function splitQuotes(text: string) {
  const quotes: { who: string; text: string }[] = [];
  const rest = text.replace(QUOTES, (all, before: string, n: string, who: string, marked: string) => {
    const lines = marked.trimEnd();
    if (lines.split('\n').length !== Number(n)) return all;
    quotes.push({ who, text: lines.replace(/^> ?/gm, '') });
    return `${before.trim()}\n`;
  });
  return { quotes, text: quotes.length ? rest.trim() : text };
}

/** The words the agent gets after the typed text: a slash command stays first, so the chips never go in front of it. */
export function withRefs(typed: string, list: Ref[]) {
  // Quotes keep a path with a space in one piece: `@"my dir/a.ts:3"`.
  const file = (path: string) => (/\s/.test(path) ? `@"${path}"` : `@${path}`);
  const words = list
    .map((r) => {
      if (r.kind === 'quote' || r.kind === 'notes') return '';
      if (r.kind === 'file') return file(r.path + refLines(r));
      if (r.kind === 'app') {
        const name = cleanAppText(r.name);
        if (!name) return '';
        const win = r.windowTitle ? cleanAppText(r.windowTitle) : '';
        return win ? `app "${name}", window "${win}" (open on this Mac)` : `app "${name}" (open on this Mac)`;
      }
      return `#${r.name} (Nunchiro session ${r.id})`;
    })
    .filter(Boolean)
    .join(' ');
  const quotes = list.flatMap((r) => (r.kind === 'quote' ? [quoteBlock(r.who, r.text)] : r.kind === 'notes' ? [notesBlock(r.notes)] : []));
  return [[typed.replace(/\s+$/, ''), words].filter(Boolean).join(' '), ...quotes].filter(Boolean).join('\n\n');
}

export const useRefs = (sid: string | undefined) => useSyncExternalStore(subscribe, () => (sid ? refsOf(sid) : NONE));

const free = (all: Note[], list: Ref[]) => all.filter((n) => !list.some((r) => r.kind === 'notes' && r.notes.some((x) => x.note.id === n.id)));
/** The notes that the Diff shows: all but those in this window's chip, which come back when the chip goes. */
export const freeNotes = (sid: string) => free(notesOf(sid), refsOf(sid));
export function useFreeNotes(sid: string | null) {
  const [all, list] = [useNotes(sid), useRefs(sid ?? undefined)];
  return useMemo(() => free(all, list), [all, list]);
}
