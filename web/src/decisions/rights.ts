// The changes on the card for a file that holds rights in Nunchiro. The hook sends each one as "/place/in/the/file: value"
// (rights_files/change.rs): a letter outside ASCII, and a colon or a backslash in a key, stand there as their code.
import type { Item } from '../tree/decisions';

export interface RightsChange {
  name: string;
  /** Missing: the value was not there before, or is not there after. */
  from?: string;
  to?: string;
}

/** Null for a request that has another form: the card then shows it as every edit. */
export function rightsChanges(d: Item): RightsChange[] | null {
  if (d.outward !== 'rights') return null;
  let v: Record<string, unknown> | null = null;
  try {
    v = JSON.parse(d.text);
  } catch {
    return null;
  }
  const all = new Map<string, RightsChange>();
  for (const [key, side] of [['old_string', 'from'], ['new_string', 'to']] as const) {
    const text = v?.[key];
    if (typeof text !== 'string') return null;
    for (const line of text ? text.split('\n') : []) {
      const [, place, value] = /^((?:\/[^:]*)?): (.+)$/.exec(line) ?? [];
      if (value === undefined) return null;
      // No key can hold the sign between the names: it is outside ASCII.
      const name = place.split('/').slice(1).map((k) => k.replace(/~1/g, '/').replace(/~0/g, '~')).join(' › ');
      all.set(place, { ...all.get(place), name, [side]: value });
    }
  }
  return all.size ? [...all.values()] : null;
}
