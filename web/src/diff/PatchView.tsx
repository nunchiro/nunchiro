// One file's patch as table rows, unified or split (spec B3 Diff). Ticket 374: syntax colours from the Files viewer's
// highlighter, and notes on changed lines, which stay here until the bar of the Diff adds them to the message.
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { useFreeNotes } from '../chat/contextRefs';
import type { Span } from '../files/highlight';
import type { T } from '../i18n';
import type { Patch } from './Diff';
import { NoteItem } from './NoteCards';
import { closeFields, findNote, lineNo, noteAt, sideWord, type FoundNote, type Note } from './notes';
import { useQuoteLines, type QuoteCell } from './quoteLines';
import { Icon } from '../icons/Icon';
import { mergeFullFileWithPatch } from './fullFile';
import { collapseUnchanged, hideWhitespace, parsePatch, splitRows, type DiffLine } from './patch';
import { ErrorDetails, plainError } from '../errors';

// Carriage returns stay visible, so a CRLF line ending reads as a change.
const show = (t: string) => t.replace(/\r/g, '␍');

/** Spans per line number for one side of the patch, or null until the highlighter answers. */
type Colours = { old: Map<number, Span[]>; new: Map<number, Span[]> };

/** One side's lines as one text, its spans cut back into lines by offset (shiki tokens never cross a line). */
function sideSpans(lines: DiffLine[], spans: Span[], num: 'oldNumber' | 'newNumber'): Map<number, Span[]> {
  const out = new Map<number, Span[]>();
  let j = 0;
  let start = 0;
  for (const l of lines) {
    const end = start + l.text.length;
    const mine: Span[] = [];
    while (j < spans.length && spans[j].from < end) {
      const s = spans[j++];
      if (s.from >= start) mine.push({ ...s, from: s.from - start, to: Math.min(s.to, end) - start });
    }
    if (mine.length) out.set(l[num]!, mine);
    start = end + 1; // the joining newline
  }
  return out;
}

/** shortcut: each side is highlighted as its hunks joined, so a string or comment opened in an unshown line colours the
 *  rest wrongly (colours only, never an error); upgrade by highlighting the whole old and new files if it shows up. */
function useColours(parsed: DiffLine[], name: string): Colours | null {
  const [got, setGot] = useState<{ parsed: DiffLine[]; colours: Colours } | null>(null);
  useEffect(() => {
    if (!parsed.length) return;
    let live = true;
    const olds = parsed.filter((l) => l.kind === 'del' || l.kind === 'context');
    const news = parsed.filter((l) => l.kind === 'add' || l.kind === 'context');
    void import('../files/highlight')
      .then(({ highlight }) => Promise.all([highlight(olds.map((l) => l.text).join('\n'), name), highlight(news.map((l) => l.text).join('\n'), name)]))
      .then(([o, n]) => live && setGot({ parsed, colours: { old: sideSpans(olds, o, 'oldNumber'), new: sideSpans(news, n, 'newNumber') } }))
      .catch(() => {}); // Plain text stays readable when a grammar fails to load.
    return () => {
      live = false;
    };
  }, [parsed, name]);
  return got?.parsed === parsed ? got.colours : null;
}

/** A changed line's note target: the line number Orca's format names (new, else old). */
const lineOf = (l: DiffLine) => l.newNumber ?? l.oldNumber!;

/** `open(line)` opens the file at that line (a removed line: the next line that has one). `notable` false (a shell, which
 *  has no composer): the note button shows disabled. `branch`: the patch is of the Branch scope. `quoteLines` puts a line or
 *  a range of the new file in the composer as a context chip; without it no line offers one. */
export function PatchView({ session, branch, patch, error, mode, ws, wrap, collapse, t, open, notable, quoteLines, fullText }: { session: string; branch: boolean; patch: Patch | null; error: string; mode: 'unified' | 'split'; ws: boolean; wrap: boolean; collapse: boolean; t: T; open?: (line?: number) => void; notable: boolean; quoteLines?: (from: number, to: number) => void; fullText?: string | null }) {
  const parsed = useMemo(() => (patch?.patch ? parsePatch(patch.patch) : []), [patch]);
  const fullMode = fullText !== undefined && fullText !== null;
  const sourceLines = useMemo(() => (fullMode ? mergeFullFileWithPatch(fullText, parsed) : parsed), [fullMode, fullText, parsed]);
  const colours = useColours(sourceLines, patch?.path ?? '');
  const notes = useFreeNotes(session);
  const [draft, setDraft] = useState<Note | null>(null); // the new note with an open field
  const placed = useMemo(() => {
    const mine = notes.filter((n) => n.path === patch?.path);
    return (draft && !mine.some((n) => n.id === draft.id) ? [...mine, draft] : mine).map((note) => ({ note, at: findNote(note, parsed) }));
  }, [notes, draft, patch, parsed]);
  // Folds opened with "Show N lines", by the first hidden line's old number; a new patch or whitespace choice folds again.
  const from = `${patch?.path}\u0000${patch?.patch}\u0000${ws}\u0000${fullMode}`;
  const [shown, setShown] = useState<{ from: string; open: Set<number | null> }>({ from: '', open: new Set() });
  const q = useQuoteLines(quoteLines, from, t);
  const opened = useMemo(() => (shown.from === from ? shown.open : new Set<number | null>()), [shown, from]);
  const visible = useMemo(() => (ws ? hideWhitespace(sourceLines, t('diffopt.wsOnly')) : sourceLines), [sourceLines, ws, t]);
  const lines = useMemo(
    () => (collapse && !fullMode ? collapseUnchanged(visible).flatMap((l) => (l.kind === 'fold' && opened.has(l.oldNumber) ? l.hidden! : [l])) : visible),
    [visible, collapse, fullMode, opened],
  );
  // hideWhitespace turns one removed and one added line into context, so each hidden change is one removal fewer.
  const removals = (ls: DiffLine[]) => ls.filter((l) => l.kind === 'del').length;
  const wsHidden = removals(sourceLines) - removals(visible);
  const span = mode === 'unified' ? 3 : 4;
  const foldRow = (l: DiffLine, key: number) => (
    <tr key={key} className="fold">
      <td colSpan={span}>
        <button type="button" className="dfold" onClick={() => setShown({ from, open: new Set(opened).add(l.oldNumber) })}>
          {t(l.hidden!.length === 1 ? 'diffopt.show.one' : 'diffopt.show.other', { n: l.hidden!.length })}
        </button>
      </td>
    </tr>
  );
  const spansOf = (l: DiffLine | null) => (!l || !colours ? undefined : l.kind === 'del' ? colours.old.get(l.oldNumber!) : colours.new.get(l.newNumber!));
  // Q9 ko-J20-3: a noted line that hide-whitespace turns into context keeps both numbers, so its note stays there.
  const isAt = ({ note: { side }, at }: FoundNote, old: DiffLine | null, now: DiffLine | null) => {
    const l = side === 'old' ? old : now;
    return !!l && !!at && lineNo(l, side) === lineNo(at, side);
  };
  /** The note button on a changed line: in its number cell, shown on row hover or keyboard focus. */
  const plus = (l: DiffLine | null) =>
    l && (l.kind === 'add' || l.kind === 'del') ? (
      <button
        type="button"
        className="dplus"
        aria-label={t('diffview.note', { n: lineOf(l) }) + sideWord(t, l.kind === 'del' ? 'old' : 'new')}
        data-pen={`${patch?.path}:${l.kind === 'del' ? 'old' : 'new'}:${lineOf(l)}`}
        aria-disabled={notable ? undefined : 'true'}
        data-tip={notable ? undefined : t('diffview.noteOff')}
        onClick={() => notable && patch && (closeFields(), setDraft(noteAt(parsed, l, patch.path, branch)))}
      >
        <span>
          <Icon name="pencil" size={10} />
        </span>
      </button>
    ) : null;
  // Q9 ko-J20-2: keyed by the note (not by row index), so a refresh that shifts rows keeps an open field and its input.
  const noteRows = (old: DiffLine | null, now: DiffLine | null) =>
    placed.filter((p) => isAt(p, old, now)).map(({ note, at }) => (
      <tr key={`note-${note.id}`} className="dnoterow">
        <td colSpan={span}>
          <NoteItem session={session} note={note} n={lineNo(at!, note.side)!} onClose={note.id === draft?.id ? () => setDraft((d) => (d?.id === note.id ? null : d)) : undefined} t={t} />
        </td>
      </tr>
    ));
  // Above the lines: a changed line, or one that this view (a fold, the other scope) does not show. A new note whose line
  // is gone is not drawn, so its field closes and keeps the words.
  const top = placed.filter((p) => p.note !== draft && !lines.some((l) => isAt(p, l, l)));
  const above = top.length > 0 && (
    <div className="dgone">
      {top.map(({ note, at }) => (
        <NoteItem key={note.id} session={session} note={note} n={at ? lineNo(at, note.side)! : undefined} top={at || note.branch !== branch ? 'hidden' : 'changed'} t={t} />
      ))}
    </div>
  );
  if (error)
    return (
      <div className="empty dstate">
        {t('mw.diff.cannot', { error: plainError(t, error) })}
        <ErrorDetails t={t} details={error} />
      </div>
    );
  if (!patch) return <div className="empty dstate">{t('mw.diff.loading')}</div>;
  const none = patch.binary ? 'mw.diff.binaryFile' : patch.too_large ? 'mw.diff.tooLarge' : !lines.length ? 'mw.diff.noLines' : null;
  if (none) return <>{above}<div className="empty dstate">{t(none)}</div></>;
  return (
    <div className="dcode" ref={q.ref}>
      {above}
      <table className={`dl dl-${mode}${wrap ? ' wrap' : ''}`}>
        {/* A fixed split layout takes column widths from here, not from a full-width hunk row. */}
        {mode === 'split' && (
          <colgroup>
            <col className="n" />
            <col />
            <col className="n" />
            <col />
          </colgroup>
        )}
        <tbody>
          {wsHidden > 0 && (
            <tr className="note">
              <td colSpan={span}>{t(wsHidden === 1 ? 'diffopt.wsHidden.one' : 'diffopt.wsHidden.other', { n: wsHidden })}</td>
            </tr>
          )}
          {mode === 'unified'
            ? lines.flatMap((l, i) => {
                const c = q.cell(l.newNumber);
                return l.kind === 'fold' ? [foldRow(l, i)] : [
                <tr key={i} className={c.picked ? `${l.kind} qsel` : l.kind} onDoubleClick={open && l.kind !== 'hunk' && l.kind !== 'note' ? () => open(lines.slice(i).find((x) => x.newNumber !== null)?.newNumber ?? undefined) : undefined}>
                  {l.kind === 'hunk' || l.kind === 'note' ? (
                    <td colSpan={3}>{l.text}</td>
                  ) : (
                    <>
                      <td className="n" data-qline={c.at}>
                        {plus(l)}
                        {l.oldNumber ?? ''}
                      </td>
                      <td className="n" data-qline={c.at}>{l.newNumber ?? ''}</td>
                      <Code line={l} spans={spansOf(l)} quote={c} t={t} />
                    </>
                  )}
                </tr>,
                ...noteRows(l, l),
              ];
              })
            : splitRows(lines).flatMap((r, i) => {
                const c = q.cell(r.right?.newNumber);
                const picked = c.picked ? ' qsel' : '';
                return r.left?.kind === 'fold' ? [foldRow(r.left, i)] : r.left && r.left === r.right && (r.left.kind === 'hunk' || r.left.kind === 'note') ? [
                  <tr key={i} className={r.left.kind}>
                    <td colSpan={4}>{r.left.text}</td>
                  </tr>,
                ] : [
                  <tr key={i} onDoubleClick={open ? () => open(r.right?.newNumber ?? r.left?.newNumber ?? undefined) : undefined}>
                    <td className={`n ${r.left?.kind ?? 'gap'}`}>
                      {plus(r.left)}
                      {r.left?.oldNumber ?? ''}
                    </td>
                    <Code line={r.left} spans={spansOf(r.left)} side t={t} />
                    <td className={`n ${r.right?.kind ?? 'gap'}${picked}`} data-qline={c.at}>
                      {r.right !== r.left && plus(r.right)}
                      {r.right?.newNumber ?? ''}
                    </td>
                    <Code line={r.right} spans={spansOf(r.right)} side quote={c} t={t} />
                  </tr>,
                  ...noteRows(r.left, r.right),
                ];
              })}
        </tbody>
      </table>
    </div>
  );
}

function Code({ line, spans, side, quote, t }: { line: DiffLine | null; spans?: Span[]; side?: boolean; quote?: QuoteCell; t: T }) {
  if (!line) return <td className="c gap" />;
  const sign = line.kind === 'add' ? '+' : line.kind === 'del' ? '−' : ' ';
  const text = line.text;
  const parts: ReactNode[] = [];
  let at = 0;
  for (const s of spans ?? []) {
    if (s.from > at) parts.push(show(text.slice(at, s.from)));
    parts.push(
      <span key={s.from} className="sh" style={{ color: s.color }}>
        {show(text.slice(s.from, s.to))}
      </span>,
    );
    at = s.to;
  }
  parts.push(show(text.slice(at)));
  return (
    <td className={`c ${side ? line.kind : ''}${side && quote?.picked ? ' qsel' : ''}`} data-qline={quote?.at}>
      {quote?.plus}
      <span className="sign" aria-label={line.kind === 'add' ? t('mw.diff.added') : line.kind === 'del' ? t('mw.diff.removed') : undefined}>
        {sign}
      </span>
      {parts}
      {quote?.action}
    </td>
  );
}
