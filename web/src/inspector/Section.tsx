// One Inspector section: a header button that folds it (aria-expanded), an optional count, and its body. The header is
// the section's only control, so the whole row is one native button (semantic-controls.spec.ts).
import { Icon } from '../icons/Icon';
import type { ReactNode } from 'react';

export function Section({ id, title, open, onToggle, count, countTone, tip, aside, said, children }: { id: string; title: string; open: boolean; onToggle: (open: boolean) => void; count?: string; countTone?: 'need' | 'fail'; /** What the count means, in the tooltip. */ tip?: string; aside?: ReactNode; said?: ReactNode; children: ReactNode }) {
  return (
    <section className="insp-sec" data-sec={id} aria-label={title}>
      <div className="insp-head">
        <button type="button" className="insp-acc" aria-expanded={open} data-tip={tip} aria-description={tip} onClick={() => onToggle(!open)}>
          <span className="insp-grow insp-title">{title}</span>
          {count !== undefined && (
            <span className="insp-count" data-tone={countTone}>
              {count}
            </span>
          )}
          <Icon name="chevron-down" size={12} />
        </button>
        {aside}
      </div>
      {open && <div className="insp-body">{children}</div>}
      {said}
    </section>
  );
}
