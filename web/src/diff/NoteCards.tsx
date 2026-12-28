// The notes of the Diff on screen: a card or its field, and the bar that adds them all to the message.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { CoreClient } from '../api';
import { useAddNotes } from '../chat/quote';
import { freeNotes } from '../chat/contextRefs';
import { lineError, plainError } from '../errors';
import type { T } from '../i18n';
import { imeKey } from '../keys';
import { PLAIN } from '../plainText';
import { askDiff, type DiffList, type Patch } from './Diff';
import { changeNotes, closeFields, findNote, KEEP, keepWords, sideWord, unsaved, type FoundNote, type Note } from './notes';
import { parsePatch } from './patch';
import { listState } from './state';

let back = 0;
/** The pencil of the note's line, else the card's own Edit; not when the user is already in another place, as in the next
 *  note's field: the timer may run late, and only the last one counts. */
const refocus = (note: Note, n: number) => {
  window.clearTimeout(back);
  back = window.setTimeout(() => document.activeElement === document.body && (document.querySelector<HTMLElement>(`.diff [data-pen="${CSS.escape(`${note.path}:${note.side}:${n}`)}"]`) ?? document.querySelector<HTMLElement>(`[data-note="${note.id}"] button`))?.focus(), 0);
};

/** `n`: the line's number now. `top`: the note stands above the lines, as its line changed or this view hides it; `file`: with
 *  its path, as the file is not in the Diff. `onClose`: a new note, which opens as a field. */
export function NoteItem({ session, note, n = note.n, top, file, onClose, t }: { session: string; note: Note; n?: number; top?: 'changed' | 'hidden'; file?: boolean; onClose?: () => void; t: T }) {
  const [editing, setEditing] = useState(!!onClose);
  const label = t('diffview.noteField', { path: note.path, n }) + sideWord(t, note.side);
  const close = () => (setEditing(false), onClose?.());
  if (editing) return <NoteField session={session} id={note.id} label={label} hint={t('diffview.noteHint')} words={note.words} onKeep={(words, from) => keepWords(session, { ...note, words }, from)} onClose={close} onDone={() => refocus(note, n)} />;
  return (
    <div className="notecard" role="group" aria-label={label} data-note={note.id}>
      <span>
        {top && (
          <em>
            {file && <b>{note.path} </b>}
            {top === 'hidden' ? label : t('diffview.noteChanged', { n: note.n })} {top === 'changed' && <code className="mono">{note.text.trim()}</code>}
          </em>
        )}
        {note.words}
      </span>
      <button type="button" onClick={() => (closeFields(), setEditing(true))}>
        {t('machines.edit')}
      </button>
      <button
        type="button"
        data-del=""
        aria-label={t('diffview.noteDelete')}
        onClick={(e) => {
          const dels = [...(e.currentTarget.closest('.diff')?.querySelectorAll<HTMLElement>('[data-del]') ?? [])];
          const next = dels[dels.indexOf(e.currentTarget) + 1];
          if (next) next.focus();
          else refocus(note, n);
          changeNotes(session, (now) => now.filter((x) => x.id !== note.id));
        }}
      >
        ×
      </button>
    </div>
  );
}

/** The inline note input (form behaviour after T3 Code DiffCommentAnnotation.tsx:16-30 and commentSubmitShortcut.ts,
 *  MIT): focused on open; Enter or Cmd/Ctrl+Enter keeps a non-empty note, Esc cancels. Words that go away without Esc (the
 *  field scrolls out, the session changes, a reload) are kept too. `from`: the words it opened with; only others are typed. */
function NoteField({ session, id, label, hint, words, onKeep, onClose, onDone }: { session: string; id: string; label: string; hint: string; words: string; onKeep: (words: string, from: string) => void; onClose: () => void; onDone: () => void }) {
  const from = useRef(words).current;
  const typed = useRef(from);
  const end = (keep: boolean) => {
    const now = typed.current.trim();
    typed.current = from; // once only: closing takes the field away, which ends here again
    if (keep && now && now !== from) onKeep(now, from);
    onClose();
  };
  const last = useRef(end);
  last.current = end;
  useEffect(() => {
    const keep = (e?: Event) => {
      const only = (e as CustomEvent<string | undefined> | undefined)?.detail;
      if (!only || only === session) last.current(true);
    };
    const stop = new AbortController();
    for (const type of [KEEP, 'pagehide']) window.addEventListener(type, keep, stop);
    return () => (stop.abort(), keep());
  }, []);
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation()); // a Korean or Japanese syllable still being composed
    if (e.key !== 'Escape' && e.key !== 'Enter') return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Enter' && !typed.current.trim()) return;
    end(e.key === 'Enter');
    onDone();
  };
  return (
    <div className="dnotebox" data-field={id}>
      <input {...PLAIN} className="fld" type="text" aria-label={label} autoFocus maxLength={2000} defaultValue={words} onChange={(e) => (typed.current = e.target.value)} onKeyDown={onKey} />
      <p>{hint}</p>
    </div>
  );
}

/** Each note with its line of now, read again from the files, in the order of the Diff; a changed line comes first in its file. */
async function readNotes(core: CoreClient, session: string, machine: string | undefined, notes: Note[], t: T) {
  const out: (FoundNote & { file: number })[] = [];
  for (const branch of [false, true]) {
    const mine = notes.filter((n) => n.branch === branch);
    if (!mine.length) continue;
    const list = await askDiff<DiffList>(core, machine, 'diff_list', session, branch, { fresh: true });
    if (!list.base || list.base_missing) throw new Error(listState(session, list, '', t)!);
    for (const path of new Set(mine.map((n) => n.path))) {
      const file = list.files.findIndex((f) => f.path === path);
      const got = file < 0 && !list.truncated ? null : await askDiff<Patch>(core, machine, 'diff_file', session, branch, { path });
      const lines = parsePatch(got?.patch ?? '');
      out.push(...mine.filter((n) => n.path === path).map((note) => ({ note, at: findNote(note, lines), file })));
    }
  }
  const line = ({ at }: FoundNote) => at?.newNumber ?? at?.oldNumber ?? 0;
  return out.sort((a, b) => a.file - b.file || line(a) - line(b));
}

/** `key` it by session: a read that ends after a switch adds nothing. */
export function NotesBar({ core, session, machine, notes, t }: { core: CoreClient; session: string; machine?: string; notes: Note[]; t: T }) {
  const add = useAddNotes(session);
  const [error, setError] = useState('');
  const live = useRef(true);
  const busy = useRef(false);
  useEffect(() => ((live.current = true), () => void (live.current = false)), []);
  if (!notes.length) return null;
  const press = async () => {
    if (!add || busy.current) return;
    busy.current = true;
    closeFields();
    const at = document.activeElement;
    try {
      const found = await readNotes(core, session, machine, freeNotes(session), t);
      // Edited or deleted while the files were read. One that is open in its field stays there.
      const now = freeNotes(session).filter((n) => !document.querySelector(`[data-field="${n.id}"]`));
      if (live.current) add(found.flatMap((x) => now.filter((n) => n.id === x.note.id).map((n) => ({ ...x, note: n }))), document.activeElement === at);
      setError('');
    } catch (e) {
      setError(plainError(t, e));
    } finally {
      busy.current = false;
    }
  };
  const count = t(notes.length === 1 ? 'diffview.notes.one' : 'diffview.notes.other', { n: notes.length });
  return (
    <div className="dnbar" role="region" aria-label={count}>
      <b>{count}</b>
      {!!unsaved && <span role="alert">{t('err.note.notSaved', { error: lineError(t, unsaved) })}</span>}
      {error && <span role="alert">{t('diff.state.error', { error })}</span>}
      <button type="button" className="btn sm" onClick={() => (closeFields(), changeNotes(session, (now) => now.filter((n) => !freeNotes(session).some((x) => x.id === n.id))))}>
        {t('hands.vault.wipe')}
      </button>
      <button type="button" className="btn p sm" aria-disabled={add ? undefined : 'true'} data-tip={add ? undefined : t('diffview.noteOff')} onClick={() => void press()}>
        {t('diffview.notesAdd')}
      </button>
    </div>
  );
}
