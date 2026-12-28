// Text selected in one answer gets a "+ Quote" button beside it, which puts the words in the composer as a chip. Drawn in
// the answer's own row, so it scrolls with the words.
import { useEffect, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import type { T } from '../i18n';
import type { Session } from '../types';
import { useQuoteWords } from './quote';

/** Controls between the words. The name of a file is a button too, but a word of the answer. */
const CONTROLS = 'button:not(.mdpath), .ch2';
const elementOf = (n: Node) => (n instanceof Element ? n : n.parentElement);

/** The selection when it stays inside one answer in `root`, and the place beside its last line. */
function inAnswer(root: HTMLElement | null) {
  const sel = window.getSelection();
  if (!root || !sel?.rangeCount || sel.isCollapsed) return null;
  const range = sel.getRangeAt(0).cloneRange();
  const answer = elementOf(range.startContainer)?.closest('.message-row > .md, .message-row > .unote > .md');
  const row = answer?.closest<HTMLElement>('.crow');
  if (!answer || !row || !root.contains(row)) return null;
  if (!answer.contains(range.endContainer)) {
    // A triple click on the last paragraph ends at the start of the next row: only buttons lie between.
    const past = range.cloneRange();
    past.setStartAfter(answer);
    const words = past.cloneContents();
    words.querySelectorAll(CONTROLS).forEach((b) => b.remove());
    if (words.textContent?.trim()) return null;
    range.setEnd(answer, answer.childNodes.length);
  }
  const last = [...range.getClientRects()].filter((r) => r.width > 1).at(-1);
  const text = wordsOf(range); // read now: an answer that is drawn again takes the range with it
  if (!last || !text) return null;
  const box = row.getBoundingClientRect();
  return { text, row, x: Math.max(0, Math.min(last.right - box.left + 8, box.width - 90)), y: (last.top + last.bottom) / 2 - box.top - 9 };
}

/** The words as they are drawn, without a code block's header: the selection's own text has that in it. */
function wordsOf(range: Range) {
  const el = document.createElement('div');
  el.className = 'md';
  // It needs a layout, not a place on the screen; a part of a code block keeps its line breaks.
  el.style.cssText = `position: fixed; left: -9999px${elementOf(range.commonAncestorContainer)?.closest('pre') ? '; white-space: pre' : ''}`;
  el.append(range.cloneContents());
  el.querySelectorAll(CONTROLS).forEach((x) => x.remove());
  document.body.append(el);
  const text = el.innerText.replace(/\xa0/g, ' ').replace(/\n{3,}/g, '\n\n').replace(/^\s*\n|\s+$/g, '');
  el.remove();
  return text;
}

export function SelectionQuote({ session, scroller, t }: { session: Session; scroller: RefObject<HTMLElement | null>; t: T }) {
  const quote = useQuoteWords(session);
  const [at, setAt] = useState<ReturnType<typeof inAnswer>>(null);
  const button = useRef<HTMLButtonElement>(null);
  const on = !!quote;
  useEffect(() => {
    if (!on) return;
    let pressed = false;
    let wait: ReturnType<typeof setTimeout> | undefined;
    // WebKit drops the selection when the button takes the focus: the button then keeps the words it has.
    const look = () => {
      if (!button.current || document.activeElement !== button.current) setAt(pressed ? null : inAnswer(scroller.current));
    };
    // A long selection takes a frame to read: only once it rests, and no old words can be pressed until then.
    const rest = () => {
      if (button.current && document.activeElement === button.current) return;
      setAt(null);
      clearTimeout(wait);
      wait = setTimeout(look, 50);
    };
    const down = (e: PointerEvent) => void (pressed = e.button === 0 && !button.current?.contains(e.target as Node));
    const up = () => ((pressed = false), setTimeout(look)); // a click ends the selection after its pointerup
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setAt(null);
      // Straight to the button: WebKit drops the selection, and the button with it, when Tab stops anywhere else first.
      if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.defaultPrevented && button.current && document.activeElement !== button.current) (e.preventDefault(), button.current.focus());
    };
    const events = [['selectionchange', rest], ['pointerdown', down], ['pointerup', up], ['pointercancel', up], ['keydown', key]] as [string, EventListener][];
    const off = new AbortController();
    events.forEach(([name, f]) => document.addEventListener(name, f, { signal: off.signal }));
    window.addEventListener('resize', look, { signal: off.signal });
    return () => (off.abort(), clearTimeout(wait), setAt(null));
  }, [on, scroller]);
  if (!at || !quote) return null;
  const take = () => {
    window.getSelection()?.removeAllRanges();
    setAt(null);
    quote(at.text);
  };
  return createPortal(
    <button ref={button} type="button" className="tosel" style={{ left: at.x, top: at.y }} onMouseDown={(e) => e.preventDefault()} onClick={take} onBlur={() => setAt(null)}>
      {t('quote.add')}
    </button>,
    at.row,
  );
}
