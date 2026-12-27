// The shared machine pill and state dot: the chat header, the Machines page and
// later the sidebar and the Inspector draw a machine with these, never a second copy.
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { chatPill, useFleet, type FleetMachine } from './fleet';
import './machines.css';

export type DotState = 'ok' | 'standby' | 'off' | 'read';
export const dotOf = (m: Pick<FleetMachine, 'online' | 'readOnly' | 'active'>): DotState => (!m.online ? 'off' : m.readOnly ? 'read' : m.active > 0 ? 'ok' : 'standby');

/** The state dot: colour plus the word beside it (colour is never the only signal). */
export function StateDot({ state }: { state: DotState }) {
  return <i className={`mach-dot ${state}`} aria-hidden="true" />;
}

export function MachinePill({ name, state, label, readOnly, offline }: { name: string; state?: DotState; label?: string; readOnly?: boolean; offline?: string }) {
  return (
    <span className="mach-pill" data-machine-pill={name} data-offline={offline ? '' : undefined} aria-label={label}>
      {state && <StateDot state={state} />}
      <span className="mach-pill-name">{offline ? `${name} ${offline}` : name}</span>
      {readOnly && <Icon name="eye" size={11} />}
    </span>
  );
}

/** The session header's pill: shown only for a session on another machine, and only with 2 or more machines. */
export function SessionMachinePill({ t, session }: { t: T; session: { machine?: string } }) {
  const fleet = useFleet();
  const pill = chatPill(session, fleet.machines);
  if (!pill) return null;
  const at = fleet.machines.find((m) => m.alias === pill);
  return <MachinePill name={pill} state={at ? dotOf(at) : undefined} label={t('machineUi.runsHere', { machine: pill })} />;
}
