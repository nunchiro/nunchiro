// The knock: a message from another sender (a lead, another agent, the core) waits for a gap in this session
// (crates/nunchiro-core: the gap rule). One quiet line above the input box of its chat says how many wait and why; a press
// opens the list, where each has Send now, Attach to my next prompt and Later. No sound and no notification.
import { useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { createPortal } from 'react-dom';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import type { Session, SendRow } from '../types';
import { changedBy } from '../plugins/changedBy';
import { sessionName } from '../Sidebar';
import { plural } from '../tree/state';
import { Icon } from '../icons/Icon';
import { byChoice, waitingOf, WHY, type Knock } from './waiting';
import { Face } from '../bots/Face';
import type { BotFace } from '../bots/bots';
import type { Team } from '../lead/lead';
import { notePlain } from '../errors';
import './knock.css';
import { noteWrite } from '../chat/nunchiroWrites';
import { getDraft } from '../composer-drafts';

// The chat names the sender of a delivered message, so it needs the sessions the tree has (the tree hands them here).
let known: Session[] = [];
const subs = new Set<() => void>();
export const setKnown = (list: Session[]) => {
  if (list === known) return;
  known = list;
  subs.forEach((f) => f());
};
const subscribe = (f: () => void) => (subs.add(f), () => void subs.delete(f));
const NONE: Session[] = [];
/** The list while `wanted`, else an empty one that never changes: a reader with nothing to name is not drawn again by a snapshot. */
const useKnown = (wanted: boolean) => useSyncExternalStore(subscribe, () => (wanted ? known : NONE));
// The session `whoSent` finds for a sender, from one table per list. A chat row asks on every snapshot; an unchanged
// sender is the same object (api.ts `share`), so that row is not drawn again when another session changes.
let table: { of: Session[]; by: Map<string, Session> } | null = null;
const senderOf = (sender: string) => {
  if (table?.of !== known) {
    const by = new Map<string, Session>();
    for (const s of known) for (const id of [s.id, ...(s.resumed_from ?? [])]) if (!by.has(id)) by.set(id, s); // the first in the list, as `find` does
    table = { of: known, by };
  }
  return table.by.get(sender);
};

type Who = { name: string; face?: BotFace; glyph?: string };
/** How a sender shows: a bot's face, the core's app glyph, a schedule's clock, else the first letter of its name. */
export function whoSent(sender: string, sessions: Session[], team: Team | null): Who {
  if (sender === 'core') return { name: 'Nunchiro', glyph: 'N' };
  if (sender.startsWith('schedule')) return { name: 'Schedule', glyph: '◷' };
  if (sender.startsWith('widget:')) return { name: sender.slice(7) };
  const s = sessions.find((x) => x.id === sender || x.resumed_from?.includes(sender));
  if (!s) return { name: 'Another session' };
  const bot = s.teammate ? team?.bots?.find((b) => b.id === s.teammate) : undefined;
  const mate = s.teammate ? team?.teammates.find((m) => m.id === s.teammate) : undefined;
  return { name: bot?.name ?? mate?.name ?? sessionName(s), face: bot?.face };
}

export function SenderFace({ who, t, size = 16 }: { who: Who; t: T; size?: number }) {
  if (who.face) return <Face t={t} face={who.face} name={who.name} eyes="rest" size={size} />;
  return (
    <span className="kglyph" style={{ '--s': `${size}px` } as React.CSSProperties} aria-hidden="true">
      {who.glyph ?? (who.name.trim()[0] ?? '?').toUpperCase()}
    </span>
  );
}

/** A reason without words here is the core's own text (a message too long with the skills of its role). */
const whyOf = (t: T, wait = '') => (Object.hasOwn(WHY, wait) ? t(WHY[wait]) : wait);
const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

type ListProps = { session: Session; team: Team | null; core: CoreClient; t: T };
/** Every waiting message, whole, with its three choices. `back` takes the focus after one; `last`: the list goes with it. */
function WaitingList({ session, team, core, t, field, back }: ListProps & { field?: () => HTMLTextAreaElement | null | undefined; back: (last: boolean) => void }) {
  const rows = waitingOf(session);
  const sessions = useKnown(true);
  const [error, setError] = useState('');
  const name = useId();
  const choose = (op: 'send_now' | 'send_attach' | 'send_later', row: Knock, who: string) => {
    // ⌘Z in the composer while its text is as it is now detaches it again (nunchiroWrites.ts). Read before the request: the
    // same box may show another chat's draft when the answer comes.
    const text = field?.()?.value ?? getDraft(session.id);
    return core.request({ op, id: session.id, send: row.id }).then(
      () => {
        if (op === 'send_attach') noteWrite(session.id, { before: text, after: text, line: t('knock.putBack', { name: who }), undo: () => core.request({ op: 'send_detach', id: session.id, send: row.id }) });
        setError('');
        back(rows.length === 1 && op === 'send_now');
      },
      (e) => setError(t('knock.failed', { error: notePlain(t, e) })),
    );
  };
  return (
    <>
      {error && <p role="alert">{error}</p>}
      {rows.map((r, i) => {
        const who = whoSent(r.sender, sessions, team);
        return (
          <details key={r.id} className="wm-i" name={name} open={!i}>
            <summary>
              <SenderFace who={who} t={t} />
              <b>{who.name}</b> <span className="wm-cut">{r.content}</span> <small>{clock(r.at)}</small>
            </summary>
            <div className="wm-t">{r.content}</div>
            <small>{whyOf(t, r.wait)}</small>
            <div className="wm-acts">
              <button type="button" onClick={() => void choose('send_now', r, who.name)}>{t('knock.now')}</button>
              {r.wait !== 'attached' && <button type="button" onClick={() => void choose('send_attach', r, who.name)}>{t('knock.attach')}</button>}
              {r.wait !== 'later' && <button type="button" onClick={() => void choose('send_later', r, who.name)}>{t('knock.laterBtn')}</button>}
            </div>
          </details>
        );
      })}
    </>
  );
}

/** The line and, between it and the input box, its list. */
export function WaitingLine(p: ListProps) {
  const { session, t } = p;
  const rows = waitingOf(session);
  const [open, setOpen] = useState(false);
  const line = useRef<HTMLButtonElement>(null);
  const list = useId();
  const some = rows.length > 0;
  useEffect(() => void (!some && setOpen(false)), [some]);
  if (!some) return null;
  const words = plural(t, 'knock.waiting', rows.length);
  const field = () => line.current?.closest('.composer')?.querySelector<HTMLTextAreaElement>('textarea[data-draft-for]');
  return (
    <div className="wm" onKeyDown={(e) => open && e.key === 'Escape' && (e.stopPropagation(), setOpen(false), line.current?.focus())}>
      <button ref={line} type="button" className="wm-line" data-waits-of={session.id} aria-expanded={open} aria-controls={open ? list : undefined} onClick={() => setOpen(!open)}>
        <Icon name="mail" size={14} />
        <b>{words}</b> <span className="wm-why">{whyOf(t, (rows.find((r) => !byChoice(r)) ?? rows[0]).wait)}</span>
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
      </button>
      {open && (
        <div id={list} className="wm-list" role="group" aria-label={words}>
          <WaitingList {...p} field={field} back={(last) => (last ? field() : line.current)?.focus()} />
        </div>
      )}
    </div>
  );
}

let showList = (_: string) => {};
let wanted = ''; // the session whose list is about to open; none once another session is in front
/** Opens the list of a session that comes to the front (the row's menu item, its envelope, `knock.open`): under its line when
 *  that is on the screen, else at its tree row or its tab. A composer can be there and hidden (a stacked zone, a zoomed one),
 *  so this asks the page, and gives the chat a few frames to come. */
export function openWaiting(id: string) {
  wanted = id;
  look(id, 5);
}
function look(id: string, frames: number) {
  if (wanted !== id) return;
  const line = [...document.querySelectorAll<HTMLElement>(`.wm-line[data-waits-of="${CSS.escape(id)}"]`)].find((e) => e.checkVisibility());
  if (!line) return void (frames ? requestAnimationFrame(() => look(id, frames - 1)) : showList(id));
  if (line.ariaExpanded !== 'true') line.click();
  line.focus();
}
/** `current`: the session in front. The list goes when another one comes, as its choices name no session. */
export function WaitingPopover({ sessions, current, ...p }: Omit<ListProps, 'session'> & { sessions: Session[]; current?: string }) {
  const [ids, setIds] = useState<string[]>([]);
  const box = useRef<HTMLDivElement>(null);
  const row = useRef<HTMLElement | null>(null);
  const of = ids.flatMap((id) => sessions.filter((s) => s.id === id && waitingOf(s).length));
  const n = of.reduce((sum, s) => sum + waitingOf(s).length, 0);
  useEffect(() => {
    showList = (id) => {
      // A session of the main folder has a tab and no row. A row lists the messages of all its sessions, as its number counts them.
      const at = CSS.escape(id);
      row.current = document.querySelector<HTMLElement>(`.tree [data-waits~="${at}"]`) ?? document.querySelector<HTMLElement>(`[role="tab"][data-tab="${at}"]`);
      setIds(row.current?.dataset.waits?.split(' ') ?? [id]);
    };
    return () => void (showList = () => {});
  }, []);
  // Before the next frame: a list on its way must not open over another session.
  useLayoutEffect(() => {
    if (current !== wanted) wanted = '';
    setIds((was) => (was.length ? [] : was));
  }, [current]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return void (ids.length && setIds([])); // the last message went
    const first = () => el.querySelector('summary')?.focus();
    const at = row.current?.getBoundingClientRect() ?? { left: innerWidth / 2 - el.offsetWidth / 2, bottom: 60 };
    const within = (want: number, room: number) => `${Math.max(6, Math.min(want, room - 6))}px`;
    const place = () => void Object.assign(el.style, { left: within(at.left, innerWidth - el.offsetWidth), top: within(at.bottom + 4, innerHeight - el.offsetHeight) });
    place();
    const grown = new ResizeObserver(place); // a message that opens makes the list higher
    grown.observe(el);
    first();
    const away = (e: PointerEvent) => !el.contains(e.target as Node) && setIds([]);
    // On the window: the terminal that came to the front with the list may take the focus.
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), setIds([]), row.current?.focus());
    document.addEventListener('pointerdown', away, true);
    window.addEventListener('keydown', esc, true);
    return () => (grown.disconnect(), document.removeEventListener('pointerdown', away, true), window.removeEventListener('keydown', esc, true));
  }, [ids, n > 0]);
  if (!n) return null;
  return createPortal(
    <div ref={box} className="wm-list wm-pop glass" role="dialog" aria-label={plural(p.t, 'knock.waiting', n)}>
      {of.map((s) => (
        <div key={s.id} role="group" aria-label={sessionName(s)}>
          {of.length > 1 && <small>{sessionName(s)}</small>}
          <WaitingList {...p} session={s} back={(last) => (last && n === 1 ? row.current : box.current?.querySelector('summary'))?.focus()} />
        </div>
      ))}
    </div>,
    document.body,
  );
}

/** The composer's chips: each message attached to the owner's next prompt, with × to detach it (it then waits as Later). */
export function AttachedChips({ session, team, core, t }: { session: Session; team: Team | null; core: CoreClient; t: T }) {
  const rows = waitingOf(session).filter((r) => r.wait === 'attached');
  const sessions = useKnown(rows.length > 0);
  if (!rows.length) return null;
  return (
    <div className="kchips">
      {rows.map((r) => {
        const who = whoSent(r.sender, sessions, team);
        return (
          <span key={r.id} className="kchip" data-attached={r.id}>
            <SenderFace who={who} t={t} />
            {t('knock.chip', { name: who.name })}
            <button type="button" className="kchip-x" aria-label={t('knock.detach', { name: who.name })} onClick={() => void core.request({ op: 'send_detach', id: session.id, send: r.id }).catch(() => {})}>
              ×
            </button>
          </span>
        );
      })}
    </div>
  );
}

/** A delivered message of another sender in the chat: its sender, read from the session's send log by the words. */
export function useSentBy(session: Session | null, text: string, team: Team | null): Who | null {
  const log = (session as (Session & { send_log?: SendRow[] }) | null)?.send_log ?? [];
  const words = text.trim();
  const row = words ? log.find((r) => r.sender !== 'user' && r.status === 'delivered' && r.content.trim() === words) : undefined;
  const from = useSyncExternalStore(subscribe, () => (row ? senderOf(row.sender) : undefined));
  return row ? whoSent(row.sender, from ? [from] : NONE, team) : null;
}

export function useChangedBy(session: Session | null, text: string): string | null {
  if (!session) return null;
  return changedBy((session as Session & { send_log?: SendRow[] }).send_log ?? [], text);
}

// The composer's `typing`: at most once every 2 s per session; the core holds other senders' lines 5 s after the last.
const pinged = new Map<string, number>();
export function typingPing(core: CoreClient, s: Session | null) {
  if (!s || s.kind === 'shell' || s.kind === 'acp') return;
  const now = Date.now();
  if (now - (pinged.get(s.id) ?? 0) < 2000) return;
  pinged.set(s.id, now);
  void core.request({ op: 'typing', id: s.id }).catch(() => {});
}
