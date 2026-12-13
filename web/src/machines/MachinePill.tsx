// The shared machine pill and state dot: the chat header, the Machines page and
// later the sidebar and the Inspector draw a machine with these, never a second copy.
import type { FleetMachine } from './fleet';
import './machines.css';

export type DotState = 'ok' | 'standby' | 'off' | 'read';
export const dotOf = (m: Pick<FleetMachine, 'online' | 'readOnly' | 'active'>): DotState => (!m.online ? 'off' : m.readOnly ? 'read' : m.active > 0 ? 'ok' : 'standby');

/** The state dot: colour plus the word beside it (colour is never the only signal). */
export function StateDot({ state }: { state: DotState }) {
  return <i className={`mach-dot ${state}`} aria-hidden="true" />;
}

export function MachinePill({ name, state, label }: { name: string; state?: DotState; label?: string }) {
  return (
    <span className="mach-pill" data-machine-pill={name} aria-label={label}>
      {state && <StateDot state={state} />}
      <span className="mach-pill-name">{name}</span>
    </span>
  );
}
