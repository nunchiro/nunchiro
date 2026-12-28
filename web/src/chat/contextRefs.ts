// Removable context chips (design "Variant D"): files (whole, or lines of one), open desktop apps/windows, and sessions
// attached to one session's next message. The send appends them as text the agent reads (`@path`, `@path:42-61`,
// `app "<name>" (open on this Mac)`, `app "<name>", window "<title>" (open on this Mac)`,
// `#name (Nunchiro session <id>)`), and a quoted part of an answer as `> ` lines under who wrote it, so nothing new
// crosses the wire.
// Window memory only: a reload drops the chips, as it drops image chips.
import { useSyncExternalStore } from 'react';

export type Ref =
  | { kind: 'file'; path: string; lines?: [number, number] }
  | { kind: 'session'; id: string; name: string }
  | { kind: 'quote'; who: string; text: string }
  | { kind: 'app'; bundleId: string; name: string; windowId?: number; windowTitle?: string; iconDataUrl?: string };

/** `:42` or `:42-61` after a quoted file; empty for a whole file, app, or session. */
export const refLines = (r: Ref) => (r.kind !== 'file' || !r.lines ? '' : r.lines[0] === r.lines[1] ? `:${r.lines[0]}` : `:${r.lines[0]}-${r.lines[1]}`);
export const refKey = (r: Ref) =>
  r.kind === 'file'
    ? `file:${r.path}${refLines(r)}`
    : r.kind === 'session'
      ? `session:${r.id}`
      : r.kind === 'quote'
      ? `quote:${r.text}`
      : r.windowId !== undefined
        ? `app:${r.bundleId}:${r.windowId}`
        : `app:${r.bundleId}`;
export const refName = (r: Ref) =>
  r.kind === 'file' ? (r.path.split('/').pop() || r.path) + refLines(r) : r.kind === 'session' ? r.name : r.kind === 'quote' ? `“${r.text.replace(/\s+/g, ' ').slice(0, 80)}”` : r.windowTitle ? `${r.name} — ${r.windowTitle}` : r.name;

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

/** The chips a send took; a refused send puts them back with `putRefs`. */
export function takeRefs(sid: string) {
  const now = refsOf(sid);
  if (now.length) refs.delete(sid), emit();
  return now;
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

/** One quote as the agent reads it. Every line gets its mark, also after the breaks that only some readers take as one, so
 *  no quoted word stands outside the quote and passes as the user's. Control and direction characters go. */
function quoteBlock(who: string, text: string) {
  const lines = text.split(/\r\n|[\n\r\v\f\x85\u{2028}\u{2029}]/u).map((l) => `> ${l.replace(/[\u{202a}-\u{202e}\u{2066}-\u{2069}]|(?!\t)\p{Cc}/gu, '')}`.trimEnd());
  return `Quoted from this chat, ${lines.length} line${lines.length === 1 ? '' : 's'}. ${cleanAppText(who)} wrote:\n${lines.join('\n')}`;
}
const QUOTES = /(^|\n|^\/\S+ )Quoted from this chat, (\d+) lines?\. ([^\n]+) wrote:\n((?:>[^\n]*(?:\n|$))+)/g;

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
      if (r.kind === 'quote') return '';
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
  const quotes = list.flatMap((r) => (r.kind === 'quote' ? [quoteBlock(r.who, r.text)] : []));
  return [[typed.replace(/\s+$/, ''), words].filter(Boolean).join(' '), ...quotes].filter(Boolean).join('\n\n');
}

export const useRefs = (sid: string | undefined) => useSyncExternalStore(subscribe, () => (sid ? refsOf(sid) : NONE));
