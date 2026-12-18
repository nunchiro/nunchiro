// The chat turn rail's pure half: the turns of a transcript's rows, and which slice of them the rail draws.
import type { Row } from './model';
import { plain } from './pending';

export interface Turn {
  /** Index of the turn's first row in the list the chat draws. */
  index: number;
  key: number;
  /** Empty for a message that holds only images. */
  prompt: string;
  /** Empty until the agent has answered. */
  reply: string;
  needsYou: boolean;
}

/** Longer than any preview shows, and short enough that a long reply costs nothing to clean. */
const CUT = 1000;
const line = (s: string) => s.replace(/\s+/g, ' ').trim().slice(0, 300);

/** A reply's words without their Markdown marks. Underscores and asterisks inside a word or between numbers stay. */
export function snippet(markdown: string): string {
  return line(
    plain(markdown.slice(0, CUT))
      .replace(/^\s*(```|~~~)[\s\S]*?(^\s*\1[^\n]*$|(?![\s\S]))/gm, ' ')
      .replace(/^\s*\|?(\s*:?-{3,}:?\s*\|)+\s*(:?-{3,}:?)?\s*$/gm, ' ')
      .replace(/^\s*\|(.*)\|\s*$/gm, (_, cells: string) => cells.replace(/\|/g, ' '))
      .replace(/^\s{0,3}(#{1,6}\s+|>\s?|[-*+]\s+(\[[ xX]\]\s+)?|\d+[.)]\s+)/gm, '')
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/\*\*|~~|`/g, '')
      .replace(/(^|[^\w*])(\*|__|_)(?!\s)([^\n]*?[^\s])\2(?![\w*])/g, '$1$3'),
  );
}

/** One turn per message the user sent. A turn waits on the user when one of its cards can be answered (`cards`, by tool
 *  call), and the last turn does while the session asks (`asks`): the card above the composer is that turn's. */
export function turnsOf(rows: Row[], asks: boolean, cards: ReadonlyMap<string, unknown> = new Map()): Turn[] {
  const out: Turn[] = [];
  let answering = false;
  rows.forEach((r, index) => {
    if (r.kind === 'user' || (r.kind === 'image' && r.role === 'user')) {
      out.push({ index, key: r.key, prompt: r.kind === 'user' ? line(plain(r.text.slice(0, CUT))) : '', reply: '', needsYou: false });
      answering = true;
      return;
    }
    const turn = out.at(-1);
    if (!turn) return;
    // What follows an automatic wake answers the wake, not the message before it.
    if (r.kind === 'wakes') answering = false;
    if (r.kind === 'diff' && r.tool && cards.has(r.tool.use.tool_id)) turn.needsYou = true;
    if (answering && (r.kind === 'final' || (r.kind === 'assistant' && !r.note))) turn.reply = r.text;
  });
  // Cleaned once a turn, not once a message: an agent's long turn holds hundreds.
  for (const turn of out) turn.reply = snippet(turn.reply);
  if (asks && out.length) out[out.length - 1].needsYou = true;
  return out;
}

/** How many ticks a pane of this height holds. A tall pane may take a few more than the usual 28. */
export const windowSize = (paneHeight: number) => Math.min(paneHeight >= 1000 ? 32 : 28, Math.max(12, Math.floor((paneHeight - 140) / 6)));

/** The first turn of the drawn slice: centred on the active one, held inside both ends. */
export const windowStart = (total: number, size: number, active: number) => Math.max(0, Math.min(active - Math.floor(size / 2), total - size));

/** The held slice after an arrow press from turn `from` to turn `to`. A slice still centred on `from` moves as the
 *  centred one does; one that a click left off centre moves one turn a press. Either way it draws `to`. */
export function heldStart(total: number, size: number, held: number, from: number, to: number) {
  const start = held === windowStart(total, size, from) ? windowStart(total, size, to) : held + to - from;
  return Math.max(0, Math.min(total - size, to, Math.max(start, to - size + 1)));
}
