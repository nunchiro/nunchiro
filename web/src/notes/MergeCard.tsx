// Keep the selected lessons as notes before approving the exact revision on the card.
import { PLAIN } from '../plainText';
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import { Icon } from '../icons/Icon';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { DENY_NOTE_MAX, type Answer } from '../queue/answer';
import { Select } from '../settings/shell/Row';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision, Lesson } from '../types';
import { areaOf, noteOp, scopeWords, type Scope, type ScopeKind } from './notes';
import { Avatar, hue } from '../lead/LeadHead';
import type { Seat } from '../lead/tasks';
import './notes.css';

type Review = { revision: string; pass: boolean; lead?: boolean; name: string };

/** `who`: the name of the lead that asks (look v15 B: the card named only the task's seats). */
export function MergeCard({ d, core, onAnswer, t, who }: { d: Decision; core: CoreClient; onAnswer: OnAnswer; t: T; who?: string }) {
  const ask = d.owner?.type === 'merge' ? d.owner : null;
  // What the user chose, by the lesson's id: the list is what waits now. One on the task has its place, which stays.
  const [kinds, setKinds] = useState<Record<string, ScopeKind>>({});
  const [dropped, setDropped] = useState<Record<string, boolean>>({});
  // A yes refused after its notes were kept is tried again without keeping them twice.
  const [kept, setKept] = useState<Set<string>>(new Set());
  const [review, setReview] = useState<Review | null>(null);
  const [seats, setSeats] = useState<Seat[]>([]);
  const [why, setWhy] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // While the notes are kept one by one, the card stays as the user pressed it.
  const shown = useRef<Lesson[]>([]);
  if (!busy) shown.current = ask?.learned ?? [];
  const learned = shown.current.map((l, at) => ({ ...l, at, key: l.id ?? `${at}`, kind: kinds[l.id ?? at] ?? 'project' }));
  // The key of the buttons that answer for this list: another list makes new buttons, so a press that began on the old
  // one does nothing.
  const list = learned.map((l) => l.key).join(' ');
  const [err, setErr] = useState('');
  useEffect(() => {
    if (!ask) return;
    core.request({ op: 'task', operation: 'show', id: ask.task, project: ask.place }).then(
      (r) => {
        const task = (r as { tasks?: { review?: Review; seats?: Seat[] }[] }).tasks?.[0];
        setReview(task?.review ?? null);
        setSeats(task?.seats ?? []);
      },
      () => {}, // the card stands without the reviewer's name
    );
  }, [core, ask?.task, ask?.place]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!ask) return null;

  const scopeOf = (l: (typeof learned)[number]): Scope => {
    if (l.kind === 'me') return { kind: 'me' };
    if (l.kind === 'role') return { kind: 'role', role: l.role };
    return { kind: 'project', project: ask.place, area: areaOf(l.cites) };
  };
  const keeping = learned.filter((l) => !dropped[l.key]);
  const send = async (a: Answer, notes: typeof learned) => {
    setErr('');
    setBusy(true);
    try {
      for (const l of notes.filter((l) => !kept.has(l.key))) {
        const which = l.id ? { id: l.id } : { task: ask.task, card: d.id, lesson: l.at };
        await noteOp(core, { operation: 'keep', ...which, scope: scopeOf(l) });
        setKept((k) => new Set(k).add(l.key));
      }
      await onAnswer(d, a, a.type === 'allow_once');
    } catch (e) {
      setErr(rawError(e));
      setBusy(false);
    }
  };
  const short = ask.revision.slice(0, 7);
  const warning = 'Not reviewed. Not verified. ';
  const manual = ask.reason === 'manual' || (!ask.reason && ask.title.startsWith(warning));
  const proved = ask.reason === 'proved' || ask.reason?.startsWith('proved_');
  const by = review?.pass && !review.lead && review.revision === ask.revision ? review.name : '';
  const caption = manual ? t('notes.merge.manual', { rev: short })
    : proved ? t('notes.merge.verified', { rev: short })
    : by ? t('notes.merge.reviewedBy', { rev: short, name: plain(by) })
    : t('notes.merge.reviewed', { rev: short });
  const title = t('notes.merge.title', { title: plain(manual && ask.title.startsWith(warning) ? ask.title.slice(warning.length) : ask.title) });
  const route = ask.reason?.replace(/^proved_/, '');
  const yes = learned.length && keeping.length ? t(keeping.length === 1 ? 'notes.merge.keep.one' : 'notes.merge.keep.other', { n: keeping.length }) : t('notes.merge.merge');
  return (
    <div className="deccard hosted mcard" role="group" aria-label={title} data-item={d.id}>
      <div className="mc-head">
        {seats.length > 0 && (
          <span className="lead-stack">
            {[...new Map(seats.map((s) => [s.role, s])).values()].map((s) => (
              <Avatar key={s.session} letter={s.role} label={s.name} c={hue(s.session)} face={null} small />
            ))}
          </span>
        )}
        <b>{title}</b>
        <span className="mc-meta">{who && `${plain(who)} · `}{caption}</span>
      </div>
      {/* "Into main: ask me" is off, yet the card is here: the place has no judge, or it lost its host. The card says so. */}
      {route === 'no_judge' && <p className="dc-hint">{t('notes.merge.noJudge')}</p>}
      {route === 'host_gone' && <p className="dc-hint">{t('notes.merge.hostGone')}</p>}
      {learned.length > 0 && (
        <div className="mc-learned">
          <h4>{t('notes.merge.learned', { count: learned.length })}</h4>
          {learned.map((l) => {
            const area = areaOf(l.cites);
            return (
              <div key={l.key} className="mc-lesson" data-dropped={dropped[l.key] || undefined}>
                <div className="mc-words">
                  <p>{plain(l.text)}</p>
                  <small>
                    {t('notes.merge.from', { name: plain(l.name) })}
                    {l.cites && ` · ${t('notes.cites', { file: plain(l.cites) })}`}
                  </small>
                </div>
                {/* Look 1117 v11 B N11-S3-4: a closed choice; the three scopes stacked in the narrow sidebar read as an open menu. */}
                <Select label={t('notes.scope.label')} value={l.kind} onChange={(v) => setKinds((k) => ({ ...k, [l.key]: v as ScopeKind }))}>
                  <option value="project">{area ? t('notes.scope.projectArea', { project: t('notes.scope.project'), area: `${area}/` }) : t('notes.scope.project')}</option>
                  <option value="role">{scopeWords(t, { kind: 'role', role: l.role })}</option>
                  <option value="me">{t('notes.scope.me')}</option>
                </Select>
                <button type="button" className="btn mc-drop" aria-pressed={!!dropped[l.key]} aria-label={t(dropped[l.key] ? 'notes.merge.undrop' : 'notes.merge.drop', { text: plain(l.text) })} disabled={busy || kept.has(l.key)} onClick={() => setDropped((x) => ({ ...x, [l.key]: !x[l.key] }))}>
                  {dropped[l.key] ? <StrokeIcon name="undo" size={14} /> : <Icon name="x" size={14} />}
                </button>
              </div>
            );
          })}
        </div>
      )}
      <ErrorLine t={t} error={err} className="dc-hint err" />
      {why !== null && (
        <input {...PLAIN}
          className="dc-note"
          autoFocus
          value={why}
          maxLength={DENY_NOTE_MAX}
          disabled={busy}
          placeholder={t('notes.merge.whyPh')}
          aria-label={t('notes.merge.why')}
          onChange={(e) => setWhy(e.target.value)}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing || e.keyCode === 229) return;
            if (e.key === 'Enter') e.preventDefault(), void send(why.trim() ? { type: 'deny_with', text: why.trim() } : { type: 'deny' }, []);
            if (e.key === 'Escape') e.preventDefault(), setWhy(null);
          }}
        />
      )}
      <div className="dc-btns mc-btns">
        <button key={`merge ${list}`} type="button" className="b y" data-act="merge" disabled={busy} onClick={() => void send({ type: 'allow_once' }, keeping)}>
          {yes}
        </button>
        {learned.length > 0 && keeping.length > 0 && (
          <button key={`only ${list}`} type="button" className="b" data-act="merge-only" disabled={busy} onClick={() => void send({ type: 'allow_once' }, [])}>
            {t('notes.merge.only')}
          </button>
        )}
        <button type="button" className="b" data-act="not-yet" disabled={busy} onClick={() => (why === null ? setWhy('') : void send(why.trim() ? { type: 'deny_with', text: why.trim() } : { type: 'deny' }, []))}>
          {t('notes.merge.notYet')}
        </button>
        <span className="mc-quiet">{t('notes.merge.nothingSaved')}</span>
      </div>
    </div>
  );
}
