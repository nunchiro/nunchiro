// Ticket 1022 (replaces ticket 294's "N done" fold): finished main-folder sessions leave the tree. For 10 minutes one
// stays as a "just finished" row with the quiet done mark; after that the head's green bar counts it (HeadBars.tsx).
import type { CSSProperties } from 'react';
import { age } from '../tree';
import type { Session } from '../types';
import { sessionName } from '../sessionNames';
import { Provider, RowSlot } from './RowIcon';
import { finishedAt, JUST_MS } from './finished';
import { sessionSlot } from './marks';
import type { T } from './state';
import './done.css';

/** A session that finished less than 10 minutes ago: the done bar and mark, its name dimmed as the minutes pass. */
export function JustRow({ s, now, t, onOpen }: { s: Session; now: number; t: T; onOpen: () => void }) {
  const name = sessionName(s);
  const ms = now - (finishedAt(s) ?? now);
  const slot = sessionSlot(s, now);
  const gone = Math.min(1, ms / JUST_MS);
  const said = t('history.just', { age: age(t, ms) });
  return (
    <button type="button" className="row wt2 just" data-mark="done" data-just={s.id} data-menu="treerow" data-menu-session={s.id} data-menu-title={name} data-hint-kind="agent" data-hint-session={s.id} data-tip={said} aria-label={`${name}, ${said}`} style={{ '--fade': (0.85 - 0.6 * gone).toFixed(2) } as CSSProperties} onClick={onOpen}>
      <span className="pm" aria-hidden>
        <Provider s={s} />
      </span>
      <span className="n">
        <span className="nm wordcut">{name}</span>
      </span>
      {/* The slot's time is the run's length, as Lineage's done rows show it; the fade says how long ago it ended. */}
      <RowSlot state="done" ms={slot.ms} resumable={slot.resumable} t={t} />
    </button>
  );
}
