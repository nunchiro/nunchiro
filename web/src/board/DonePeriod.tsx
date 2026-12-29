// The period of Done: a quiet button and its popover with three choices and a calendar. The choice is a view of this window
// (views.ts `donePeriod`); no setting of the core changes. In a portal, because the grids and the list scroll and clip.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { Icon } from '../icons/Icon';
import { trapTab } from '../useTrap';
import type { T } from './Board';
import { addDays, addMonths, dateOf, dayOf, DAYS, monthOf, type Period } from './period';
import './period.css';

const lang = () => document.documentElement.lang || 'en';
const format = (day: string, o: Intl.DateTimeFormatOptions) => dateOf(day).toLocaleDateString(lang(), o);

function periodLabel(t: T, period: Period, now: number): string {
  if (period === 1) return t('board.done.today');
  if (typeof period === 'number') return t('board.done.days', { n: period });
  const [from, to] = [dateOf(period.from), dateOf(period.to)];
  const year = new Date(now).getFullYear();
  const old = from.getFullYear() !== year || to.getFullYear() !== year;
  return new Intl.DateTimeFormat(lang(), { day: 'numeric', month: 'short', ...(old && { year: 'numeric' }) }).formatRange(from, to);
}

interface Props {
  t: T;
  value: Period;
  now: number;
  onChange: (period: Period) => void;
}

export function DonePeriod(props: Props) {
  const { t, value, now } = props;
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const label = periodLabel(t, value, now);
  return (
    <>
      <button ref={button} type="button" className="bper" aria-haspopup="dialog" aria-expanded={open} aria-label={`${t('board.done.period')}: ${label}`} onClick={() => setOpen(!open)}>
        <span>{label}</span> <Icon name="triangle-down" size={10} />
      </button>
      {open && button.current && <PeriodDialog {...props} anchor={button.current} onClose={(back) => (setOpen(false), back && button.current?.focus())} />}
    </>
  );
}

function PeriodDialog({ t, value, now, onChange, anchor, onClose }: Props & { anchor: HTMLElement; onClose: (back: boolean) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const today = dayOf(new Date(now));
  const range = typeof value === 'object' ? value : null;
  const [first, setFirst] = useState<string | null>(null);
  // The one day that Tab reaches; its month is the month shown.
  const [cursor, setCursor] = useState(range && range.to < today ? range.to : today);
  const follow = useRef(false);
  const [at, setAt] = useState({ left: 0, top: 0 });
  const { blanks, days } = monthOf(cursor);

  useLayoutEffect(() => {
    const r = anchor.getBoundingClientRect();
    const { offsetWidth: w, offsetHeight: h } = box.current!;
    const below = r.bottom + 6;
    const top = below + h <= window.innerHeight - 8 ? below : Math.max(8, Math.min(r.top - h - 6, window.innerHeight - h - 8));
    setAt({ left: Math.max(8, Math.min(r.right - w, window.innerWidth - w - 8)), top });
  }, [anchor, days[0]]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    box.current?.querySelector<HTMLElement>('[aria-pressed="true"], [data-day][tabindex="0"]')?.focus();
  }, []);
  useLayoutEffect(() => {
    if (follow.current) box.current?.querySelector<HTMLElement>(`[data-day="${cursor}"]`)?.focus();
    follow.current = false;
  }, [cursor]);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && !anchor.contains(e.target as Node) && close.current(false);
    const esc = (e: globalThis.KeyboardEvent) => e.key === 'Escape' && (e.preventDefault(), e.stopPropagation(), close.current(true));
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', esc, true);
    return () => (document.removeEventListener('pointerdown', away, true), document.removeEventListener('keydown', esc, true));
  }, [anchor]);

  const choose = (period: Period) => (onChange(period), onClose(true));
  const press = (day: string) => {
    if (!first) return setFirst(day);
    const [from, to] = [first, day].sort();
    choose({ from, to });
  };
  const show = (day: string) => setCursor(day > today ? today : day);
  const onKeyDown = (e: KeyboardEvent) => {
    // The Board window hears the keys of this menu too, and would take the focus back.
    if (e.key === 'Tab') return (trapTab(box.current, e), e.stopPropagation());
    if (e.altKey || e.metaKey || e.ctrlKey || e.shiftKey) return;
    const on = e.target as HTMLElement;
    const day = on.dataset.day;
    if (day) {
      const weekday = (dateOf(day).getDay() + 6) % 7;
      const steps: Record<string, string> = { ArrowLeft: addDays(day, -1), ArrowRight: addDays(day, 1), ArrowUp: addDays(day, -7), ArrowDown: addDays(day, 7), Home: addDays(day, -weekday), End: addDays(day, 6 - weekday), PageUp: addMonths(day, -1), PageDown: addMonths(day, 1) };
      const to = steps[e.key];
      if (!to) return;
      follow.current = true;
      show(to);
    } else {
      const step = { ArrowUp: -1, ArrowDown: 1 }[e.key];
      const all = [...box.current!.querySelectorAll<HTMLElement>('[aria-pressed]')];
      const i = all.indexOf(on);
      if (!step || i < 0) return;
      all[i + step]?.focus();
    }
    e.preventDefault();
    e.stopPropagation();
  };
  const [from, to] = first ? [first, first] : range ? [range.from, range.to] : ['', ''];
  return createPortal(
    <div ref={box} className="hpop bperp" role="dialog" aria-label={t('board.done.period')} style={at} onKeyDown={onKeyDown}>
      {DAYS.map((n) => (
        <button key={n} type="button" className="bperi" aria-pressed={!first && value === n} onClick={() => choose(n)}>
          <span aria-hidden>{!first && value === n && <Icon name="check" size={12} />}</span>
          {periodLabel(t, n, now)}
        </button>
      ))}
      <hr />
      <div className="bcalh">
        <b aria-live="polite">{format(cursor, { month: 'long', year: 'numeric' })}</b>
        <button type="button" className="bcalm" data-prev aria-label={t('board.done.prevMonth')} title={t('board.done.prevMonth')} onClick={() => show(addMonths(cursor, -1))}>
          <Icon name="chevron-right" size={12} />
        </button>
        <button type="button" className="bcalm" aria-label={t('board.done.nextMonth')} title={t('board.done.nextMonth')} disabled={days.at(-1)! >= today} onClick={() => show(addMonths(cursor, 1))}>
          <Icon name="chevron-right" size={12} />
        </button>
      </div>
      <div className="bcal">
        {/* Any week gives the names: this one starts on Monday, 1 January 2024. */}
        {Array.from({ length: 7 }, (_, i) => (
          <span key={i} aria-hidden>{format(addDays('2024-01-01', i), { weekday: 'narrow' })}</span>
        ))}
        {days.map((day, i) => (
          <button
            key={day}
            type="button"
            data-day={day}
            data-end={day === from || day === to ? '' : undefined}
            data-in={day > from && day < to ? '' : undefined}
            tabIndex={day === cursor ? 0 : -1}
            disabled={day > today}
            aria-label={format(day, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' })}
            aria-current={day === today ? 'date' : undefined}
            style={i === 0 ? { gridColumnStart: blanks + 1 } : undefined}
            onFocus={() => setCursor(day)}
            onClick={() => press(day)}
          >
            {i + 1}
          </button>
        ))}
      </div>
      <p className="bcalf" role="status">{t(first ? 'board.done.pickLast' : 'board.done.pickFirst')}</p>
    </div>,
    document.body,
  );
}
