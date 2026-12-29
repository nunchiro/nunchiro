// The state line on top of the Inspector (state.ts has the rule). It cannot be hidden: it is the first thing to read.
import { useEffect, useState } from 'react';
import { blocked, useHeld } from '../chat/held';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { openSession } from '../tree';
import { RowIcon, slotTime, StatusMark } from '../tree/RowIcon';
import type { T } from '../tree/state';
import type { Session } from '../types';
import { Ico } from './Parts';
import { stateView } from './state';

/** `elsewhere`: another chat is in view, so a button can show this session's. */
export function StateLine({ session, lead, elsewhere, decide, t }: { session: Session; lead: boolean; elsewhere: boolean; decide: (id: string) => void; t: T }) {
  const [now, setNow] = useState(Date.now());
  const first = !!useHeld(session.id) && blocked(session);
  useEffect(() => {
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 5000);
    return () => window.clearInterval(timer);
  }, [session]);
  const { mark, title, ms, why, act } = stateView(t, session, now, { lead, first });
  const button = !act ? null : typeof act === 'object' ? { text: t('inspector.openDecisions'), run: () => decide(act.decide) } : elsewhere ? { text: t(act === 'chat' ? 'inspector.openChat' : 'inspector.showMessage'), run: () => openSession(session.id) } : null;
  return (
    <div className="insp-state" data-state={mark}>
      <Ico>{mark === 'limit' ? <RowIcon kind="limit" /> : mark === 'held' ? <StrokeIcon name="note" size={14} /> : <StatusMark state={mark} />}</Ico>
      <span className="insp-grow">
        <span className="insp-state-t">
          <b>{title}</b>
          {ms !== undefined && <span className="insp-mono"> {slotTime(ms, mark === 'work' ? 'work' : 'idle')}</span>}
        </span>
        {why && <small>{why}</small>}
      </span>
      {button && (
        <button type="button" className="btn sm" onClick={button.run}>
          {button.text}
        </button>
      )}
    </div>
  );
}
