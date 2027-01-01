import { knownOrRaw } from '../errors';
import { Icon } from '../icons/Icon';
import { openSchedules } from '../schedule/schedules';
import type { Card } from '../board/model';
import type { Teammate } from '../lead/lead';
import { nameClass, RowIcon, RowSlot } from './RowIcon';
import type { T } from './state';

/** A failed scheduled run under its project (or Home) in the Tree; clicking opens its schedule row. */
export function FailedRunRow({ run, t }: { run: Card; t: T }) {
  const why = run.note ? knownOrRaw(t, run.note) : t('mw.status.failed');
  return (
    <button
      type="button"
      className="row wt2 bad"
      data-tree-failed-run={run.id}
      data-mark="fail"
      title={`${run.title} · ${why}`}
      onClick={() => openSchedules(run.id)}
    >
      <span className="ricon pm" aria-hidden>
        <Icon name="clock" size={14} />
      </span>
      <span className="n">
        <span className={nameClass(run.title)}>{run.title}</span>
      </span>
      <span className="tm">{why}</span>
      <RowSlot state="fail" ms={Date.now() - run.updated_at} asks={0} t={t} />
    </button>
  );
}

/** A project lead that cannot start (folder missing or all lead seats failed with no visible row). */
export function BrokenLeadRow({ lead, missing, t, onOpen }: { lead: Teammate; missing: boolean; t: T; onOpen: () => void }) {
  const why = missing ? t('err.c.projectFolder') : t('mw.status.failed');
  return (
    <button
      type="button"
      className="row wt2 bad"
      data-tree-broken-lead={lead.id}
      data-mark="fail"
      title={`${lead.name} · ${why}`}
      onClick={onOpen}
    >
      <span className="ricon pm" aria-hidden>
        <RowIcon kind="fail" />
      </span>
      <span className="n">
        <span className={nameClass(lead.name)}>{lead.name}</span>
      </span>
      <span className="tm">{why}</span>
      <RowSlot state="fail" asks={0} t={t} />
    </button>
  );
}
