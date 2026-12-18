// The small parts the Mac apps page and a bot's own page share: the app's icon, a bot's chip, and the popover that sets
// how the bot starts in the app.
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import type { CoreClient } from '../../api';
import { plain } from '../../chat/pending';
import { Icon } from '../../icons/Icon';
import type { Key, T } from '../../i18n';
import type { HandsProfile } from '../../wire/hands.gen';
import { appIcon, type Change, type MacApp } from './macApps';
import './mac-apps.css';

export const PROFILE: Record<HandsProfile, Key> = { careful: 'hands.apps.careful', smooth: 'hands.apps.smooth', trusted_app: 'hands.apps.trusted' };

export function AppIcon({ core, bundle, size }: { core: CoreClient; bundle: string; size: number }) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    setUrl(null);
    void appIcon(core, bundle).then((u) => live && setUrl(u));
    return () => void (live = false);
  }, [core, bundle]);
  const style = { '--ma-icon': `${size}px` } as CSSProperties;
  if (url) return <img className="ma-icon" style={style} src={url} alt="" draggable={false} onError={() => setUrl(null)} />;
  return (
    <span className="ma-icon none" style={style} aria-hidden data-no-icon>
      <Icon name="apps" size={size > 24 ? 16 : 12} />
    </span>
  );
}

/** How a bot starts in an app, in words. Auto never goes past Smooth, so a Trusted app says it. */
export const startWord = (t: T, app: MacApp, auto: boolean) => t(!auto ? 'hands.apps.ask' : app.profile === 'trusted_app' ? 'hands.apps.autoCapped' : 'hands.apps.auto');

/** A button and the menu under it: arrows move, Escape and Tab close, a click elsewhere closes. It stays inside the page
 *  that scrolls, so it opens upward or moves left when there is no room. */
export function Pop({ label, title, className, trigger, end, narrow, disabled, describedBy, mark, children }: { label: string; title?: string; className: string; trigger: ReactNode; end?: boolean; narrow?: boolean; disabled?: boolean; describedBy?: string; mark?: string; children: (close: () => void) => ReactNode }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const id = useId();
  const items = () => [...(menu.current?.querySelectorAll<HTMLButtonElement>('button:not(:disabled)') ?? [])];
  const close = () => {
    setOpen(false);
    button.current?.focus();
  };
  useLayoutEffect(() => {
    if (open) (menu.current?.querySelector<HTMLElement>('[aria-checked="true"]') ?? items()[0] ?? menu.current)?.focus({ preventScroll: true });
  }, [open]);
  // After every draw: a menu that reads its rows from the core is taller once they are there.
  useLayoutEffect(() => {
    const box = menu.current;
    if (!open || !box) return;
    box.removeAttribute('data-up');
    box.style.removeProperty('--ma-shift');
    let page = root.current!.parentElement;
    while (page && !/auto|scroll/.test(getComputedStyle(page).overflowY)) page = page.parentElement;
    const room = (page ?? document.documentElement).getBoundingClientRect();
    const at = box.getBoundingClientRect();
    const from = button.current!.getBoundingClientRect();
    if (at.bottom > Math.min(room.bottom, window.innerHeight) && from.top - at.height > room.top) box.setAttribute('data-up', '');
    const over = Math.max(0, at.right - Math.min(room.right, window.innerWidth)) || Math.min(0, at.left - room.left);
    if (over) box.style.setProperty('--ma-shift', `${-over}px`);
  });
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const key = (e: KeyboardEvent) => {
    if (!open || e.nativeEvent.isComposing) return;
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    const to = e.key === 'ArrowDown' ? at + 1 : e.key === 'ArrowUp' ? at - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : null;
    if (e.key === 'Escape') (e.preventDefault(), e.stopPropagation(), close()); // not the window's own Escape
    else if (e.key === 'Tab') setOpen(false);
    else if (to !== null) (e.preventDefault(), all.at(to % all.length)?.focus());
  };
  return (
    <span className="ma-pop-at" ref={root} onKeyDown={key}>
      <button type="button" ref={button} className={className} aria-label={label} title={title} aria-haspopup="menu" aria-expanded={open} aria-controls={open ? id : undefined} aria-describedby={describedBy} data-ma={mark} disabled={disabled} onClick={() => setOpen(!open)}>
        {trigger}
      </button>
      {open && (
        <div className={`ma-pop${narrow ? ' narrow' : ''}`} id={id} role="menu" tabIndex={-1} aria-label={label} data-end={end || undefined} ref={menu}>
          {children(close)}
        </div>
      )}
    </span>
  );
}

/** One line of a `Pop`: a choice when `checked` is given, else an action. */
export function Item({ checked, danger, icon, label, note, run }: { checked?: boolean; danger?: boolean; icon?: ReactNode; label: string; note?: string; run: () => void }) {
  return (
    <button type="button" className={`ma-item${danger ? ' bad' : ''}`} role={checked === undefined ? 'menuitem' : 'menuitemradio'} aria-checked={checked} onClick={run}>
      {icon ?? <span className="ma-tick">{checked && <Icon name="check" size={12} />}</span>}
      <span>
        {label}
        {note && <small>{note}</small>}
      </span>
    </button>
  );
}

/** One bot in one app: the chip says how the bot starts there, its menu changes that. */
export function StartChip({ t, app, bot, who, auto, icon, name, more, children, change, onRemove }: { t: T; app: MacApp; bot: string; who: string; auto: boolean; icon: ReactNode; name: string; more?: string; children?: (close: () => void) => ReactNode; change: (c: Change) => void; onRemove: () => void }) {
  const word = startWord(t, app, auto);
  const at = { bot: who, app: plain(app.name) };
  const set = (start: 'auto' | 'ask') => change({ kind: 'bot', bundle_id: app.bundle_id, bot, start });
  return (
    <Pop
      className={`ma-chip ${auto ? 'auto' : 'ask'}`}
      label={t('hands.apps.chip', { ...at, start: word })}
      mark={`${app.bundle_id}:${bot}`}
      trigger={
        <>
          {icon}
          <span className="ma-nm">{name}</span>
          <i>· {word}</i>
          {more && <i>· {more}</i>}
        </>
      }
    >
      {(close) => (
        <>
          <p>{t('hands.apps.botIn', at)}</p>
          <Item checked={auto} label={t('hands.apps.auto')} note={t('hands.apps.autoWhat')} run={() => (close(), auto || set('auto'))} />
          <Item checked={!auto} label={t('hands.apps.ask')} note={t('hands.apps.askWhat')} run={() => (close(), auto && set('ask'))} />
          <hr />
          {children?.(close)}
          <Item danger label={t('hands.apps.botRemove')} run={() => (close(), onRemove())} />
        </>
      )}
    </Pop>
  );
}
