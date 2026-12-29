// Choose items: which parts of the Inspector show, and in which order. Stored as names, and another version may have
// written the value: a name this one does not know is not shown, but every save writes it back where it was.
export const ITEMS = ['folder', 'editor', 'git', 'lineage', 'context', 'tools', 'schedules'] as const;
export type Item = (typeof ITEMS)[number];
export type Stored = { order?: unknown; off?: unknown };

export const known = (x: string): x is Item => (ITEMS as readonly string[]).includes(x);
const names = (v: unknown) => (Array.isArray(v) ? [...new Set(v.filter((x): x is string => typeof x === 'string'))] : []);

/** Every name, the unknown ones too. One that `order` lacks stands after the item before it in the default order. */
export function readItems(v: Stored): { order: string[]; off: string[] } {
  const order = names(v.order);
  ITEMS.forEach((id, i) => !order.includes(id) && order.splice(i ? order.indexOf(ITEMS[i - 1]) + 1 : 0, 0, id));
  return { order, off: names(v.off) };
}

/** `v` with a new order of all known items and the hidden ones among them. */
export function writeItems(v: Stored, items: readonly Item[], off: readonly Item[]): Stored {
  const was = readItems(v);
  const next = [...items];
  return { ...v, order: was.order.map((x) => (known(x) ? next.shift()! : x)), off: [...was.off.filter((x) => !known(x)), ...off] };
}
