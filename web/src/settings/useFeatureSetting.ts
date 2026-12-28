// Feature setting values (ticket 250; needs 197): what an absorb feature stores without editing settings.ts, api.rs or
// quit_settings. The contract (read with features/registry.ts):
// - Window value: `const K = defineSetting(key, fallback, clean)` once at module level, then `useFeatureSetting(K)`
//   returns `[value, set]` anywhere in the window. Stored per window in `Settings.features[key]`. A missing value, or one
//   `clean` rejects (returns undefined or throws), reads as `fallback`, key by key: one broken key never spoils another
//   (the store's "never partially trusted" rule). `set` stores only a value `clean` accepts. A key is defined once.
// - Core value: `useCoreFeature(key, fallback)` returns `[value, set, error]` inside a Settings page or section; it reads
//   and writes the core's `settings.json` `features` over the owner-only `quit_settings` op. `set(null)` removes the key;
//   `set` resolves to whether the core took the write: not before the first read, and not over a newer value. A reset of
//   several keys goes through `changeTogether`: one patch, one Undo. A field with typed text goes through `useTypedText`.
//   The core refuses a key outside `^[a-z0-9]+(\.[a-z0-9_]+)+$` or a value over 4096 bytes serialised (the error comes
//   back in `error`, nothing is written); core readers call `Settings::feature::<T>(key)`.
// Typed definitions after T3 Code's settings model (a schema per key, a lenient decode that falls back per key):
// t3code/packages/shared/src/serverSettings.ts, MIT License, Copyright (c) 2026 T3 Tools Inc. (idea only; no code taken).
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import type { CoreClient } from '../api';
import { rawError } from '../errors';

/** A defined key; the type parameter carries the value's type to `useFeatureSetting`. */
export type FeatureKey<T> = string & { readonly __value?: T };
type Def = { fallback: unknown; clean: (v: unknown) => unknown };

/** The key rule the core enforces for its values, used for window keys too so one key can move between the two. */
export const FEATURE_KEY = /^[a-z0-9]+(\.[a-z0-9_]+)+$/;
const defs = new Map<string, Def>();

export function defineSetting<T>(key: string, fallback: T, clean: (v: unknown) => T | undefined): FeatureKey<T> {
  if (!FEATURE_KEY.test(key)) throw new Error(`Feature setting key "${key}" must be dotted lowercase, like terminal.scrollback_lines`);
  if (defs.has(key)) throw new Error(`Feature setting "${key}" is already defined`);
  defs.set(key, { fallback, clean });
  return key as FeatureKey<T>;
}

/** The value of `key` in a stored features map: `clean`'s result, or `fallback` when it is absent or rejected. */
export function readFeature<T>(features: Record<string, unknown>, key: string, fallback: T, clean: (v: unknown) => T | undefined): T {
  if (!Object.hasOwn(features, key)) return fallback;
  try {
    return clean(features[key]) ?? fallback;
  } catch {
    return fallback;
  }
}

// The window store's `features`, mirrored here so a hook outside Settings reads it (useAppSettings feeds it).
// `read`: whether the stored map is in; after a failed read the map is empty, which is not "nothing stored".
export type Read = 'loading' | 'ok' | 'failed';
let store: { features: Record<string, unknown>; write: (key: string, v: unknown) => void; read: Read } = { features: {}, write: () => {}, read: 'loading' };
const listeners = new Set<() => void>();
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));

/** useAppSettings: the stored map and how to write one key; `notify` is false for the first, before anything drew. */
export function publishFeatures(features: Record<string, unknown>, write: (key: string, v: unknown) => void, notify = true, read: Read = 'ok') {
  if (store.features === features && store.write === write && store.read === read) return;
  store = { features, write, read };
  if (notify) listeners.forEach((l) => l());
}

export function useFeatureSetting<T>(key: FeatureKey<T>): [T, (v: T) => void] {
  const def = defs.get(key);
  if (!def) throw new Error(`Feature setting "${key}" is not defined (call defineSetting first)`);
  const features = useSyncExternalStore(subscribe, () => store.features);
  const clean = def.clean as (v: unknown) => T | undefined;
  const value = readFeature(features, key, def.fallback as T, clean);
  const set = useCallback(
    (v: T) => {
      if (readFeature({ [key]: v }, key, undefined, clean) !== undefined) store.write(key, v);
    },
    [key, clean],
  );
  return [value, set];
}

/** What is stored under `key` before `clean`, for a page that must not hide a value it cannot show. */
export function useStoredFeature(key: string): { raw: unknown; read: Read } {
  const { features, read } = useSyncExternalStore(subscribe, () => store);
  return { raw: features[key], read };
}

/** The value of `key` right now, for a callback that outlives the render it was made in (an undo). */
export function currentFeature<T>(key: FeatureKey<T>): T {
  const def = defs.get(key)!;
  return readFeature(store.features, key, def.fallback as T, def.clean as (v: unknown) => T | undefined);
}

/** Writes `key` from outside a component (a palette command); as the hook's `set`, only a value `clean` accepts. */
export function writeFeature<T>(key: FeatureKey<T>, v: T) {
  const def = defs.get(key)!;
  if (readFeature({ [key]: v }, key, undefined, def.clean as (v: unknown) => T | undefined) !== undefined) store.write(key, v);
}

/** SettingsView provides the core client to its pages and sections; useCoreFeature reads it. */
export const CoreFeatureClient = createContext<CoreClient | null>(null);

type Reply = { settings: { features?: Record<string, unknown>; feature_tags?: Record<string, string> } };
/** The core's hash of a stored value: null when the key is absent, undefined from a core that compares nothing. */
type Tag = string | null | undefined;
/** Puts back what a saved change replaced; rejects when the core refuses it. */
export type Undo = () => Promise<void>;
/** What an edit made before a read worked is refused with (errors.tsx has its line). */
const LOADING = 'setting_loading';
/** The core's refusal of a save on an older value: a field with typed text drops it, so the newer value shows. */
export const CHANGED = 'setting_changed';
/** The person's edit was not saved: a read that works leaves this on the page, until the setting is changed again. */
const unsaved = (error: string) => error === CHANGED || error === LOADING;
/** A stored value of another JSON type than the fallback reads as the fallback (the core's `feature::<T>` is `None` too). */
const sameType = (v: unknown, fallback: unknown) => v !== undefined && v !== null && Array.isArray(v) === Array.isArray(fallback) && typeof v === typeof fallback;

/** One hook's side of a save. */
type Lane = { key: string; core: CoreClient; base: { current: Promise<Tag> | null }; loading: () => void; changed: () => void; clear: (only?: string) => void; follow: (v: unknown, reply: Promise<unknown>) => Promise<Tag> };
/** What the hook hands out for `changeTogether`: its side, the value on the page and the stored one for an Undo. */
export type Edit = Lane & { value: unknown; fallback: unknown; old: unknown };
/** `v` undefined: the setting is only compared, not written. */
type Part<L extends Lane = Lane> = { edit: L; v: unknown; on?: { tag: Tag } };

/** One patch for all parts: the core compares every tag first, so it takes all of them or none. It waits for the saves
 *  that each part already has on the way. */
function send(parts: Part[], extra?: Record<string, unknown>): Promise<Tag[]> {
  const unread = parts.filter(({ edit }) => !edit.base.current);
  if (unread.length) {
    unread.forEach(({ edit }) => edit.loading());
    return Promise.reject(new Error(LOADING));
  }
  const reply = Promise.all(parts.map(({ edit }) => edit.base.current)).then((last) => {
    const tags = parts.map(({ edit, on }, i) => [edit.key, on ? on.tag : last[i]] as const).filter(([, tag]) => tag !== undefined);
    const features = Object.fromEntries(parts.filter(({ v }) => v !== undefined).map(({ edit, v }) => [edit.key, v]));
    return parts[0].edit.core.request({ op: 'quit_settings', patch: { ...extra, features, ...(tags.length ? { expected: Object.fromEntries(tags) } : {}) } });
  });
  return Promise.all(parts.map(({ edit, v }) => edit.follow(v, reply)));
}

/** Saves, and resolves to the Undo, or to null when nothing was saved. The Undo is built on this save's own reply, so the
 *  core refuses it when one of the settings changed since. `back`: what the Undo sends for `extra`. */
const undoable = (parts: Part<Edit>[], extra?: Record<string, unknown>, back?: Record<string, unknown>): Promise<Undo | null> =>
  send(parts, extra).then(
    (tags) => () => send(parts.map(({ edit, v }, i) => ({ edit, v: v === undefined ? v : edit.old, on: { tag: tags[i] } })), back).then(() => {}),
    () => null,
  );

/** Changes several settings in one save with one Undo, so a refusal never leaves a mix that nobody chose. A setting that
 *  has the value already is not sent: the Undo then leaves it alone, too. `oneRule`: the settings have a meaning only
 *  together, so a change of one that is not sent refuses the save as well. */
export async function changeTogether(changes: [edit: Edit, v: unknown][], oneRule = false): Promise<Undo | null> {
  const all = changes.map(([edit, v]) => ({ edit, v: edit.base.current && JSON.stringify(v ?? edit.fallback) === JSON.stringify(edit.value) ? undefined : v }));
  const parts = all.filter(({ v }) => oneRule || v !== undefined);
  if (all.every(({ v }) => v === undefined)) return null;
  if (parts.every(({ edit }) => edit.base.current)) changes.forEach(([edit]) => edit.clear()); // an earlier refusal of one that is left out
  return undoable(parts);
}

/** One save of all `changes`, also of a value that equals the fallback: stored, an empty list is another choice than no
 *  list. `seen`: settings that the changes were built on; when one of them changed since, the core refuses the save. */
export const saveOn = (changes: [edit: Edit, v: unknown][], seen: Edit[] = []): Promise<boolean> =>
  send([...changes.map(([edit, v]) => ({ edit, v })), ...seen.map((edit) => ({ edit, v: undefined }))]).then(() => true, () => false);

/** A text typed in a field and not saved. `over`: the value that it hides on the page (undefined: it hides none). */
type Typed = { id: string; text: string; over?: string; refused: string; held: boolean; sent?: { id: number; text: string; over?: string } };

/** The one rule for a field that keeps its text until it is saved. While the text stands, so does the reason that it was
 *  not saved (`refused`, which a later read or another save of the setting would clear from the hook's own error). A
 *  refused text goes again on Enter or after more typing, never when the field is only left. And no text is saved over a
 *  value that it hid: the page shows that value instead, with the "changed" line. `id` tells the fields that share one
 *  setting apart (a name in a list), so what happens to one text never touches another. */
export function useTypedText(edit: Edit) {
  const [typed, setTyped] = useState<Typed | null>(null);
  const sends = useRef(0); // each request has its own id: the text of a later one may stand by the time it is answered
  const type = (text: string, over?: string, id = '') => setTyped((t) => (t?.id === id ? { ...t, text, held: false } : { id, text, over, refused: '', held: false }));
  /** Sends `v`, the setting with the typed text in it. `to`: how the page shows the text once it is saved; `shown`: what
   *  it would show without the text now. */
  const save = (v: unknown, to: string, shown?: string, leaving = false) => {
    const t = typed;
    if (!t || (leaving && t.held) || t.sent?.text === t.text) return;
    if (to === shown) {
      if (t.refused === LOADING || (t.refused && edit.base.current)) edit.clear(t.refused);
      return setTyped(null);
    }
    if (shown !== t.over) {
      edit.changed();
      return setTyped(null);
    }
    // Until its answer the page's value is this text. A failure brings back the value that the first unanswered one replaced.
    const sent = { id: ++sends.current, text: t.text, over: t.sent ? t.sent.over : t.over };
    setTyped({ ...t, sent, over: shown === undefined ? undefined : to });
    void send([{ edit, v }]).then(
      () => setTyped((now) => (now?.id !== t.id || !now.sent ? now : now.sent.id !== sent.id ? { ...now, sent: { ...now.sent, over: to } } : now.text === sent.text ? null : { ...now, sent: undefined, refused: '' })),
      (e) => setTyped((now) => (now?.sent?.id !== sent.id ? now : rawError(e) === CHANGED ? null : { ...now, sent: undefined, over: now.sent.over, refused: rawError(e), held: now.text === sent.text })),
    );
  };
  /** The text is given up, and with it the message that it came too early. */
  const drop = () => (edit.clear(LOADING), setTyped(null));
  return { typed, type, save, drop, refused: typed?.refused ?? '' };
}

/** The fourth value re-reads after a failed read (undefined once a read worked).
 *  Ticket 993: the value is the one last set while the core has not answered it yet, so a caller that builds its next
 *  value from this one (an object or a list: `{ ...stored, [k]: v }`) keeps an edit made a moment before; the stored
 *  value arrived only with the reply, and of two quick edits the second wrote the whole value without the first. A
 *  refused write goes back to the stored value, with its error.
 *  Each save sends the tag of the value it was built on, so the core refuses it when another window changed the setting
 *  since. Saves run one after the other, as the tag for the second is in the reply to the first. A failed save cancels
 *  those behind it: they were built on a value that was never stored. */
export function useCoreFeature<T>(
  key: string,
  fallback: T,
  overrideCore?: CoreClient | null,
): [T, (v: T | null, extra?: Record<string, unknown>) => Promise<boolean>, string, (() => void) | undefined, boolean, (v: T | null, extra?: Record<string, unknown>, back?: Record<string, unknown>) => Promise<Undo | null>, () => Promise<void>, Edit] {
  const ctxCore = useContext(CoreFeatureClient);
  const core = overrideCore ?? ctxCore;
  if (!core) throw new Error('useCoreFeature runs inside a Settings page or section');
  const [stored, setStored] = useState<{ value: T; raw: unknown; tag: Tag; turn: number }>({ value: fallback, raw: undefined, tag: undefined, turn: 0 });
  const [pending, setPending] = useState<{ value: T } | null>(null);
  const [error, setError] = useState('');
  const [read, setRead] = useState(false);
  // Read through a ref: a fallback written inline (a new array each render) must not re-read the core each render.
  const fb = useRef(fallback);
  fb.current = fallback;
  // The tag the next save is built on; null until a read worked, so nothing is saved over a value not seen.
  const base = useRef<Promise<Tag> | null>(null);
  const turn = useRef(0); // the newest read: an older reply changes nothing
  // shortcut: the type check is shallow (a JSON type, not its shape); a feature with an object value cleans it itself.
  const take = useCallback(
    (r: unknown, at: number): Tag => {
      const { features, feature_tags: tags } = (r as Reply).settings;
      const raw = features?.[key];
      const tag = tags ? (tags[key] ?? null) : undefined;
      if (at === turn.current) setStored({ value: sameType(raw, fb.current) ? (raw as T) : fb.current, raw, tag, turn: at });
      return tag;
    },
    [key],
  );
  /** `stays`: which error on the page a read that works leaves there. */
  const load = useCallback(
    (stays: (error: string) => boolean): Promise<void> => {
      const at = ++turn.current;
      base.current = null;
      return core.request({ op: 'quit_settings' }).then(
        (r) => {
          take(r, at);
          if (at !== turn.current) return;
          setRead(true);
          setError((e) => (stays(e) ? e : ''));
        },
        (e) => {
          if (at !== turn.current) return;
          setRead(false);
          setError((now) => (now && now !== LOADING && stays(now) ? now : rawError(e))); // the read has ended: nothing loads now
        },
      );
    },
    [core, take],
  );
  const first = useCallback(() => void load((e) => e === LOADING), [load]); // also Try again
  useEffect(() => (setError(''), first()), [first]); // another core: an error of the one before says nothing here
  // After the saves that still run: a read sent before them would show an older value than their replies. A refusal
  // stays on the page: this read has another reason, and the person must still learn that the edit was not saved.
  const reread = useCallback(async () => {
    const at = turn.current;
    for (let last: typeof base.current = null; base.current !== last; ) {
      last = base.current;
      await last?.catch(() => {});
    }
    if (at === turn.current) await load(unsaved);
  }, [load]);
  // Only once the value is drawn: an edit made before that was built on the older one.
  useLayoutEffect(() => {
    if (stored.turn && stored.turn === turn.current) base.current ??= Promise.resolve(stored.tag);
  }, [stored]);
  const follow = useCallback(
    (v: unknown, reply: Promise<unknown>): Promise<Tag> => {
      const at = turn.current;
      const mine = { value: (v ?? fb.current) as T };
      if (v !== undefined) setPending(mine);
      setError('');
      const saved = (async () => {
        try {
          return take(await reply, at);
        } catch (e) {
          setError(rawError(e));
          if (at === turn.current) void load(() => true);
          throw e;
        }
      })();
      base.current = saved;
      return saved.finally(() => setPending((p) => (p === mine ? null : p))); // a later set is still waiting: it stays
    },
    [take, load],
  );
  const lane = useMemo<Lane>(() => ({ key, core, base, loading: () => setError((e) => e || LOADING), changed: () => setError(CHANGED), clear: (only) => setError((e) => (only === undefined || e === only ? '' : e)), follow }), [key, core, follow]);
  // `extra`: other patch fields sent with it (ticket 456: `extensions_confirmed`).
  const set = useCallback((v: T | null, extra?: Record<string, unknown>) => send([{ edit: lane, v }], extra).then(() => true, () => false), [lane]);
  const value = pending ? pending.value : stored.value;
  const edit: Edit = { ...lane, value, fallback: fb.current, old: pending ? pending.value : (stored.raw ?? null) };
  /** As `set`, and resolves to its Undo, or null when it was not saved. */
  const change = (v: T | null, extra?: Record<string, unknown>, back?: Record<string, unknown>) => undoable([{ edit, v }], extra, back);
  // The fifth: the core's value is in (until then the first is the fallback; a summary line leaves it out). The seventh
  // reads the setting again after something else than this hook wrote it, and resolves when that read ends. The last is for `changeTogether`.
  return [value, set, error, read || !error ? undefined : first, read, change, reread, edit];
}

// A core flag that readers mounted at once share (the status bar and a Settings page: "Show Codex resets", needs 225;
// "Ask Anthropic for Claude usage", OD28-01h): one value per key, read from the core, written through `quit_settings`,
// every reader told.
const flags = new Map<string, boolean>();
const flagListeners = new Set<() => void>();
const subscribeFlags = (l: () => void) => (flagListeners.add(l), () => void flagListeners.delete(l));
export function useSharedFlag(core: CoreClient, key: string): [boolean, (v: boolean) => Promise<void>, string] {
  const on = useSyncExternalStore(subscribeFlags, () => flags.get(key)) ?? false;
  const [error, setError] = useState('');
  const settings = useCallback(
    (v?: boolean) =>
      core.request({ op: 'quit_settings', ...(v === undefined ? {} : { patch: { features: { [key]: v } } }) }).then(
        (r) => (flags.set(key, (r as Reply).settings.features?.[key] === true), flagListeners.forEach((l) => l()), setError('')),
        (e) => setError(rawError(e)),
      ),
    [core, key],
  );
  useEffect(() => void settings(), [settings]);
  return [on, settings, error];
}
