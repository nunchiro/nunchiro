// Phase 3 PR 3: Safety & Trust lists each paired machine's access ceiling (Settings > Machines sets it), with a button to
// that machine's row, and the rule that holds at every level. Read from `machine_status`, which needs no ssh for a
// machine whose channel runs.
import { useCallback, useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { Sec } from '../settings/shell/Row';
import { AccessPill, accessOf, type Access } from '../settings/machines/MachineRow';
import { registerSettingsSection } from './registry';
import '../settings/machines/machines.css';

function PairedMachines({ core, t, reveal }: { core: CoreClient; t: T; reveal: (page: string, at: string) => void }) {
  const [machines, setMachines] = useState<{ machine: string; access?: Access }[] | null>(null);
  const [error, setError] = useState('');
  const load = useCallback(() => {
    setError('');
    let live = true;
    core.request({ op: 'machine_status' }).then(
      (r) => live && (setMachines((r as { machines: { machine: string; access?: Access }[] }).machines), setError('')),
      (e) => live && (setMachines(null), setError(rawError(e))),
    );
    return () => void (live = false);
  }, [core]);
  useEffect(() => load(), [load]);
  return (
    <Sec label={t('machinesAccess.section')} title={t('machinesAccess.section')} id="sec-paired-machines" lede={t('machinesAccess.rule')}>
      <ErrorLine t={t} error={error} retry={load} className="err" />
      {!error && machines?.length === 0 && <p className="machine-hint">{t('machinesAccess.none')}</p>}
      {machines?.map((m) => (
        <div className="srow machine-paired" key={m.machine} data-paired={m.machine}>
          <span className="machine-mono">{m.machine}</span>
          <AccessPill t={t} access={accessOf(m)} />
          <button type="button" className="machine-btn" onClick={() => reveal('machines', `[data-machine="${CSS.escape(m.machine)}"] .machine-row`)}>
            {t('machinesAccess.open', { alias: m.machine })}
          </button>
        </div>
      ))}
    </Sec>
  );
}

registerSettingsSection({ page: 'browser', id: 'machine-access.paired', order: 90, render: ({ core, t, reveal }) => <PairedMachines core={core} t={t} reveal={reveal} /> });
