// The Diff's quote controls: a + on each line of the new file (a removed line has no number in the file to name), and
// one "+ Quote L42–L61" button on the last line of a picked range.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { focusRangeButton, lineSelect, type LineAt, type LineRange } from '../chat/lineSelect';
import '../chat/quote.css';
import { Icon } from '../icons/Icon';
import type { T } from '../i18n';

export interface QuoteCell {
  /** The new file's line number, on the cells a drag or click picks it by. */
  at?: number;
  picked: boolean;
  plus: ReactNode;
  action: ReactNode;
}

const lineAt: LineAt = (e) => {
  const el = e.target as Element;
  const line = el.closest<HTMLElement>('[data-qline]');
  return line && { n: Number(line.dataset.qline), gutter: !!el.closest('td.n') };
};
const NONE: QuoteCell = { picked: false, plus: null, action: null };

/** `key`: changes with the shown lines, so a picked range never outlives them. */
export function useQuoteLines(quote: ((from: number, to: number) => void) | undefined, key: string, t: T) {
  const [el, ref] = useState<HTMLElement | null>(null);
  const [range, setRange] = useState<LineRange | null>(null);
  const drop = useRef(() => {});
  const on = !!quote;
  useEffect(() => {
    if (!el || !on) return;
    const sel = lineSelect(el, lineAt, setRange);
    drop.current = sel.clear;
    return () => {
      sel.dispose();
      setRange(null);
    };
  }, [el, on, key]);
  const take = (from: number, to: number) => {
    window.getSelection()?.removeAllRanges();
    drop.current();
    quote?.(from, to);
  };
  const cell = (n: number | null | undefined): QuoteCell => {
    if (!quote || n == null) return NONE;
    const label = t('quote.line', { n });
    return {
      at: n,
      picked: !!range && n >= range[0] && n <= range[1],
      plus: (
        <button type="button" className="qadd" data-quote-line={n} aria-label={label} data-tip={label} onClick={() => take(n, n)}>
          {/* The span keeps the 15px of the line's buttons: an icon as a button's only child gets the 24px floor. */}
          <span>
            <Icon name="plus" size={10} />
          </span>
        </button>
      ),
      action:
        range && range[1] === n && range[0] < n ? (
          <button type="button" className="qrange" ref={focusRangeButton} onClick={() => take(range[0], range[1])}>
            {t('quote.range', { from: range[0], to: range[1] })}
          </button>
        ) : null,
    };
  };
  return { ref, cell };
}
