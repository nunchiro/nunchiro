// The one popover for agent, model and thinking level: a rail of agents, their models with a search box, and the levels.
// The composer's chip (Picker.tsx) and the start screen's (chat/LandingChips.tsx) give it rows; what a pick does is theirs.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKey, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { Icon } from '../icons/Icon';
import { useHtmlLangT } from '../i18n/lib/useHtmlLangT';
import { composing, imeKey } from '../keys';
import { PLAIN } from '../plainText';
import { trapTab } from '../useTrap';
import { toggleFavorite, useFavorites } from './favorites';

export type ModelRow = {
  /** "<agent>:<value>", also the favorite's stored name. */
  key: string;
  label: string;
  checked: boolean;
  pick: () => void;
  pill?: ReactNode;
  /** What a Default row currently runs as. */
  note?: string;
  data?: string;
};
export type AgentTab = {
  id: string;
  name: string;
  logo: ReactNode;
  heading?: string;
  /** Why this tab's rows do something other than pick a model. */
  explain?: string;
  rows: ModelRow[];
  /** Rows that sit behind Show more under their own heading. */
  extra?: { heading: string; rows: ModelRow[] };
  actions?: { id: string; label: string; run: () => void }[];
};
export type LevelRow = { key: string; label: string; checked: boolean; pick: () => void; pill?: ReactNode; data?: string };

type Props = {
  anchor: RefObject<HTMLElement | null>;
  label: string;
  tabs: AgentTab[];
  /** The agent the popover opens on. */
  agent: string;
  /** A line above the models and the levels (a switch that waits for the turn to end). */
  notice?: string;
  /** The chosen model's short name, a heading for the levels, the levels, and what follows them (switches, help). */
  effort: { model: string; heading?: string; levels: LevelRow[]; more?: ReactNode; empty?: string };
  footer?: ReactNode;
  /** Opened by keyboard: the focus moves in. A pointer open leaves it (a Hangul composition in the composer stays). */
  focus: boolean;
  onClose: (refocus: boolean) => void;
  /** The tab shown, as the user moves between them. */
  onView?: (id: string) => void;
};

/** More models than this fold behind Show more. */
const FOLD = 7;
const QUICK = 8;
const MODEL_ITEMS = '[role="menuitemradio"], [role="menuitem"]';
const LEVEL_ITEMS = '[role="menuitemradio"], [role="menuitem"], [role="menuitemcheckbox"]';
// Octicons star-16 and star-fill-16 (MIT, Copyright (c) GitHub Inc.; the notice is in icons/Icon.tsx).
const STAR =
  'M8 .25a.75.75 0 0 1 .673.418l1.882 3.815 4.21.612a.75.75 0 0 1 .416 1.279l-3.046 2.97.719 4.192a.751.751 0 0 1-1.088.791L8 12.347l-3.766 1.98a.75.75 0 0 1-1.088-.79l.72-4.194L.818 6.374a.75.75 0 0 1 .416-1.28l4.21-.611L7.327.668A.75.75 0 0 1 8 .25Zm0 2.445L6.615 5.5a.75.75 0 0 1-.564.41l-3.097.45 2.24 2.184a.75.75 0 0 1 .216.664l-.528 3.084 2.769-1.456a.75.75 0 0 1 .698 0l2.77 1.456-.53-3.084a.75.75 0 0 1 .216-.664l2.24-2.183-3.096-.45a.75.75 0 0 1-.564-.41L8 2.694Z';
const STAR_FILL =
  'M8 .25a.75.75 0 0 1 .673.418l1.882 3.815 4.21.612a.75.75 0 0 1 .416 1.279l-3.046 2.97.719 4.192a.751.751 0 0 1-1.088.791L8 12.347l-3.766 1.98a.75.75 0 0 1-1.088-.79l.72-4.194L.818 6.374a.75.75 0 0 1 .416-1.28l4.21-.611L7.327.668A.75.75 0 0 1 8 .25Z';
const Star = ({ on }: { on: boolean }) => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
    <path d={on ? STAR_FILL : STAR} />
  </svg>
);

/** A dialog that is not this popover and does not hold its chip: its keys and focus are its own. */
const otherDialog = (target: EventTarget | null, box: HTMLElement | null, chip: HTMLElement | null) => {
  const d = (target as HTMLElement | null)?.closest?.('dialog, [role="dialog"], [role="alertdialog"]');
  return !!d && d !== box && !d.contains(chip);
};

// ⌘1 to ⌘8 are also the window's tab jumps. This listener is added as the module loads, before the window's own, so
// stopping the event here keeps the open popover's pick from switching tabs as well.
let quick: ((n: number, e: KeyboardEvent) => void) | null = null;
if (typeof window !== 'undefined')
  window.addEventListener(
    'keydown',
    (e) => {
      const n = e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey && !composing(e) ? /^Digit([1-8])$/.exec(e.code)?.[1] : undefined;
      if (n) quick?.(Number(n), e);
    },
    true,
  );

export function ModelPopover({ anchor, label, tabs, agent, notice, effort, footer, focus, onClose, onView }: Props) {
  const t = useHtmlLangT();
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState(agent);
  const [query, setQuery] = useState('');
  const [more, setMore] = useState(false);
  const favorites = useFavorites();
  const close = useRef(onClose);
  close.current = onClose;
  const holdsFocus = useRef(false);
  // Every close path goes through here once: two events before the next render (an outside press, then a focus change)
  // must not close twice.
  const closed = useRef(false);
  useEffect(() => {
    closed.current = false;
    return () => void (closed.current = true);
  }, []);
  const dismiss = (refocus: boolean) => {
    if (closed.current) return;
    closed.current = true;
    close.current(refocus);
  };
  const show = (id: string) => {
    setView(id);
    onView?.(id);
    setQuery('');
    setMore(false);
  };

  // Above the chip when it has the room, else on the roomier side; always inside the window. Fixed on <body>: a composer
  // is a size container, which would hold and clip a popover drawn inside it.
  const place = () => {
    const el = box.current;
    const at = anchor.current?.getBoundingClientRect();
    if (!el || !at) return;
    const width = Math.min(560, window.innerWidth - 16);
    const above = at.top - 14;
    const below = window.innerHeight - at.bottom - 14;
    const up = above >= 360 || above >= below;
    el.style.width = `${width}px`;
    el.style.left = `${Math.max(8, Math.min(at.right - width, window.innerWidth - 8 - width))}px`;
    el.style.top = up ? 'auto' : `${at.bottom + 6}px`;
    el.style.bottom = up ? `${window.innerHeight - at.top + 6}px` : 'auto';
    el.style.setProperty('--pk-room', `${Math.min(520, up ? above : below)}px`);
  };
  useLayoutEffect(() => {
    place();
    // A row that left the list (a star taken away in Favorites) must not leave the keys nowhere.
    if (holdsFocus.current && document.activeElement === document.body) box.current?.focus();
  });
  useEffect(() => {
    window.addEventListener('resize', place);
    // A composer that grows a line moves its chip without a window resize.
    const watch = new ResizeObserver(place);
    if (anchor.current) watch.observe(anchor.current);
    if (anchor.current?.parentElement) watch.observe(anchor.current.parentElement);
    return () => {
      window.removeEventListener('resize', place);
      watch.disconnect();
    };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (focus) (box.current?.querySelector<HTMLElement>('[data-menu="model"] [role="menuitemradio"][aria-checked="true"]') ?? box.current?.querySelector<HTMLElement>(`[data-menu="model"] :is(${MODEL_ITEMS})`))?.focus();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    const mine = (x: EventTarget | null) => !!x && (box.current?.contains(x as Node) || anchor.current?.contains(x as Node));
    const away = (e: PointerEvent) => !mine(e.target) && dismiss(false);
    const keys = (e: KeyboardEvent) => {
      if (otherDialog(e.target, box.current, anchor.current)) return;
      // A composing Escape or Enter belongs to the input method.
      if (e.code === 'Escape' && !imeKey(e)) {
        e.preventDefault();
        e.stopPropagation(); // this Escape closes the popover only, not the turn or what is behind it
        if (!e.repeat) dismiss(!!box.current?.contains(document.activeElement));
      } else if ((e.code === 'Enter' || e.code === 'NumpadEnter') && !imeKey(e) && !mine(e.target) && !(e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey)) {
        dismiss(false); // a send from the composer goes after the picks made here; Shift+Enter is a newline, not a send
      }
    };
    const focused = (e: FocusEvent) => otherDialog(e.target, box.current, anchor.current) && dismiss(false);
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', keys, true);
    document.addEventListener('focusin', focused);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      document.removeEventListener('keydown', keys, true);
      document.removeEventListener('focusin', focused);
    };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const needle = query.trim().toLowerCase();
  const every = tabs.flatMap((tab) => [...tab.rows, ...(tab.extra?.rows ?? [])].map((row) => ({ row, tab })));
  const tab = tabs.find((x) => x.id === view);
  const listed = needle
    ? every.filter(({ row, tab }) => `${row.label} ${tab.name} ${row.key}`.toLowerCase().includes(needle))
    : view === 'fav'
      ? every.filter(({ row }) => favorites.includes(row.key))
      : [];
  const own = !needle && tab ? tab.rows.filter((r, i) => more || i < FOLD || r.checked) : [];
  const spare = !needle && tab ? (tab.extra?.rows ?? []) : [];
  const spared = more ? spare : spare.filter((r) => r.checked);
  const folds = !needle && !!tab && (tab.rows.length > FOLD || spare.length > 0);
  const actions = needle ? tabs.flatMap((x) => x.actions ?? []).filter((a) => a.label.toLowerCase().includes(needle)) : (tab?.actions ?? []);
  const drawn = needle || view === 'fav' ? listed.map((x) => x.row) : [...own, ...spared];

  useEffect(() => {
    const handler = (n: number, e: KeyboardEvent) => {
      if (otherDialog(e.target, box.current, anchor.current) || n > QUICK) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      drawn[n - 1]?.pick();
    };
    quick = handler;
    return () => void (quick === handler && (quick = null));
  });

  const current = drawn.find((r) => r.checked) ?? drawn[0];
  const level = effort.levels.find((l) => l.checked) ?? effort.levels[0];

  const row = (r: ModelRow, logo?: ReactNode) => {
    const at = drawn.indexOf(r);
    const starred = favorites.includes(r.key);
    return (
      <li key={r.key} role="none" className="pk-row">
        <button type="button" role="menuitemradio" aria-checked={r.checked} tabIndex={r === current ? 0 : -1} data-value={r.data} data-digit={at < QUICK ? at + 1 : undefined} onClick={r.pick}>
          {logo}
          <span className="pk-lab">{r.label}</span>
          {r.note && <span className="pk-val">{r.note}</span>}
          {r.pill}
          <span className="pk-tick" aria-hidden>
            {r.checked ? '✓' : ''}
          </span>
        </button>
        <button type="button" role="menuitemcheckbox" className="pk-star" aria-checked={starred} aria-label={t('pk.favorite', { model: r.label })} tabIndex={-1} onClick={() => toggleFavorite(r.key)}>
          <Star on={starred} />
        </button>
        <span className="pk-kbd" aria-hidden>
          {at < QUICK ? `⌘${at + 1}` : ''}
        </span>
      </li>
    );
  };

  // Arrows move within a column and between columns; a digit on a row picks it (physical keys, so a Korean input source
  // changes nothing); Tab stays in the popover.
  const keys = (e: ReactKey) => {
    const el = e.target as HTMLElement;
    if (e.code === 'Tab') return trapTab(box.current, e);
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const go = (sel: string) => {
      const next = box.current?.querySelector<HTMLElement>(sel);
      if (next) (e.preventDefault(), next.focus());
    };
    const toList = () => go('.pk-list [role="menuitemradio"][tabindex="0"], .pk-list [role="menuitem"]');
    if (el.matches('.pk-q input')) {
      // Arrow keys carry keyCode 229 on macOS, so only `isComposing` tells a composing ArrowDown from a plain one.
      if (e.code === 'ArrowDown' && !composing(e.nativeEvent)) toList();
      else if ((e.code === 'Enter' || e.code === 'NumpadEnter') && !imeKey(e)) (e.preventDefault(), (drawn[0]?.pick ?? actions[0]?.run)?.());
      return;
    }
    const column = el.closest<HTMLElement>('.pk-rail, .pk-list, .pk-levels');
    if (!column) return;
    const digit = e.shiftKey ? undefined : /^Digit([1-8])$/.exec(e.code)?.[1];
    if (digit && column.matches('.pk-list')) return (e.preventDefault(), void column.querySelector<HTMLElement>(`[data-digit="${digit}"]`)?.click());
    const items = [...column.querySelectorAll<HTMLElement>(column.matches('.pk-rail') ? '[role="tab"]' : column.matches('.pk-list') ? MODEL_ITEMS : LEVEL_ITEMS)];
    const star = el.matches('.pk-star');
    const at = items.indexOf(star ? (el.previousElementSibling as HTMLElement) : el);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 }[e.code];
    if (to !== undefined) {
      e.preventDefault();
      const next = items[(to + items.length) % items.length];
      next?.focus();
      if (column.matches('.pk-rail') && next?.dataset.rail) show(next.dataset.rail);
    } else if (e.code === 'ArrowRight') {
      if (column.matches('.pk-rail')) toList();
      else if (column.matches('.pk-list') && !star && el.nextElementSibling?.matches('.pk-star')) (e.preventDefault(), (el.nextElementSibling as HTMLElement).focus());
      else if (column.matches('.pk-list')) go('.pk-levels [tabindex="0"]');
    } else if (e.code === 'ArrowLeft') {
      if (column.matches('.pk-levels')) toList();
      else if (star) (e.preventDefault(), (el.previousElementSibling as HTMLElement).focus());
      else if (column.matches('.pk-list')) go('.pk-rail [tabindex="0"]');
    }
  };

  const railTab = (id: string, name: string, logo: ReactNode) => (
    <button key={id} type="button" role="tab" className="pk-tab" data-rail={id} aria-selected={!needle && view === id} aria-label={name} title={name} tabIndex={view === id ? 0 : -1} onClick={() => show(id)}>
      {logo}
    </button>
  );
  const items = drawn.length > 0 || actions.length > 0 || folds;

  return createPortal(
    <div
      className="pk-menu pk-pop"
      role="dialog"
      aria-label={label}
      ref={box}
      tabIndex={-1}
      onKeyDown={keys}
      // A press keeps the focus where it was (the composer), except in the search box, which needs it.
      onMouseDown={(e) => (e.target as HTMLElement).closest('.pk-q') || e.preventDefault()}
      onFocus={() => (holdsFocus.current = true)}
      onBlur={(e) => e.relatedTarget && !box.current?.contains(e.relatedTarget as Node) && (holdsFocus.current = false)}
    >
      <div className="pk-body">
        <div className="pk-rail" role="tablist" aria-orientation="vertical" aria-label={t('composer.landing.agent')}>
          {railTab('fav', t('pk.favorites'), <Star on />)}
          {tabs.map((x) => railTab(x.id, x.name, x.logo))}
        </div>
        <div className="pk-mid">
          <label className="pk-q">
            <Icon name="search" size={14} />
            <input {...PLAIN} type="text" value={query} placeholder={`${t('pk.search')}…`} aria-label={t('pk.search')} onChange={(e) => setQuery(e.target.value)} />
          </label>
          <div className="pk-scroll">
            {!needle && tab?.explain && <p className="pk-help">{tab.explain}</p>}
            {items ? (
              <ul className="pk-list" role="menu" data-menu="model" aria-label={t('mw.picker.modelMenu')}>
                {notice && (
                  <li role="presentation" className="pk-help">
                    {notice}
                  </li>
                )}
                {!needle && tab?.heading && (
                  <li role="presentation" className="pk-group">
                    {tab.heading}
                  </li>
                )}
                {needle || view === 'fav' ? listed.map((x) => row(x.row, x.tab.logo)) : own.map((r) => row(r))}
                {!needle && !more && spared.map((r) => row(r))}
                {!needle && more && spare.length > 0 && (
                  <li role="none">
                    <ul role="group" data-menu="more" aria-label={tab!.extra!.heading}>
                      <li role="presentation" className="pk-group">
                        {tab!.extra!.heading}
                      </li>
                      {spare.map((r) => row(r))}
                    </ul>
                  </li>
                )}
                {folds && (
                  <li role="none">
                    <button type="button" role="menuitem" data-item="more" className="pk-fold" aria-expanded={more} tabIndex={drawn.length ? -1 : 0} onClick={() => setMore(!more)}>
                      <Icon name="chevron-down" size={12} />
                      <span className="pk-lab">{more ? t('pk.showLess') : t('pk.more')}</span>
                    </button>
                  </li>
                )}
                {actions.map((a, i) => (
                  <li key={a.id} role="none">
                    <button type="button" role="menuitem" data-item={a.id} tabIndex={!drawn.length && !folds && i === 0 ? 0 : -1} onClick={a.run}>
                      <span className="pk-lab">{a.label}</span>
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="pk-empty">{t(needle ? 'pk.noMatch' : view === 'fav' ? 'pk.noFavorites' : 'pk.noModels')}</p>
            )}
          </div>
        </div>
        <div className="pk-eff">
          <div className="pk-eh">
            <span>{t('pk.level')}</span>
            <b title={effort.model}>{effort.model}</b>
          </div>
          {effort.levels.length > 0 || effort.more ? (
            <ul className="pk-levels" role="menu" data-menu="effort" aria-label={t('mw.picker.effortMenu')}>
              {notice && (
                <li role="presentation" className="pk-help">
                  {notice}
                </li>
              )}
              {effort.heading && (
                <li role="presentation" className="pk-group">
                  {effort.heading}
                </li>
              )}
              {effort.levels.map((l) => (
                <li key={l.key} role="none">
                  <button type="button" role="menuitemradio" aria-checked={l.checked} tabIndex={l === level ? 0 : -1} data-value={l.data} onClick={l.pick}>
                    <span className="pk-lab">{l.label}</span>
                    {l.pill}
                    <span className="pk-tick" aria-hidden>
                      {l.checked ? '✓' : ''}
                    </span>
                  </button>
                </li>
              ))}
              {effort.more}
            </ul>
          ) : (
            <p className="pk-help">{effort.empty ?? t('pk.ownLevel')}</p>
          )}
        </div>
      </div>
      <div className="pk-ft">
        <span>
          <kbd>⌘1–8</kbd>
          {t('pk.keyPick')}
        </span>
        <span>
          <kbd>↑↓</kbd>
          {t('pk.keyMove')}
        </span>
        <span>
          <kbd>esc</kbd>
          {t('pk.keyClose')}
        </span>
        {footer}
      </div>
    </div>,
    document.body,
  );
}

/** A level's name in the window's language; a word the list does not know (an agent's own) stays as it is. */
export function useLevelName() {
  const t = useHtmlLangT();
  return (value: string | null) => {
    if (value === null) return t('mw.picker.defaultRow');
    return ['low', 'medium', 'high', 'xhigh', 'max', 'ultra'].includes(value) ? t(`pk.level.${value}` as 'pk.level.low') : value;
  };
}

/** The model's name without its maker, for the narrow levels column. */
export const shortName = (label: string) => label.replace(/^(Gemini |Claude |GPT-)/, '');
