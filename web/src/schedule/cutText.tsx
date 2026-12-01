// A card's text in three lines until "Show all" (`.sched-ctask`), and the rule for a yes that stores or runs all of
// that text: a cut text is read first. One place for the schedule card's task and the proposal card's reason (the
// playbook's change line, whose Apply sets the rules).
import { useLayoutEffect, useRef, useState } from 'react';
import type { T } from '../tree/DecisionLine';

export type CutText = ReturnType<typeof useCutText>;

export function useCutText(text: string) {
  const [all, setAll] = useState(false);
  // The toggle shows only for a text that does not fit its three lines.
  const [cut, setCut] = useState(false);
  // The text the user opened with "Show all": the yes of a cut text waits for it, and a reworded text waits again.
  const [read, setRead] = useState('');
  const words = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    const el = words.current;
    if (!el || all) return;
    // Measured again on every size change: a card drawn in a hidden tab measures 0 by 0 (nothing looks cut), and a
    // column narrowed later cuts a text that fitted. Without it such a card had no "Show all" and a live yes.
    const measure = () => setCut(el.scrollHeight > el.clientHeight + 1);
    measure();
    const sized = new ResizeObserver(measure);
    sized.observe(el);
    return () => sized.disconnect();
  }, [text, all]);
  return { text, words, all, cut, unread: cut && !all && read !== text, toggle: () => (setRead(text), setAll(!all)) };
}

/** The text and, when it is cut or open, its "Show all" / "Show less". */
export function CutWords({ of, t }: { of: CutText; t: T }) {
  if (!of.text) return null;
  return (
    <>
      <p ref={of.words} className="sched-ctask" data-all={of.all || undefined}>
        {of.text}
      </p>
      {(of.cut || of.all) && (
        <button type="button" className="sched-more" aria-expanded={of.all} onClick={of.toggle}>
          {t(of.all ? 'schedule.card.showLess' : 'schedule.card.showAll')}
        </button>
      )}
    </>
  );
}

/** A yes that waits while `why` says what to read first. aria-disabled, not disabled: the button keeps its focus and
 *  its tooltip, which says why it does nothing; the click handler itself refuses. */
export const waitsFor = (why: string | undefined, act: () => void) => ({ 'aria-disabled': !!why || undefined, 'aria-description': why, 'data-tip': why, onClick: () => (why ? undefined : act()) });
