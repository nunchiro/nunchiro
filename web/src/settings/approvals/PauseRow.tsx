// SET-PARITY-01: the Pause everything row. A pointer must hold for 300 ms (owner decision OD-11: a slip must not stop
// every agent); the keyboard and assistive technology run it at once.
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../../api';
import { pausedNote, pauseEverything } from '../../chrome/pauseAll';
import { ErrorDetails, plainError, type Note } from '../../errors';
import type { T } from '../../i18n';
import type { Session } from '../../types';
import { Row } from '../shell/Row';
import './pause-row.css';

const HOLD_MS = 300;

function HoldButton({ label, onFire, onShort }: { label: string; onFire: () => void; onShort: () => void }) {
  const timer = useRef(0);
  const [holding, setHolding] = useState(false);
  // The timer outlives the render that set it: the newest `onFire` holds the agents working when it fires.
  const fire = useRef(onFire);
  fire.current = onFire;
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
          fire.current();
        }, HOLD_MS);
      }}
      onPointerUp={() => cancel() && onShort()}
      onPointerLeave={cancel}
      onPointerCancel={cancel}
      // WebKit gives a clicked button no focus, so a window switch mid-hold would never reach onBlur.
      onMouseDown={(e) => (e.preventDefault(), e.currentTarget.focus())}
      onBlur={cancel}
      // A click with no pointer behind it (detail 0) is Enter, Space or an accessibility press.
      // cancel first: Enter during a pointer hold must not leave the hold to fire a second time.
      onClick={(e) => e.detail === 0 && (cancel(), onFire())}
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
    void pauseEverything(core, sessions).then((r) => setResult(pausedNote(t, r, plainError)));
  };
  return (
    <Row
      label={t('approvals.pause.label')}
      desc={
        <>
          {t('approvals.pause.desc')} {t('hands.pause.desc')}
        </>
      }
      extra={
        <>
          {short && (
            <div className="sds warn" role="status" data-pause-hint>
              {t('approvals.pause.hint')}
            </div>
          )}
          {typeof result !== 'string' ? (
            <div className="sds conflict" role="alert" data-pause-result>
              {result.text}
              <ErrorDetails t={t} details={result.details} />
            </div>
          ) : (
            result && (
              <div className="sds" role="status" data-pause-result>
                {result}
              </div>
            )
          )}
        </>
      }
      control={<HoldButton label={t('approvals.pause.button')} onFire={fire} onShort={() => (setShort(true), setResult(''))} />}
    />
  );
}
