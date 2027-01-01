// TREEROWS: the row icons (GitHub-style outline, stroke 2, round caps, currentColor) and the row pieces that render
// without the sidebar's state, so a spec can render them node side. Paths are the approved mockup's (v2-8a-d).
import { useLeadName } from './leadName';
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type ReactNode } from 'react';
import type { RowState } from '../tree';
import { enT, plural, type T } from './state';
import { isLevel, levelWord, seatText } from '../lead/level';
import { useReported } from '../chat/ContextRing';
import { shownStatus, type Session } from '../types';
import { readyLine } from '../chat/readyLine';
import { isCut } from '../Tooltip';
import { CacheTimer } from './CacheTimer'; // ticket 257
import type { Key } from '../i18n';
import { Icon } from '../icons/Icon';
import { AgentLogo } from './AgentLogo';
import { rowSlot, type Ring, type Slot } from './marks';
import { lateOf, waitingOf } from '../queue/waiting';

export const ICONS = ['hand', 'ask', 'fail', 'work', 'pr', 'merge', 'new', 'gone', 'stale', 'idle', 'limit', 'done', 'rest'] as const;
export type IconKind = (typeof ICONS)[number];

// Ticket 462 (owner 11-12, supersedes TREEROWS 10-27 for these): hand, ask, stale and idle are the approved 388 mockup's
// <symbol>s (docs/design/m3-1110/388.html: hand, question, sync, dashed) as written there.
const PATHS: Record<IconKind, ReactNode> = {
  hand: <path d="M18 11V6a2 2 0 0 0-4 0M14 10V4a2 2 0 0 0-4 0v2M10 10.5V6a2 2 0 0 0-4 0v8M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.9-6-2.3l-3.6-3.6a2 2 0 0 1 2.8-2.8L7 15" />,
  ask: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M9.1 9a3 3 0 0 1 5.8 1c0 2-3 3-3 3M12 17h.01" />
    </>
  ),
  fail: (
    <>
      <circle cx="12" cy="12" r="9.5" />
      <path d="M15.2 8.8l-6.4 6.4M8.8 8.8l6.4 6.4" />
    </>
  ),
  work: (
    <>
      <circle cx="12" cy="12" r="8.5" opacity=".25" />
      <circle className="arc" cx="12" cy="12" r="8.5" pathLength="100" strokeDasharray="28 100" />
    </>
  ),
  pr: (
    <>
      <circle cx="6" cy="5.5" r="2.3" />
      <circle cx="6" cy="18.5" r="2.3" />
      <circle cx="18" cy="18.5" r="2.3" />
      <path d="M6 7.8v8.4" />
      <path d="M18 16.2V9.5a3 3 0 0 0-3-3h-3.5" />
      <path d="M13.8 4 11.3 6.5 13.8 9" />
    </>
  ),
  merge: (
    <>
      <circle cx="6" cy="5" r="2.3" />
      <circle cx="6" cy="19" r="2.3" />
      <circle cx="18" cy="12" r="2.3" />
      <path d="M6 7.3v9.4" />
      <path d="M6 8c0 2.6 3.4 4 9.7 4" />
    </>
  ),
  // The grey branch icon: a new worktree, and (added by this lane) a finished or idle one.
  new: (
    <>
      <circle cx="6" cy="5" r="2.3" />
      <circle cx="6" cy="19" r="2.3" />
      <circle cx="18" cy="7" r="2.3" />
      <path d="M6 7.3v9.4" />
      <path d="M18 9.3c0 4.2-6.5 4-11.2 7.6" />
    </>
  ),
  gone: <path strokeDasharray="3 2.6" d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />,
  // No output for a while: the mockup's sync arrow.
  stale: <path d="M21 12a9 9 0 1 1-9-9c2.5 0 4.9 1 6.7 2.7L21 8M21 3v5h-5" />,
  // A live session doing nothing: the mockup's dashed circle. A finished one that still shows (`RowState.rest`) is `done`.
  idle: <circle cx="12" cy="12" r="9" strokeDasharray="3 3.1" />,
  // Ticket 372: a usage limit, the 372 mockup's clock (option A).
  limit: (
    <>
      <circle cx="12" cy="12" r="9.5" />
      <path d="M12 7v5l3.5 2" />
    </>
  ),
  // Look 1117 v11 A-S3-6: a finished row that still shows, a check circle; the branch stays the worktree's own.
  done: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M8.5 12.5l2.5 2.5 4.5-5" />
    </>
  ),
  // Ticket 1022 (mockup tree-done-1121 4b): a finished session in the hollow bars' popover and in History, the idle ring.
  rest: <circle cx="12" cy="12" r="8" />,
};

/** Tooltip warm-up: a hover tooltip that has shown (400 ms, tree.css) keeps the tree warm for a second, and the next row
 *  the pointer enters shows its own at once, as native tooltips do. One clock for every row of the window. */
const TIP_WAIT = 400;
let warmUntil = 0;

export function RowIcon({ kind }: { kind: IconKind }) {
  return (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false" data-icon={kind}>
      {PATHS[kind]}
    </svg>
  );
}

export interface WtRowProps {
  name: string;
  /** Under a folded group the row also names its project (mockup ③ "lumen · rehfix"); only the session tail elides. */
  pre?: string;
  state: RowState;
  /** The session this row opens (and the menus act on). */
  sessionId?: string;
  selected?: boolean;
  /** A muted sub-row of the clean-up line. */
  sub?: boolean;
  /** V2-8e: several decisions pending from this row's session (details only, no allow-all). */
  count?: number;
  /** With an id: that session of the row (the one whose messages are late). */
  onOpen?: (id?: string) => void;
  /** The context-menu surface (default `tree`); a managed worktree's row passes `worktree`. */
  menu?: string;
  /** Named in the context menu's header. */
  menuTitle?: string;
  /** A waiting row says how long it has waited, as ko/hiderows-r6.html draws it (`.row .tm`). */
  since?: number;
  /** Ticket 377: the key that opens this session's tab (`⌘2`); drawn only while ⌘ is held (`data-held-tab` on the root). */
  jumpKey?: string;
  /** Ticket 990: a tag after the name (a Home lead's "Lead") and a quiet word before the icon ("not running"). */
  tag?: string;
  /** A project coordinator, including the asks of its former Leads. */
  coordinator?: boolean;
  needs?: number;
  note?: string;
  /** Ticket 992: a seat's session: the tooltip and the label say the model and effort it runs. */
  seat?: Session;
  /** Ticket 257: the row's sessions, for the tooltip's prompt-cache countdown (the one with the least time left). */
  cacheIds?: string[];
  /** The row's sessions, for its slot `[time] [mark]` and its provider mark; absent, the slot reads `state` alone. */
  sessions?: Session[];
  /** A Lead or a bot: its face, and the state that reads its children too (marks.ts `ringOf`); none, the slot's own. */
  lead?: { face: ReactNode; mark: Ring };
  /** A non-lead bot's face in place of the provider logo, keeping normal non-lead row styling and state marks. */
  face?: ReactNode;
  /** The Lead's live children: `· N` after the name, which opens the Inspector's Lineage. */
  pill?: { n: number; tone?: 'need' | 'fail'; label: string; onOpen: () => void };
  /** The machine's pill (Sidebar.tsx draws it): only for a machine that is offline, or beside a row of the same name. */
  machine?: ReactNode;
  /** Where the row runs, for its tooltip and label. */
  where?: string;
  /** Its machine is offline: what it last did is not known to be true now, so the row is dimmed and shows no own state. */
  away?: boolean;
  /** A Lead drawn in a machine's block for its workers there: its name is muted and the tip says why. */
  pinned?: string;
  /** Optional custom tooltip and accessible name for `RowSlot` (e.g. a ready-to-chat summary). */
  slotLabel?: string;
  t?: T;
}

/** needs 72: the element's text is wider than its box (an ellipsis is showing). */

/**
 * A project head's name button: its native tooltip is the folder path, led by the whole name when the head cuts it
 * (measured when the pointer or focus arrives). A name that fits keeps the path alone.
 */
export function HeadName({ name, path, children, ...rest }: { name: string; path: string } & ButtonHTMLAttributes<HTMLButtonElement>) {
  const [cut, setCut] = useState(false);
  const measure = (e: { currentTarget: HTMLElement }) => setCut(isCut(e.currentTarget.querySelector('b')) || isCut(e.currentTarget));
  return (
    <button {...rest} className="n" title={cut ? `${name}\n${path}` : path} onPointerEnter={measure} onFocus={measure}>
      {children}
    </button>
  );
}

/** The row's lead mark: the agent's logo (a shell's terminal, a bare worktree's branch). The line under it carries the
 *  state, so no second dot sits on it. */
export function Provider({ s, size = 13 }: { s?: Session; size?: number }) {
  if (!s) return <Icon name="git-branch" size={size} />;
  if (s.kind === 'shell') return <Icon name="terminal" size={size} />;
  return <AgentLogo kind={s.kind} name={s.acp_agent ?? undefined} size={size} />;
}

/** One sidebar row in the shared grammar (docs/design/tree-and-permissions.md): a face or the provider mark with the state
 *  line under it, the name with its count and machine pills, then the static `[time] [mark]` slot. The tooltip and the
 *  label keep the whole words. */
export function WtRow({ name: givenName, pre, state, sessionId, selected, sub, count, onOpen, menu = 'tree', menuTitle, since, jumpKey, tag, coordinator, needs, note, seat, cacheIds, sessions, lead, face, pill, machine, where, away, pinned, slotLabel, t = enT }: WtRowProps) {
  const leadName = useLeadName(coordinator ? seat : undefined);
  const name = leadName || givenName;
  const request = coordinator && needs ? t('inspector.needsN', { n: needs }) : undefined;
  const [tap, setTap] = useState(false); // touch has no hover or focus ring: a tap shows the tooltip until the next tap elsewhere
  const [off, setOff] = useState(false); // Escape hides it until the pointer or focus comes back
  const [hot, setHot] = useState(false); // pointer or focus is on the row: Escape is listened for on the window, as the app's tooltip does
  const [warm, setWarm] = useState(false);
  const entered = useRef(0);
  const row = useRef<HTMLButtonElement>(null);
  const nm = useRef<HTMLSpanElement>(null);
  const [cut, setCut] = useState(false); // needs 72: the name is cut by the row's width, measured when the pointer or focus comes
  const measure = () => setCut(isCut(nm.current));
  const tip = useRef<HTMLSpanElement>(null);
  const [up, setUp] = useState(false);
  // The tree's scroll box cuts what hangs below its last row: with no room under the row, the tooltip stands over it.
  useLayoutEffect(() => {
    const [box, r, tree] = [tip.current, row.current?.getBoundingClientRect(), row.current?.closest('.tree')?.getBoundingClientRect()];
    if ((hot || tap) && box?.offsetHeight && r && tree) setUp(r.bottom + 2 + box.offsetHeight > tree.bottom && r.top - 2 - box.offsetHeight >= tree.top);
  });
  const touched = useRef(false); // the last press was a touch: the first tap shows the tooltip, the next one opens
  // The count pill is drawn in the name cluster (it moves with the name) and pressed through a sibling button laid over it:
  // a button cannot hold a button.
  const cp = useRef<HTMLSpanElement>(null);
  const hit = useRef<HTMLButtonElement>(null);
  // Placed when the pill or its neighbours change size, not on every render. The offsets are read against `.wtwrap`
  // (position: relative), so rows arriving above do not move it.
  useLayoutEffect(() => {
    const [a, b, r] = [cp.current, hit.current, row.current];
    if (!a || !b || !r) return;
    const place = () => {
      const [x, y] = [a.getBoundingClientRect(), r.getBoundingClientRect()];
      Object.assign(b.style, { left: `${r.offsetLeft + x.left - y.left + x.width / 2}px`, top: `${r.offsetTop + x.top - y.top + x.height / 2}px`, width: `${x.width}px`, height: `${x.height}px` });
    };
    const ro = new ResizeObserver(place);
    for (const el of [r, a, ...(a.parentElement ? [a.parentElement, ...a.parentElement.children] : [])]) ro.observe(el);
    place();
    return () => ro.disconnect();
  }, [pill?.n, name, !!machine]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!tap) return;
    const away = (e: PointerEvent) => !row.current?.contains(e.target as Node) && setTap(false);
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [tap]);
  useEffect(() => {
    if (!hot) return;
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && (setOff(true), setTap(false));
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [hot]);
  // The tip's words come from the tree model, not the catalogue yet. The row's own label hides its children, so the "!"
  // badge's meaning rides in it (ticket 412).
  const level = seat && isLevel(seat.level) ? seat.level : undefined;
  const effort = useReported(seat?.id, 'effort');
  const runs = level && seat ? seatText(t, seat, undefined, effort) : '';
  // A Home row passes its seat alone: its slot reads that seat, not the state's tone.
  const live = sessions ?? (seat ? [seat] : undefined);
  // Other senders' messages: how many wait, and those of a session that does nothing and has not taken them (the envelope).
  const waits = (live ?? []).reduce((n, s) => n + waitingOf(s).length, 0);
  const late = (live ?? []).filter((s) => lateOf(s).at <= Date.now());
  // Colour alone never says that a child waits: the words are in the tooltip and the label.
  const more = [pill?.tone && t(pill.tone === 'need' ? 'treeView.kidNeeds' : 'treeView.kidFailed'), level && [levelWord(t, level), runs && t('level.runs', { pair: runs })].filter(Boolean).join(' · '), waits > 0 ? plural(t, 'knock.waiting', waits) : undefined, where].filter(Boolean);
  const tips = [coordinator && t('lead.coord.badge'), request, ...state.tip, state.skip, ...more].filter(Boolean).join('. ');
  const label = count ? t('tree.row.labelWaiting', { name, count, tips }) : t('tree.row.label', { name, tips });
  const liveActivity = live?.find((s) => s.attention.working && s.attention.activity)?.attention.activity;
  const slot: Slot = live ? rowSlot(live, Date.now()) : { mark: state.tone === 'you' ? 'need' : state.tone === 'bad' ? 'fail' : state.tone === 'run' ? 'work' : 'old', ms: state.at ? Date.now() - state.at : since !== undefined ? Date.now() - since : undefined, asks: count ?? 0 };
  const readySession = slot.ready && live ? live.find((s) => shownStatus(s) === 'ready') : undefined;
  const resolvedSlotLabel = slot.ready ? (slotLabel ?? (readySession ? readyLine(t, readySession, !!lead || !!coordinator) : undefined)) : undefined;
  return (
    <>
    <button
      ref={row}
      className={`row wt2 ${state.tone}${sub ? ' sub' : ''}`}
      data-kind={state.kind}
      data-mark={sub ? undefined : away ? (pill?.tone ?? 'old') : coordinator && request ? slot.mark : (lead?.mark ?? slot.mark)}
      data-away={away || undefined}
      data-lead={lead ? '' : undefined}
      data-coordinator={coordinator || undefined}
      data-pinned={pinned ? '' : undefined}
      data-skip={state.skip ? true : undefined}
      data-menu={sub ? undefined : menu}
      data-menu-session={sessionId}
      data-menu-title={menuTitle}
      data-waits={[...new Set([...late, ...(live ?? []).filter((s) => waitingOf(s).length)])].map((s) => s.id).join(' ') || undefined}
      data-hint-kind="agent"
      data-hint-session={sessionId}
      data-tap={tap || undefined}
      data-off={off || undefined}
      data-warm={warm || undefined}
      data-up={up || undefined}
      data-activity={liveActivity || undefined}
      aria-current={selected ? 'true' : undefined}
      aria-label={label}
      onClick={(e) => (touched.current && !tap ? setTap(true) : onOpen?.((e.target as Element).closest('.wmail') ? late[0]?.id : undefined))}
      onPointerDown={(e) => (touched.current = e.pointerType === 'touch')}
      onKeyDown={() => (touched.current = false)} // the click Enter or Space fires is a key press, not a second touch tap
      onPointerEnter={() => (measure(), setOff(false), setHot(true), setWarm(Date.now() < warmUntil), (entered.current = Date.now()))}
      // Look 1117 v3: the pointer leaving takes the tip with it, even while the row keeps the focus (a menu, the right bar).
      onPointerLeave={() => (setHot(false), setOff(true), setWarm(false), Date.now() - entered.current >= TIP_WAIT && (warmUntil = Date.now() + 1000))}
      onContextMenu={() => setOff(true)}
      onFocus={() => (measure(), setOff(false), setHot(true))}
      onBlur={() => (setHot(false), setOff(false))}
    >
      {coordinator ? <i className="lead-dot" aria-hidden /> : !sub && (
        <span className={`ricon ${lead || face ? 'lface' : 'pm'}`} aria-hidden>
          {lead?.face ?? face ?? <Provider s={sessions?.[0] ?? seat} size={16} />}
        </span>
      )}
      <span className="n">
        {pre && <span className="pre">{pre} · </span>}
        {coordinator && <span className="coord-badge">{t('lead.coord.badge')}</span>}
        <span className={nameClass(name)} ref={nm}>
          {name}
          {state.pr !== undefined && <i className="prn"> #{state.pr}</i>}
        </span>
        {tag && <span className="lead-tag"><span>{tag}</span></span>}
        {pill && pill.n > 0 && (
          <span className="cpill" ref={cp} data-tone={pill.tone} aria-hidden>
            {coordinator ? pill.n : `· ${pill.n}`}
          </span>
        )}
        {machine}
        {pinned && (
          <span className="pinm" role="img" aria-label={pinned} title={pinned}>
            <svg width={11} height={11} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M8 14.5s4.5-4.2 4.5-7.8a4.5 4.5 0 0 0-9 0c0 3.6 4.5 7.8 4.5 7.8z" />
              <circle cx="8" cy="6.7" r="1.6" />
            </svg>
          </span>
        )}
        {state.skip && (
          <span className="skipm" role="img" aria-label={state.skip} title={state.skip}>
            !
          </span>
        )}
      </span>
      {note && <span className="tm">{note}</span>}
      {jumpKey && (
        <kbd className="kbd tkey" aria-hidden>
          {jumpKey}
        </kbd>
      )}
      {!sub && !away && late.length > 0 && (
        <span className="wmail" aria-hidden>
          <Icon name="mail" size={12} />
          {late.reduce((n, s) => n + lateOf(s).n, 0)}
        </span>
      )}
      {coordinator && request ? <span className="lead-needs">{request}</span> : !sub && !away && <RowSlot state={slot.mark} ms={slot.ms} asks={slot.asks} label={resolvedSlotLabel} resumable={slot.resumable} t={t} />}
      <span ref={tip} className="tip glass" aria-hidden="true">
        {/* needs 72: the whole name leads the tip when (and only when) the row cuts it; the state lines stay below it */}
        {cut && (
          <>
            <b className="full">{name}</b>
            <br />
          </>
        )}
        <b>{state.tip[0]}</b>
        {state.tip[1] && (
          <>
            <br />
            {state.tip[1]}
          </>
        )}
        {liveActivity && (
          <>
            <br />
            <span className="tip-act">{liveActivity}</span>
          </>
        )}
        {more.map((line) => (
          <Fragment key={line}>
            <br />
            {line}
          </Fragment>
        ))}
        {cacheIds && <CacheTimer ids={cacheIds} t={t} /> /* ticket 257 */}
        {/* look 1117: the "!" mark's meaning, where the pointer's tip shows it */}
        {state.skip && (
          <>
            <br />
            {state.skip}
          </>
        )}
        {pinned && (
          <>
            <br />
            {pinned}
          </>
        )}
      </span>
    </button>
    {pill && pill.n > 0 && <button type="button" ref={hit} className="cpill-hit" data-hint-quiet aria-label={pill.label} title={pill.label} onClick={pill.onOpen} />}
    </>
  );
}

// Shared row marks and slot (tree-and-permissions spec §1.5, OD-16): the tabular right column `[time] [14px mark]` that the
// Inspector's Lineage draws now and the sidebar rows take later (UI-TP2). Static: no animation, so a row costs no CPU between
// reads; only the time text changes. The paths are the spec's exact 16x16 SVGs (M04 from treeview-v05-unified.html); do
// not re-tune a stroke. The look (bars, colours) is rowmark.css, imported by the surface that draws a row, since the pure
// specs load this file in Node.
/** `idle`: a live agent at rest (M04). `old`: history older than 10 minutes, whose slot stays empty but reserved. */
export type MarkState = 'need' | 'fail' | 'work' | 'done' | 'idle' | 'old';
const MARK: Record<Exclude<MarkState, 'old'>, { w: number; body: ReactNode }> = {
  need: { w: 1.5, body: <><path d="M8 2.1 13 4v3.8c0 3.2-2.1 5.3-5 6.2-2.9-.9-5-3-5-6.2V4l5-1.9z" /><path d="M5.7 8.1 7.3 9.7 10.5 6.3" /></> }, // A2 Shield Check
  fail: { w: 1.5, body: <><circle cx="8" cy="8" r="6" /><path d="M5.7 5.7l4.6 4.6M10.3 5.7l-4.6 4.6" /></> }, // F2 Circle Cross
  work: { w: 1.45, body: <><path d="M8.8 2.4 13.6 7.2 11 9.8 6.2 5l2.6-2.6z" /><path d="M7.6 6.4 2.8 11.2a1.2 1.2 0 0 0 1.7 1.7L9.3 8.1" /></> }, // W53 Forge Mallet
  done: { w: 1.7, body: <path d="M3.5 8.5 6.6 11.5 12.8 4.8" /> }, // ✓ Check
  idle: { w: 1.45, body: <><path d="M9.6 12.2A5.2 5.2 0 0 1 6.2 3.4a5.4 5.4 0 1 0 3.4 8.8Z" /><path d="M9.2 6h2.4l-2.4 2.6h2.4" /><path d="M11.4 2.6h2.1l-2.1 2.3h2.1" strokeWidth={1.25} /></> }, // M04 thin crescent + zz
};

/** A tree name: several words are cut after a whole word; one word (a branch, `fix-login`) is cut at the row's end, not at a hyphen. */
export const nameClass = (name: string) => (/\s/.test(name.trim()) ? 'nm wordcut' : 'nm');

/** One static 14px mark; `old` draws nothing (the slot keeps its width). Decoration: the slot's label carries the words. */
export function StatusMark({ state }: { state: MarkState }) {
  if (state === 'old') return <i className="smark" data-mark="old" aria-hidden="true" />;
  const m = MARK[state];
  return (
    <svg className="smark" data-mark={state} width={14} height={14} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={m.w} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
      {m.body}
    </svg>
  );
}

/** The slot's time: a working row's elapsed `H:MM` (`0:09`, `2:14`); any other row `<1m`, `12m`, `1h 42m`, `3d`. A time
 *  always carries a unit or a colon, so a bare number in the slot is always a count of asks. */
export function slotTime(ms: number, state: MarkState): string {
  const m = Math.floor(Math.max(0, ms) / 60_000);
  if (state === 'work') return `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}`;
  if (m < 1) return '<1m';
  if (m < 60) return `${m}m`;
  if (m < 1440) return m % 60 ? `${Math.floor(m / 60)}h ${m % 60}m` : `${Math.floor(m / 60)}h`;
  return `${Math.floor(m / 1440)}d`;
}

const MARK_WORD: Record<MarkState, Key> = { need: 'rowMark.need', fail: 'rowMark.fail', work: 'rowMark.work', done: 'rowMark.done', idle: 'rowMark.idle', old: 'rowMark.old' };

/** The tabular right column `[time] [mark]`, with one label ("Needs you · 12m"). `asks` of 2 or more shows in place of the
 *  time (`2 [A2]`); `ms` absent (a time the core never sent) leaves the time empty and the label the state word. */
export function RowSlot({ state, ms, asks = 0, label: customLabel, resumable, t = enT }: { state: MarkState; ms?: number; asks?: number; label?: string; resumable?: boolean; t?: T }) {
  const time = asks >= 2 && state === 'need' ? String(asks) : ms === undefined ? '' : slotTime(ms, state);
  const label = customLabel ?? (asks >= 2 && state === 'need' ? t('rowMark.needAsks', { n: asks }) : resumable ? `${t('mw.status.resumable')} · ${time || '—'}` : t(MARK_WORD[state], { time: time || '—' }));
  return (
    <span className="rslot" data-mark={state} role="img" aria-label={label} title={label}>
      <span className="rslot-t">{time}</span>
      <StatusMark state={state} />
    </span>
  );
}
