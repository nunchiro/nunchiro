// A row's list of paths: each with its remove, and a "+ …" button that opens a one-line field (Enter or leaving it adds,
// Esc leaves it).
import { useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Icon } from '../../icons/Icon';
import { imeKey } from '../../keys';
import { PLAIN } from '../../plainText';

/** `add` answers false when it was refused: the field then stays open with its text. */
export function AddOne({ label, name, field, placeholder, disabled, add }: { label: string; name: string; field: string; placeholder: string; disabled?: boolean; add: (text: string) => void | Promise<boolean> }) {
  const [text, setText] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const done = useRef(false); // the field closes or its text is being saved: leaving it adds nothing more
  const close = (byKey: boolean) => {
    done.current = true;
    flushSync(() => setText(null));
    if (byKey) button.current?.focus();
  };
  const save = async (byKey: boolean) => {
    if (done.current) return;
    done.current = true;
    const value = (text ?? '').trim();
    if (value && (await add(value)) === false) done.current = false;
    else close(byKey);
  };
  if (text === null)
    return (
      <button ref={button} type="button" className="btn sm" aria-label={name} disabled={disabled} onClick={() => ((done.current = false), setText(''))}>
        <Icon name="plus" size={12} />
        {label}
      </button>
    );
  return (
    <input
      {...PLAIN}
      autoFocus
      className="place-path-in"
      aria-label={field}
      placeholder={placeholder}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={() => void save(false)}
      onKeyDown={(e) => {
        if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
        if (e.key === 'Enter') (e.preventDefault(), void save(true)); // else the same key presses the button that gets the focus
        else if (e.key === 'Escape') (e.stopPropagation(), close(true));
      }}
    />
  );
}

export const PathChip = ({ path, remove, onRemove }: { path: string; remove: string; onRemove: () => void }) => (
  <span className="place-path">
    <code>{path}</code>
    <button type="button" aria-label={remove} onClick={onRemove}>
      <Icon name="x" size={10} />
    </button>
  </span>
);
