// Ticket 1022 (replaces ticket 294's "N done" fold): finished main-folder sessions leave the tree. For 10 minutes one
// stays as a "just finished" row with the quiet done mark; after that the head's green bar counts it (HeadBars.tsx).
import { age } from '../tree';
import type { Session } from '../types';
import { sessionName } from '../sessionNames';
import { nameClass, Provider, RowSlot } from './RowIcon';
import { finishedAt } from './finished';
import { sessionSlot } from './marks';
import type { T } from './state';
import './done.css';

/** A session that finished less than 10 minutes ago: the done line and mark; its tooltip and label say how long ago. */
export function JustRow({ s, now, t, onOpen }: { s: Session; now: number; t: T; onOpen: () => void }) {
  const name = sessionName(s);
  const ms = now - (finishedAt(s) ?? now);
  const slot = sessionSlot(s, now);
  const said = t('history.just', { age: age(t, ms) });
  return (
    <span className="wtwrap">
    <button type="button" className="row wt2 just" data-mark="done" data-just={s.id} data-menu="treerow" data-menu-session={s.id} data-menu-title={name} data-hint-kind="agent" data-hint-session={s.id} data-tip={said} aria-label={`${name}, ${said}`} onClick={onOpen}>
      <span className="ricon pm" aria-hidden>
        <Provider s={s} size={16} />
      </span>
      <span className="n">
        <span className={nameClass(name)}>{name}</span>
      </span>
      {/* The slot's time is the run's length, as Lineage's done rows show it. */}
      <RowSlot state="done" ms={slot.ms} resumable={slot.resumable} t={t} />
    </button>
    </span>
  );
}
