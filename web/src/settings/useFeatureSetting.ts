// Feature setting values (ticket 250; needs 197): what an absorb feature stores without editing settings.ts, api.rs or
// quit_settings. The contract (read with features/registry.ts):
// - Window value: `const K = defineSetting(key, fallback, clean)` once at module level, then `useFeatureSetting(K)`
//   returns `[value, set]` anywhere in the window. Stored per window in `Settings.features[key]`. A missing value, or one
//   `clean` rejects (returns undefined or throws), reads as `fallback`, key by key: one broken key never spoils another
//   (the store's "never partially trusted" rule). `set` stores only a value `clean` accepts. A key is defined once.
// - Core value: `useCoreFeature(key, fallback)` returns `[value, set, error]` inside a Settings page or section; it reads
//   and writes the core's `settings.json` `features` over the owner-only `quit_settings` op. `set(null)` removes the key;
//   `set` resolves to whether the core took the write: not before the first read, and not over a newer value.
//   The core refuses a key outside `^[a-z0-9]+(\.[a-z0-9_]+)+$` or a value over 4096 bytes serialised (the error comes
//   back in `error`, nothing is written); core readers call `Settings::feature::<T>(key)`.
// Typed definitions after T3 Code's settings model (a schema per key, a lenient decode that falls back per key):
// t3code/packages/shared/src/serverSettings.ts, MIT License, Copyright (c) 2026 T3 Tools Inc. (idea only; no code taken).
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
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
let store: { features: Record<string, unknown>; write: (key: string, v: unknown) => void } = { features: {}, write: () => {} };
const listeners = new Set<() => void>();
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));

/** useAppSettings: the stored map and how to write one key; `notify` is false for the first, before anything drew. */
export function publishFeatures(features: Record<string, unknown>, write: (key: string, v: unknown) => void, notify = true) {
  if (store.features === features && store.write === write) return;
  store = { features, write };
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
/** A stored value of another JSON type than the fallback reads as the fallback (the core's `feature::<T>` is `None` too). */
const sameType = (v: unknown, fallback: unknown) => v !== undefined && v !== null && Array.isArray(v) === Array.isArray(fallback) && typeof v === typeof fallback;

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
): [T, (v: T | null, extra?: Record<string, unknown>) => Promise<boolean>, string, (() => void) | undefined, boolean, (v: T | null) => Promise<Undo | null>, () => void] {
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
    (stays: (error: string) => boolean) => {
      const at = ++turn.current;
      base.current = null;
      core.request({ op: 'quit_settings' }).then(
        (r) => {
          take(r, at);
          if (at !== turn.current) return;
          setRead(true);
          setError((e) => (stays(e) ? e : ''));
        },
        (e) => {
          if (at !== turn.current) return;
          setRead(false);
          setError((now) => (now && stays(now) ? now : rawError(e)));
        },
      );
    },
    [core, take],
  );
  const first = useCallback(() => load(() => false), [load]); // also Try again
  useEffect(first, [first]);
  // After the saves that still run: a read sent before them would show an older value than their replies. A refusal
  // stays on the page: this read has another reason, and the person must still learn that the edit was not saved.
  const reread = useCallback(async () => {
    const at = turn.current;
    for (let last: typeof base.current = null; base.current !== last; ) {
      last = base.current;
      await last?.catch(() => {});
    }
    if (at === turn.current) load((e) => e === CHANGED);
  }, [load]);
  // Only once the value is drawn: an edit made before that was built on the older one.
  useLayoutEffect(() => {
    if (stored.turn && stored.turn === turn.current) base.current ??= Promise.resolve(stored.tag);
  }, [stored]);
  const save = useCallback(
    (v: T | null, extra?: Record<string, unknown>, on?: { tag: Tag }): Promise<Tag> => {
      const before = base.current;
      if (!before) {
        setError((e) => e || LOADING);
        return Promise.reject(new Error(LOADING));
      }
      const at = turn.current;
      const mine = { value: v === null ? fb.current : v };
      setPending(mine);
      setError('');
      const saved = before.then(async (last) => {
        const tag = on ? on.tag : last;
        try {
          const r = await core.request({ op: 'quit_settings', patch: { ...extra, features: { [key]: v }, ...(tag === undefined ? {} : { expected: { [key]: tag } }) } });
          return take(r, at);
        } catch (e) {
          setError(rawError(e));
          if (at === turn.current) load(() => true);
          throw e;
        }
      });
      base.current = saved;
      return saved.finally(() => setPending((p) => (p === mine ? null : p))); // a later set is still waiting: it stays
    },
    [core, key, take, load],
  );
  // `extra`: other patch fields sent with it (ticket 456: `extensions_confirmed`).
  const set = useCallback((v: T | null, extra?: Record<string, unknown>) => save(v, extra).then(() => true, () => false), [save]);
  const old = pending ? pending.value : ((stored.raw ?? null) as T | null);
  /** As `set`, and resolves to its Undo, or null when it was not saved. The Undo is built on this save's own reply, so
   *  the core refuses it when the setting changed since. */
  const change = (v: T | null): Promise<Undo | null> => save(v).then((tag) => () => save(old, undefined, { tag }).then(() => {}), () => null);
  // The fifth: the core's value is in (until then the first is the fallback; a summary line leaves it out). The last
  // reads the setting again after something else than this hook wrote it.
  return [pending ? pending.value : stored.value, set, error, read || !error ? undefined : first, read, change, () => void reread()];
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
