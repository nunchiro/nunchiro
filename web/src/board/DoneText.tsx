// The card detail's "What was done": an agent's note as readable blocks (paragraphs, numbered and bulleted items, code).
// The text is an agent's, so it only ever becomes React text nodes, and every pattern here stays linear in its length.
import { Fragment, type ReactNode } from 'react';
import { unmark } from './tasks';

/** Text between code spans, or a code span. */
export type Span = { text: string; code?: true };
export type Item = { mark: string; spans: Span[] };
export type Block = { kind: 'p'; spans: Span[] } | { kind: 'ol' | 'ul'; items: Item[] };

// A code span is set aside as OPEN<index>CLOSE while the line is split and its marks come off, so `a 2. b` or `__init__`
// in code is never read as a list or bold. Both are private-use characters; any in the note itself are dropped first.
const OPEN = '\uE000';
const CLOSE = '\uE001';

/** A line as its numbered items, and the words before the first: "Done: 1. a 2. b". The numbers must count up by one; a
 *  list inside a line starts at 1 and has two items or more, so "in version 1. Then" stays a sentence. */
function numbered(line: string): { lead: string; items: [mark: string, text: string][] } | null {
  const hits: { at: number; n: number; mark: string }[] = [];
  for (const m of line.matchAll(/(^|\s)(\d{1,3})([.)])(?=\s)/g)) {
    const at = m.index + m[1].length;
    const n = Number(m[2]);
    if (hits.length ? n === hits[hits.length - 1].n + 1 : n === 1 || !line.slice(0, at).trim()) hits.push({ at, n, mark: m[2] + m[3] });
  }
  if (!hits.length) return null;
  const lead = line.slice(0, hits[0].at).trim();
  if (lead && hits.length < 2) return null;
  return { lead, items: hits.map((h, i) => [h.mark, line.slice(h.at + h.mark.length, hits[i + 1]?.at).trim()]) };
}

/** A line as its bullets: "- a" or "* a" at its start, "• a" anywhere. */
function bulleted(line: string): { lead: string; items: [mark: string, text: string][] } | null {
  const own = /^\s*[-*]\s+(?=\S)/.exec(line);
  if (own) return { lead: '', items: [['', line.slice(own[0].length).trim()]] };
  if (!line.includes('•')) return null;
  const [lead, ...items] = line.split('•').map((s) => s.trim());
  return { lead, items: items.filter(Boolean).map((s) => ['', s]) };
}

export function blocksOf(note: string): Block[] {
  const codes: string[] = [];
  const text = note
    .replace(/[\uE000\uE001]/g, '')
    .replace(/\r\n?/g, '\n')
    .replace(/`([^`\n]+)`/g, (_, code: string) => `${OPEN}${codes.push(code) - 1}${CLOSE}`);
  const spans = (s: string): Span[] =>
    unmark(s)
      .split(/\uE000(\d+)\uE001/)
      .map((part, i): Span => (i % 2 ? { text: codes[Number(part)], code: true } : { text: part }))
      .filter((x) => x.text);
  const raw: ({ kind: 'p'; lines: string[] } | { kind: 'ol' | 'ul'; items: [mark: string, text: string][] })[] = [];
  let open = false; // the line above belongs to the last block: no blank line since
  for (const line of text.split('\n')) {
    const last = raw.at(-1);
    if (!line.trim()) {
      open = false;
      continue;
    }
    const num = numbered(line);
    const list = num ?? bulleted(line);
    if (list) {
      const kind = num ? 'ol' : 'ul';
      if (list.lead) raw.push({ kind: 'p', lines: [list.lead] });
      if (!list.lead && last?.kind === kind) {
        for (const item of list.items) last.items.push(item); // no spread: a long note would overflow the stack
      } else if (list.items.length) raw.push({ kind, items: list.items });
    } else if (open && last?.kind === 'p') last.lines.push(line.trim());
    else if (open && last && last.kind !== 'p' && /^\s/.test(line)) last.items.at(-1)![1] += `\n${line.trim()}`; // a wrapped item
    else raw.push({ kind: 'p', lines: [line.trim()] });
    open = true;
  }
  return raw.map((b) => (b.kind === 'p' ? { kind: 'p', spans: spans(b.lines.join('\n')) } : { kind: b.kind, items: b.items.map(([mark, s]) => ({ mark, spans: spans(s) })) }));
}

const inline = (spans: Span[]): ReactNode => spans.map((s, i) => (s.code ? <code key={i}>{s.text}</code> : <Fragment key={i}>{s.text}</Fragment>));

/** `role="list"`: the numbers are the note's own words (they copy with it), and WebKit drops an unstyled list's role. */
export function DoneText({ text }: { text: string }) {
  return (
    <div className="wd-text">
      {blocksOf(text).map((b, i) =>
        b.kind === 'p' ? (
          <p key={i}>{inline(b.spans)}</p>
        ) : b.kind === 'ol' ? (
          <ol key={i} role="list">
            {b.items.map((it, j) => (
              <li key={j}>
                <span className="wd-n">{it.mark}</span> <span>{inline(it.spans)}</span>
              </li>
            ))}
          </ol>
        ) : (
          <ul key={i}>
            {b.items.map((it, j) => (
              <li key={j}>{inline(it.spans)}</li>
            ))}
          </ul>
        ),
      )}
    </div>
  );
}
