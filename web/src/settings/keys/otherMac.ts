// The shortcuts and hint letters of a linked Mac (Settings > Keyboard). This window tells its own core what the user
// changed; the window of the other Mac reads that copy there. Nothing here applies a list: a press on the page does (OtherMacKeys.tsx).
import { useEffect, useRef } from 'react';
import { parseRefusalCode, type CoreClient } from '../../api';
import { rawError } from '../../errors';
import { cleanHintKeys, DEFAULT_HINT_KEYS, type HintKeys } from '../../hintLabels';
import { AREA, clashes, DEFAULT_BINDINGS, merge, RESET_CHORD, risk, type Binding, type Bindings } from '../../keys';
import { withPluginKeys } from '../../plugins/commands';
import { keysKnown } from '../../settings';
import { machineDetails, readMachineSettings } from '../shell/machineCore';

type Core = Pick<CoreClient, 'request'>;
/** The feature key of the copy in this Mac's own core. No window reads its own copy back: its shortcuts live in its store. */
const COPY = 'window.bindings';
/** The same for the hint letters, only while they are not the default: an older Nunchiro there has none either. */
const HINTS = 'window.hints';
/** The largest feature value the core stores (sessions/settings.rs FEATURE_VALUE_MAX). */
const COPY_MAX = 4096;

const samePart = (a: object, b: object) => JSON.stringify(Object.entries(a).sort()) === JSON.stringify(Object.entries(b).sort());
const sameHints = (a: HintKeys, b: HintKeys) => samePart(a.alphabet, b.alphabet) && samePart(a.kinds, b.kinds);

/** Only the app's main window reports: a page in a browser, or in the app's own browser view, has a store of its own. */
const mainWindow = () => (window as { __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } } }).__TAURI_INTERNALS__?.metadata?.currentWindow?.label === 'main';

/** Tells the core the changed shortcuts and hint letters, at each connection and after each change: one report at a time,
 *  the newest last.
 *  A failed report leaves the older copy, so a reader sees the shortcuts "as last reported". */
export function useReportKeys(core: Core, connected: boolean, bindings: Bindings, hintKeys: HintKeys) {
  const queue = useRef<{ next: string | null; busy: boolean }>({ next: null, busy: false });
  // Plugin commands can run programs, so they never leave this Mac.
  const keys = Object.fromEntries(Object.entries(bindings).filter(([id]) => !id.startsWith('plugin.')));
  const copy = JSON.stringify({ [COPY]: keys, [HINTS]: ownHints(hintKeys) ? hintKeys : null }); // null removes the key
  const known = keysKnown(bindings);
  useEffect(() => {
    if (!connected || !known || !mainWindow()) return;
    const q = queue.current;
    q.next = copy;
    if (q.busy) return;
    q.busy = true;
    void (async () => {
      while (q.next !== null) {
        const features = Object.fromEntries(Object.entries(JSON.parse(q.next) as Record<string, unknown>).map(([k, v]) => [k, new TextEncoder().encode(JSON.stringify(v)).length > COPY_MAX ? null : v]));
        q.next = null;
        await core.request({ op: 'quit_settings', patch: { features } }).catch(() => {});
      }
      q.busy = false;
    })();
  }, [core, connected, known, copy]);
}

/** Why a Mac has no list to compare. */
export type Say = 'offline' | 'readonly' | 'old' | 'unsure' | 'empty';
/** `id`: which machine the name stands for, so a list is never applied from another one. */
export type Mac = { mac: string; id: string; say?: Say; /** Null: only the hint letters came. */ copy?: unknown; hints?: unknown };
type Details = { machine: string; host?: string | null; user?: string | null; port?: number | null; fingerprint?: string | null; channel?: { state?: string } | null };

/** The linked Macs, or the one named. */
export async function linkedMacs(core: Core, alias?: string): Promise<Mac[]> {
  const { machines = [] } = (await machineDetails(core, alias)) as { machines?: Details[] };
  return machines.map((m) => ({
    mac: m.machine,
    id: JSON.stringify([m.machine, m.host, m.user, m.port, m.fingerprint]),
    ...(['down', 'reconnecting'].includes(m.channel?.state ?? '') ? { say: 'offline' as const } : {}),
  }));
}

/** Reads a Mac's list: the read its settings pages use, of which only the two copies are kept. */
export async function readMac(core: Core, m: Mac): Promise<Mac> {
  if (m.say) return m;
  try {
    const r = (await readMachineSettings(core, m.mac)) as { settings?: { features?: Record<string, unknown> } };
    const { [COPY]: copy, [HINTS]: hints } = r.settings?.features ?? {};
    // A list over COPY_MAX is not told, but the hint letters beside it are.
    return copy === undefined && hints === undefined ? { ...m, say: 'empty' } : { ...m, copy: copy ?? null, hints };
  } catch (e) {
    const code = parseRefusalCode(rawError(e));
    return { ...m, say: code === 'offline' ? 'offline' : code === 'read_only_link' ? 'readonly' : code === 'unsupported_version' ? 'old' : 'unsure' };
  }
}

const CHORD = /^(Control\+)?(Alt\+)?(Shift\+)?(Meta\+)?(Key[A-Z]|Digit\d|Numpad(\d|Add|Subtract|Multiply|Divide|Decimal|Enter|Equal)|F([1-9]|1\d|2[0-4])|Arrow(Left|Right|Up|Down)|Intl(Backslash|Ro|Yen)|Space|Comma|Period|Slash|Equal|Minus|BracketLeft|BracketRight|Semicolon|Quote|Backquote|Backslash|Enter|Tab|Escape|Backspace|Delete|Home|End|PageUp|PageDown)$/;
const KEYS_MAX = 8;
/** Keys the app menu answers before the page (app/src-tauri/src/main.rs), and the command each runs; '' is the menu's own. */
const MENU: Record<string, string> = {
  ...Object.fromEntries(['Meta+KeyQ', 'Alt+Meta+KeyQ', 'Shift+Meta+KeyW', 'Meta+KeyR', 'Meta+KeyH', 'Meta+KeyM', 'Meta+KeyX', 'Meta+KeyC', 'Meta+KeyV', 'Meta+KeyA', 'Shift+Meta+KeyZ', 'Meta+KeyZ', 'Control+KeyZ', RESET_CHORD].map((k) => [k, ''])),
  'Meta+Comma': 'settings.open',
  'Meta+Digit0': 'zoom.reset',
  'Meta+Equal': 'zoom.in',
  'Meta+Minus': 'zoom.out',
  ...Object.fromEntries([1, 2, 3, 4, 5, 6, 7, 8, 9].map((n) => [`Meta+Digit${n}`, `session.jump.${n}`])),
};
/** The prefix pressed twice sends its byte to the session (chrome/useGlobalKeys.ts); these end, suspend or submit there. */
const SENDS = ['Control+KeyD', 'Control+KeyJ', 'Control+KeyM', 'Control+BracketLeft', 'Control+Backslash'];

function allowed(id: string, key: Binding): boolean {
  // The menu takes its keys after the prefix too, for its own command.
  if (key.startsWith('prefix ')) return id !== 'prefix' && !key.endsWith('Escape') && !Object.hasOwn(MENU, key.slice(7));
  if (Object.hasOwn(MENU, key) && MENU[key] !== id) return false;
  return (!risk(key) || /^(Shift\+)?F\d+$/.test(key)) && !(id === 'prefix' && SENDS.includes(key));
}

/** One command whose keys the press would change. `note`: whose change it is; `mine` only when the whole default comes back. */
export type MacRow = { id: string; ids: string[]; now: Binding[]; next: Binding[]; note: 'both' | 'mine' | null };
/** `set`: what the press stores. `stop`: why it cannot be used; `form`: a list that no honest window writes, `prefix`: no key left for it. */
export type Plan = { set: Bindings; now: Bindings; next: Bindings; rows: MacRow[]; skipped: number; stop: null | { why: 'form' | 'prefix' } | { why: 'key' | 'twice'; key: Binding } };

/** What the copy of another Mac would change here. `copy` is untrusted; `order` is the page's commands, in its order. Rows
 *  come from the two whole maps, so a key that moves, frees or clears anything here is on the screen before the press. */
export function plan(copy: unknown, own: Bindings, plugins: Bindings, order: string[]): Plan {
  const now = withPluginKeys(merge(own), plugins);
  const none: Plan = { set: own, now, next: now, rows: [], skipped: 0, stop: { why: 'form' } };
  if (!copy || typeof copy !== 'object' || Array.isArray(copy)) return none;
  // A command by its exact name in the closed table and with a row on this page; a stem such as `handoff` has none.
  const takes = (id: string) => id === 'prefix' || (Object.hasOwn(AREA, id) && order.includes(id));
  const taken: Bindings = {};
  let skipped = 0;
  for (const [id, keys] of Object.entries(copy)) {
    if (!takes(id)) skipped++;
    else if (!Array.isArray(keys) || keys.length > KEYS_MAX || !keys.every((k) => typeof k === 'string' && CHORD.test(k.replace(/^prefix /, '')))) return none;
    else taken[id] = [...new Set(keys as string[])];
  }
  const set = { ...Object.fromEntries(Object.entries(own).filter(([id]) => !takes(id))), ...taken };
  const next = withPluginKeys(merge(set), plugins);
  const prefix = next.prefix ?? [];
  const bad = Object.entries(taken).flatMap(([id, keys]) => keys.filter((k) => !allowed(id, k)))[0] ?? Object.values(next).flat().find((k) => prefix.some((p) => k === `prefix ${p}`));
  const twice = clashes(next)[0]?.split(': ')[0];
  const same = (a: Binding[] = [], b: Binding[] = []) => a.join() === b.join();
  const at = (id: string) => (id === 'prefix' ? -1 : (order.indexOf(id) + 1 || order.length + 1));
  const rows = [...new Set([...Object.keys(now), ...Object.keys(next)])]
    .filter((id) => !same(now[id], next[id]))
    .sort((a, b) => at(a) - at(b))
    .map((id): MacRow => {
      const mine = takes(id) && Object.hasOwn(own, id);
      return { id, ids: [id], now: now[id] ?? [], next: next[id] ?? [], note: !mine ? null : Object.hasOwn(taken, id) ? 'both' : same(next[id], DEFAULT_BINDINGS[id]) ? 'mine' : null };
    });
  return { set, now, next, rows, skipped, stop: bad ? { why: 'key', key: bad } : !prefix.length ? { why: 'prefix' } : twice ? { why: 'twice', key: twice } : null };
}

/** `set`: the letters and kind keys after the press. `both`: it replaces a choice of the user. `few`: the two parts leave
 *  too few letters together, so neither is taken. */
export type HintPlan = { set: HintKeys; both: boolean; few: boolean };
/** What the press would do to the hint letters, or null: none told, refused, or no difference. The letters and the kind
 *  keys count apart, and a default is no choice to put over one of the user. `copy` is untrusted. */
export function planHints(copy: unknown, own: HintKeys): HintPlan | null {
  const told = cleanHintKeys(copy);
  if (!told) return null;
  const part = <K extends keyof HintKeys>(k: K) => (samePart(told[k], DEFAULT_HINT_KEYS[k]) ? own[k] : told[k]);
  const set: HintKeys = { kinds: part('kinds'), alphabet: part('alphabet') };
  if (sameHints(set, own)) return null;
  const both = (['kinds', 'alphabet'] as const).some((k) => !samePart(set[k], own[k]) && !samePart(own[k], DEFAULT_HINT_KEYS[k]));
  return { set, both, few: !cleanHintKeys(set) };
}
/** Whether the user chose these hint letters. */
export const ownHints = (h: HintKeys) => !sameHints(h, DEFAULT_HINT_KEYS);
