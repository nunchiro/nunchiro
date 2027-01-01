// Open roadmap card: picture preview with enlarge, Parts chips, Decided + "Write a decision", Conversation tab.
import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import type { CoreClient } from '../api';
import { lineError } from '../errors';
import { ImageViewer, load, PreviewImage, type Source } from '../images/Thumbnail';
import { composing } from '../keys';
import { PLAIN } from '../plainText';
import type { TaskView } from '../lead/tasks';
import { PERSON, reachedText, stamp, useRoom } from '../room/room';
import { sessionName } from '../Sidebar';
import { useLeadName } from '../tree/leadName';
import { daysAgo } from '../tree/finished';
import type { Session } from '../types';
import type { T } from './Board';
import { By } from './CardStory';
import { ColIcon } from './Columns';
import { keyOf, type Card, type CardText } from './model';
import type { Placement, Relation } from './road';
import { base } from './tasks';
import type { Bucket } from './watch';
import { BUCKET_ICON } from './WatchGrid';
import './road-detail.css';

const IMG_EXT = /\.(?:png|jpe?g|gif|webp)$/i;

/** First image file link on a task card, or null. */
export function imageLink(card: Card): string | null {
  if (card.source !== 'item') return null;
  const hit = card.links?.find((l) => l.kind === 'file' && IMG_EXT.test(l.path));
  return hit && hit.kind === 'file' ? hit.path : null;
}

/** Small picture icon for a card face when the task links a mockup image. */
export function MockupMark({ t }: { t: T }) {
  return (
    <span className="road-img-mark" role="img" aria-label={t('board.road.detail.hasMockup')} title={t('board.road.detail.hasMockup')}>
      <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" aria-hidden focusable="false">
        <rect x="1.5" y="2" width="9" height="8" rx="1.2" />
        <circle cx="4.2" cy="4.8" r="1" />
        <path d="M2 8.8l2.5-2.3 2 1.8 1.5-1.3 2 1.8" />
      </svg>
    </span>
  );
}

/** Resolves a task's linked image strictly through the core's confined `task:<id>` read. */
function imageSource(path: string, card: Card, localCore: boolean): Source | null {
  return localCore && card.source === 'item' ? { type: 'path', path, at: { root: `task:${card.id}`, path } } : null;
}

/** Preview banner at the top of Details, opening Thumbnail.tsx's native modal lightbox; unreadable/outside files show only their name. */
export function CardPicture({ t, core, card }: { t: T; core: CoreClient; card: Card }) {
  const link = imageLink(card);
  const source = useMemo(() => (link ? imageSource(link, card, !core.scopeMachine) : null), [link, card, core.scopeMachine]);
  const [state, setState] = useState<{ status: 'loading' } | { status: 'ok'; src: string } | { status: 'fail' }>({ status: 'loading' });
  const [open, setOpen] = useState(false);
  const btnRef = useRef<HTMLButtonElement>(null);
  const key = source ? `${source.path ?? ''}:${source.at?.root ?? ''}:${source.at?.path ?? ''}` : '';

  useEffect(() => {
    setOpen(false);
    if (!source) {
      setState({ status: 'fail' });
      return;
    }
    setState({ status: 'loading' });
    let live = true;
    void load(source, core).then((res) => {
      if (!live) return;
      setState('src' in res ? { status: 'ok', src: res.src } : { status: 'fail' });
    });
    return () => {
      live = false;
    };
  }, [core, key]); // eslint-disable-line react-hooks/exhaustive-deps -- keyed on resolved path + root

  if (!link) return null;
  if (state.status === 'fail') {
    const name = base(link);
    return <p className="road-im-name mono" title={name}>{name}</p>;
  }
  if (!source || state.status !== 'ok') return null;
  return (
    <>
      <button
        ref={btnRef}
        type="button"
        className="road-im"
        aria-label={t('board.road.detail.mockupEnlarge', { title: card.title })}
        onClick={() => setOpen(true)}
      >
        <PreviewImage src={state.src} alt={t('board.road.detail.mockupAlt', { title: card.title })} />
        <span>{t('board.road.detail.mockupCaption')}</span>
      </button>
      {open && (
        <ImageViewer
          source={source}
          title={card.title}
          core={core}
          onClose={() => (setOpen(false), requestAnimationFrame(() => btnRef.current?.focus()))}
        />
      )}
    </>
  );
}

/** Wrapped child-task chips under Goal, merging placed children with unplaced child tasks in `cards`. */
export function CardParts({ t, card, cards, place, bucketOf, onJump }: { t: T; card: Card; cards: Card[]; place?: Placement; bucketOf: (c: Card) => Bucket; onJump: (cardKey: string) => void }) {
  const items = useMemo(() => {
    const out: Relation[] = [...(place?.parts ?? [])];
    const seen = new Set(out.map((r) => r.card).filter(Boolean));
    if (card.source === 'item') {
      for (const c of cards) {
        if (c.source !== 'item' || c.parent !== card.id || c.project !== card.project) continue;
        const k = keyOf(c);
        if (seen.has(k)) continue;
        seen.add(k);
        out.push({ id: c.id, title: c.title, bucket: bucketOf(c), card: k, wait: false });
      }
    }
    return out;
  }, [card, cards, place, bucketOf]);
  if (!items.length) return null;
  return (
    <section className="wd-part road-parts" aria-label={t('board.road.parts')}>
      <h3>{t('board.road.parts')}</h3>
      <div className="road-part-list">
        {items.map((r) =>
          r.card ? (
            <button key={r.id} type="button" className="road-part-chip" onClick={() => onJump(r.card!)}>
              <ColIcon kind={BUCKET_ICON[r.bucket]} />
              <span>{r.title}</span>
            </button>
          ) : (
            <span key={r.id} className="road-part-chip">
              <ColIcon kind={BUCKET_ICON[r.bucket]} />
              <span>{r.title}</span>
            </span>
          ),
        )}
      </div>
    </section>
  );
}

function shortDate(t: T, ms: number, now: number) {
  if (daysAgo(ms, now) < 1) return t('board.road.detail.today');
  return new Date(ms).toLocaleDateString(document.documentElement.lang || undefined, { month: 'short', day: 'numeric' });
}

export type DecisionDraft = { draft: string; error: string };

function groupNotes(notes: CardText[]): CardText[] {
  const groups: CardText[][] = [];
  for (const n of notes) {
    const prev = groups.at(-1)?.[0];
    if (prev && prev.at === n.at && prev.by === n.by && prev.name === n.name && prev.role === n.role && (prev.outside ?? null) === (n.outside ?? null)) {
      groups.at(-1)!.push(n);
    } else {
      groups.push([n]);
    }
  }
  return groups.reverse().flat();
}

/** Decisions recorded on a card (newest first, split note pieces kept in reading order) + inline "Write a decision" composer. */
export function CardDecided({ t, now, notes, onWrite, initial, decisionRev, onDraftChange, onClearInitial }: { t: T; now: number; notes: CardText[]; onWrite?: (text: string) => Promise<void>; initial?: DecisionDraft; decisionRev?: number; onDraftChange?: (next: DecisionDraft, sentRev?: number) => void; onClearInitial?: (sentRev?: number) => void }) {
  const [adding, setAdding] = useState(!!initial);
  const [draft, setDraft] = useState(initial?.draft ?? '');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState(initial?.error ?? '');
  const addBtn = useRef<HTMLButtonElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const lastSent = useRef<DecisionDraft | null>(null);
  const ordered = useMemo(() => groupNotes(notes), [notes]);
  const syncDraft = (next: DecisionDraft, sentRev?: number) => {
    lastSent.current = next;
    onDraftChange?.(next, sentRev);
  };

  useEffect(() => {
    if (!initial || initial === lastSent.current) return;
    setAdding(true);
    setDraft(initial.draft);
    setErr(initial.error);
    if (document.activeElement !== inputRef.current) inputRef.current?.focus();
  }, [initial]);

  const cancel = () => {
    lastSent.current = null;
    setAdding(false);
    setErr('');
    onClearInitial?.();
    requestAnimationFrame(() => addBtn.current?.focus());
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!onWrite || busy) return;
    const text = draft.trim();
    if (!text) {
      setErr(t('board.road.detail.emptyDecision'));
      inputRef.current?.focus();
      return;
    }
    const sentRev = decisionRev;
    setBusy(true);
    setErr('');
    try {
      await onWrite(text);
      lastSent.current = null;
      setDraft('');
      setAdding(false);
      onClearInitial?.(sentRev);
    } catch (ex) {
      const nextErr = lineError(t, ex);
      setErr(nextErr);
      syncDraft({ draft, error: nextErr }, sentRev);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="wd-part road-decided" aria-label={t('board.road.detail.decided')}>
      <h3>{t('board.road.detail.decided')}</h3>
      {ordered.length > 0 ? (
        <div className="road-dl">
          {ordered.map((n, i) => (
            <div className="road-dl-row" key={`${n.at}-${i}`}>
              <time className="dim">{shortDate(t, n.at, now)}</time>
              <div className="road-dec-body">
                <span>{n.text}</span>
                {(n.by !== 'user' || n.outside) && <By t={t} now={now} by={n.by === 'user' ? '' : n.name} outside={n.outside} />}
              </div>
            </div>
          ))}
        </div>
      ) : (
        <p className="dim">{t('board.road.detail.nothing')}</p>
      )}
      {(onWrite || adding) && (
        adding ? (
          <form className="road-dec-form" onSubmit={(e) => void submit(e)}>
            <input
              {...PLAIN}
              ref={inputRef}
              type="text"
              value={draft}
              onChange={(e) => {
                const next = e.target.value;
                setDraft(next);
                if (err) setErr('');
                syncDraft({ draft: next, error: '' });
              }}
              onKeyDown={(e) => {
                if (e.key === 'Escape' && !composing(e.nativeEvent)) {
                  e.preventDefault();
                  e.stopPropagation();
                  cancel();
                }
              }}
              placeholder={t('board.road.detail.writeDecision')}
              aria-label={t('board.road.detail.writeDecision')}
              readOnly={!onWrite}
              disabled={busy}
              autoFocus
            />
            <button type="submit" className="btn" disabled={busy || !onWrite}>
              {t('board.road.detail.keep')}
            </button>
          </form>
        ) : (
          <button ref={addBtn} type="button" className="road-dec-add" onClick={() => (setErr(''), setAdding(true))}>
            {t('board.road.detail.writeDecision')}
          </button>
        )
      )}
      {err && <p className="road-dec-err" role="alert">{err}</p>}
    </section>
  );
}

/** Sessions that belong exclusively to this single task (never Lead/coordinator or a seat shared with another task). */
function exclusiveWorkers(card: Card, cards: Card[], leadSession: string | undefined, ledger: TaskView[], task?: TaskView): Set<string> {
  const mine = new Set<string>();
  for (const s of task?.seats ?? []) mine.add(s.session);
  for (const w of card.workers ?? []) if (w.current) mine.add(w.current);
  for (const a of card.attachments ?? []) mine.add(a.session_id);
  if (card.session_id && card.source !== 'item') mine.add(card.session_id);
  if (leadSession) mine.delete(leadSession);
  if (task?.lead) mine.delete(task.lead);
  for (const id of [...mine]) {
    const sharedCard = cards.some(
      (c) =>
        c.source !== 'session' &&
        c.id !== card.id &&
        c.id !== card.task &&
        c.task !== card.id &&
        (c.session_id === id || c.attachments?.some((a) => a.session_id === id) || c.workers?.some((w) => w.current === id)),
    );
    const sharedTask = ledger.some((x) => x.id !== card.id && x.id !== card.task && x.seats?.some((s) => s.session === id));
    if (sharedCard || sharedTask) mine.delete(id);
  }
  return mine;
}

/** Conversation tab: prefer task tags, falling back to exclusive workers on older messages. */
export function CardConversation({ t, core, leadSession, active, remote = false, card, cards, sessions, ledger, task, now }: {
  t: T;
  core: CoreClient;
  active: boolean;
  remote?: boolean;
  leadSession?: string;
  card: Card;
  cards: Card[];
  sessions: ReadonlyMap<string, Session>;
  ledger: TaskView[];
  task?: TaskView;
  now: number;
}) {
  const { messages, names, delivery } = useRoom(core, active && !remote ? (card.project ?? null) : null, active && !remote, false);
  const leadName = useLeadName(leadSession ? sessions.get(leadSession) : undefined);
  const workers = useMemo(() => exclusiveWorkers(card, cards, leadSession, ledger, task), [card, cards, leadSession, ledger, task]);
  const taskId = card.source === 'item' ? card.id : (card.task ?? null);
  const rows = useMemo(
    () =>
      messages.filter((m) => {
        if (m.kind === 'team') return false;
        if (m.task) return m.task === taskId;
        return workers.size > 0 && (workers.has(m.from) || workers.has(m.to));
      }),
    [messages, taskId, workers],
  );
  const who = (id: string) => {
    if (id === PERSON) return t('room.you');
    const s = sessions.get(id);
    if (s) return s.id === leadSession ? leadName : sessionName(s);
    return task?.seats?.find((x) => x.session === id)?.name ?? card.workers?.find((w) => w.current === id)?.label ?? names[id] ?? id;
  };
  if (!rows.length) return <p className="dim wd-empty">{t('board.road.detail.noMessages')}</p>;
  return (
    <div className="road-conv">
      {rows.map((m) => {
        const reached = reachedText(t, delivery[m.id], m.ts, now);
        return (
          <div className="road-msg" key={m.id}>
            <div className="road-msg-head">
              <b>{who(m.from)} → {who(m.to)}</b>
              <span className="dim">{stamp(t, m.ts, now)}</span>
              {reached && <span className={reached.waiting ? 'road-msg-wait' : 'dim'}>{reached.text}</span>}
            </div>
            <p>{m.body}</p>
          </div>
        );
      })}
    </div>
  );
}
