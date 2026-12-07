// M2 BRD-3: in-place title rename input for manual task cards (Enter or blur saves, Escape cancels, empty reverts).
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { PLAIN } from '../plainText';
import type { T } from './Board';
import { imeEnter } from './CardEditor';

const MAX_TITLE_BYTES = 256;
const bytes = (s: string) => new TextEncoder().encode(s).length;
const stop = (e: { stopPropagation: () => void }) => e.stopPropagation();

export function InlineTitle({
  t,
  title,
  className = 'btt-edit',
  onSave,
  onCancel,
}: {
  t: T;
  title: string;
  className?: string;
  onSave: (next: string, restoreFocus: boolean) => void;
  onCancel: (restoreFocus: boolean) => void;
}) {
  const [draft, setDraft] = useState(title);
  const inputRef = useRef<HTMLInputElement>(null);
  // Guard against double-commit when Enter triggers unmount/blur or Escape triggers blur.
  const settled = useRef(false);

  useEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.focus();
    el.select();
  }, []);

  const commit = (restoreFocus: boolean) => {
    if (settled.current) return;
    settled.current = true;
    const next = draft.trim();
    if (!next || next === title || bytes(next) > MAX_TITLE_BYTES) onCancel(restoreFocus);
    else onSave(next, restoreFocus);
  };

  const cancel = (restoreFocus: boolean) => {
    if (settled.current) return;
    settled.current = true;
    onCancel(restoreFocus);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    e.stopPropagation();
    if (imeEnter(e)) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      commit(true);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.nativeEvent.stopImmediatePropagation();
      cancel(true);
    }
  };

  return (
    <input
      {...PLAIN}
      ref={inputRef}
      type="text"
      className={className}
      aria-label={t('board.rename.label')}
      value={draft}
      onChange={(e) => setDraft(e.target.value)}
      onPointerDown={stop}
      onClick={stop}
      onKeyDown={onKeyDown}
      onBlur={() => commit(false)}
    />
  );
}
