// The shell's stand-in when it could not reach or replace the core (moved out of App.tsx, which stays composition only).
import { useEffect, useState } from 'react';
import type { Boot } from '../api';
import { useAppSettings } from '../settings/useAppSettings';
import { useTheme } from '../themes/apply';
import { StoreRestore } from './StoreRestore';

// Ticket 379: the shell's boot when it could not reach or replace the core. `failed` exists only on that boot. Ticket 425:
// `waiting` only on the one saying the core is still starting, no attempt having failed yet. Ticket 430: `failed` is a
// failure kind (main.rs `Failed`); the window shows only that kind's fixed message, never a raw reason.
type StandIn = { failed?: string; waiting?: boolean };
const FAIL_NOTE = {
  start: 'shell.boot.fail.start',
  cli: 'shell.boot.fail.cli',
  refused: 'shell.boot.fail.refused',
  timeout: 'shell.boot.fail.timeout',
} as const;
// Anything else (an older shell's raw reason) gets the generic start message.
const failNote = (kind: string) => (Object.hasOwn(FAIL_NOTE, kind) ? FAIL_NOTE[kind as keyof typeof FAIL_NOTE] : FAIL_NOTE.start);
export const standIn = (boot?: Boot) => {
  const b = boot as (Boot & StandIn) | undefined;
  return b?.failed || b?.waiting ? { failed: b.failed, waiting: !!b.waiting } : null;
};

// The Browser pane's failed-load surface. A swap can outlast the shell's patience, so a boot arriving later replaces this.
// Ticket 425: while the core is only slow to start it says so, as a status: no "Can't load", no alert.
export function BootStandIn({ first }: { first: StandIn }) {
  const { settings, t } = useAppSettings();
  useTheme(settings);
  const [shown, setShown] = useState(first);
  useEffect(() => {
    const heard = () => {
      const next = standIn(window.__NUNCHIRO__);
      if (next) setShown(next);
      else location.reload();
    };
    window.addEventListener('nunchiro:boot', heard);
    return () => window.removeEventListener('nunchiro:boot', heard);
  }, []);
  const failed = shown.failed;
  const card = (
    <div className="bfail" role={failed ? 'alert' : 'status'} data-state={failed ? 'failed' : 'waiting'}>
      <div className="bfail-title">{failed ? t('browserPane.fail.other') : t('shell.boot.starting')}</div>
      <div className="bfail-note">{t(failed ? failNote(failed) : 'shell.boot.startingNote')}</div>
      <div className="bfail-acts">
        <button type="button" className="btn" onClick={() => location.reload()}>
          {t('browserPane.retry')}
        </button>
      </div>
    </div>
  );
  return <div className="bview">{failed === 'start' ? <StoreRestore t={t}>{card}</StoreRestore> : card}</div>;
}
