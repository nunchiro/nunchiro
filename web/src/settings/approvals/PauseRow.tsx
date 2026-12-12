// SET-PARITY-01: the Pause everything row. A pointer must hold for 300 ms (owner decision OD-11: a slip must not stop
// every agent); the keyboard and assistive technology run it at once.
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../../api';
import { pausedNote, pauseEverything } from '../../chrome/pauseAll';
import type { Note } from '../../errors';
import type { T } from '../../i18n';
import type { Session } from '../../types';
import { Row } from '../shell/Row';
import './pause-row.css';

const HOLD_MS = 300;

function HoldButton({ label, onFire, onShort }: { label: string; onFire: () => void; onShort: () => void }) {
  const timer = useRef(0);
  const [holding, setHolding] = useState(false);
  /** Ends a hold that has not fired; true when there was one. */
  const cancel = () => {
    if (!timer.current) return false;
    clearTimeout(timer.current);
    timer.current = 0;
    setHolding(false);
    return true;
  };
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <button
      type="button"
      className="btn hold"
      data-setting="pauseEverything"
      data-holding={holding || undefined}
      onPointerDown={(e) => {
        if (e.button !== 0 || timer.current) return;
        setHolding(true);
        timer.current = window.setTimeout(() => {
          timer.current = 0;
          setHolding(false);
          onFire();
        }, HOLD_MS);
      }}
      onPointerUp={() => cancel() && onShort()}
      onPointerLeave={cancel}
      onPointerCancel={cancel}
      // A click with no pointer behind it (detail 0) is Enter, Space or an accessibility press.
      onClick={(e) => e.detail === 0 && onFire()}
    >
      {label}
    </button>
  );
}

export function PauseRow({ core, t, sessions }: { core: CoreClient; t: T; sessions: Session[] }) {
  const [short, setShort] = useState(false);
  const [result, setResult] = useState<Note>('');
  const fire = () => {
    setShort(false);
    setResult('');
    void pauseEverything(core, sessions).then((r) => setResult(pausedNote(t, r)));
  };
  return (
    <Row
      label={t('approvals.pause.label')}
      desc={t('approvals.pause.desc')}
      extra={
        <>
          {short && (
            <div className="sds warn" role="status" data-pause-hint>
              {t('approvals.pause.hint')}
            </div>
          )}
          {result && (
            <div className="sds" role="status" data-pause-result title={typeof result === 'string' ? undefined : result.details}>
              {typeof result === 'string' ? result : result.text}
            </div>
          )}
        </>
      }
      control={<HoldButton label={t('approvals.pause.button')} onFire={fire} onShort={() => (setShort(true), setResult(''))} />}
    />
  );
}
