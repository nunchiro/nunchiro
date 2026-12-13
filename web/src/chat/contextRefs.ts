// Removable context chips (design "Variant D"): files (whole, or lines of one) and sessions attached to one session's
// next message. The send appends them as text the agent reads (`@path`, `@path:42-61`, `#name (Nunchiro session <id>)`), so nothing new crosses the wire.
// Window memory only: a reload drops the chips, as it drops image chips.
import { useSyncExternalStore } from 'react';

export type Ref = { kind: 'file'; path: string; lines?: [number, number] } | { kind: 'session'; id: string; name: string };

/** `:42` or `:42-61` after a quoted file; empty for a whole file or a session. */
export const refLines = (r: Ref) => (r.kind !== 'file' || !r.lines ? '' : r.lines[0] === r.lines[1] ? `:${r.lines[0]}` : `:${r.lines[0]}-${r.lines[1]}`);
export const refKey = (r: Ref) => (r.kind === 'file' ? `file:${r.path}${refLines(r)}` : `session:${r.id}`);
export const refName = (r: Ref) => (r.kind === 'file' ? (r.path.split('/').pop() || r.path) + refLines(r) : r.name);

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

/** The words the agent gets after the typed text: a slash command stays first, so the chips never go in front of it. */
export function withRefs(typed: string, list: Ref[]) {
  // A path with a space is quoted (`@"My Folder/a.md:2-4"`), as Claude Code reads it; unquoted it ends at the space.
  const words = list.map((r) => (r.kind === 'file' ? (/\s/.test(r.path) ? `@"${r.path}${refLines(r)}"` : `@${r.path}${refLines(r)}`) : `#${r.name} (Nunchiro session ${r.id})`)).join(' ');
  return [typed.replace(/\s+$/, ''), words].filter(Boolean).join(' ');
}

export const useRefs = (sid: string | undefined) => useSyncExternalStore(subscribe, () => (sid ? refsOf(sid) : NONE));
