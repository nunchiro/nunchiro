// A Mac app request (crates/nunchiro-core/src/hands/first_use.rs, sessions/hands.rs): one card says who asks, which app
// it is and who signed it, and one click allows the app and starts its time. The yes goes through the window's own call
// (`hands_lease_allow`), never through `answer`, so only this Mac can give it.
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { AfterReading, Expiry, useSend } from '../decisions/StepCard';
import { ErrorLine, rawError } from '../errors';
import { Icon } from '../icons/Icon';
import { sessionName } from '../sessionNames';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { age } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision, HandsLeaseTarget, Session } from '../types';
import { sendHands } from './send';
import './hands-lease.css';

/** The team id the core writes for an app of macOS itself (crates/nunchiro-safety/src/hands.rs). */
const APPLE = 'APPLE';
export const appName = (a: HandsLeaseTarget) => plain(a.app_name || a.bundle_id);
/** The app a Mac app card is about; undefined for every other card. */
const handsApp = (d: Decision): HandsLeaseTarget | undefined => (d.owner?.type === 'hands_handoff' || d.owner?.type === 'hands_fill' ? d.owner.place : d.owner?.type === 'step' || d.owner?.type === 'lease' || d.owner?.type === 'handoff' ? d.owner.hands : undefined);
export const isHandsLease = (d: Decision) => d.owner?.type === 'lease' && !!d.owner.hands;

export function HandsLeaseCard({ d, core, who, onAnswer, t }: { d: Decision; core: CoreClient; who: string; onAnswer: OnAnswer; t: T }) {
  const { err, busy, send } = useSend(d, onAnswer);
  const app = d.owner?.type === 'lease' ? d.owner.hands : undefined;
  const outside = d.after_reading === 'web' || d.after_reading === 'mail' ? d.after_reading : '';
  const wants = app?.wants_read === true && !outside;
  const [read, setRead] = useState(wants);
  const [allowing, setAllowing] = useState(false);
  const [refused, setRefused] = useState('');
  // What the chat reads while its card waits empties the box, also one the owner ticked before that.
  useEffect(() => {
    if (!wants) setRead(false);
  }, [wants, outside]);
  if (d.owner?.type !== 'lease' || !app) return null;
  const title = t('hands.ask.title', { who: plain(who), app: appName(app) });
  const off = busy || allowing;
  const profile = app.profile ?? 'careful';
  const allow = () => {
    setRefused('');
    setAllowing(true);
    sendHands(core, 'hands_lease_allow', { card_id: d.id, read_text: read }).catch((e) => (setRefused(rawError(e)), setAllowing(false)));
  };
  return (
    <div className="deccard hosted hl-card" role="group" aria-label={title} data-item={d.id} data-lease={d.owner.space} data-hands={app.bundle_id}>
      <div className="hl-head">
        <span className="hl-icon">
          <Icon name="apps" size={16} />
        </span>
        <div>
          <b>{title}</b>
          <p className="hl-id">
            <span className="hl-ok">
              <Icon name="check" size={12} />
              {t('hands.ask.verified')}
            </span>
            {app.maker && <span>{plain(app.maker)}</span>}
            <span className="mono">{plain(app.bundle_id)}</span>
            <span>{app.team_id === APPLE ? t('hands.ask.system') : t('hands.ask.team', { id: plain(app.team_id) })}</span>
            {app.personal && <span data-personal>{t('hands.ask.personal')}</span>}
          </p>
        </div>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <AfterReading d={d} t={t} />
      {d.owner.note && <p className="hl-bot">{t('step.botSays', { note: plain(d.owner.note) })}</p>}
      <label className="hl-read">
        <input type="checkbox" checked={read} disabled={off} onChange={(e) => setRead(e.target.checked)} />
        <span>
          <b>{t('hands.ask.read')}</b>
          <small>{t(!read ? 'hands.ask.readOff' : app.personal ? 'hands.ask.readOnPersonal' : 'hands.ask.readOn')}</small>
        </span>
      </label>
      <p className="hl-limit">
        <b>{t(`hands.ask.limit.${profile}`)}</b>
        {t(profile === 'trusted_app' ? 'hands.ask.limitWhy.trusted_app' : 'hands.ask.limitWhy')}
      </p>
      <ErrorLine t={t} error={refused || err} className="dc-hint err" />
      <div className="dc-btns hl-btns">
        <button type="button" className="b y" data-act="yes" disabled={off} onClick={allow}>
          {t(`hands.ask.yes.${profile}`)}
        </button>
        <button type="button" className="b" data-act="no" disabled={off} onClick={() => void send({ type: 'deny' }, false)}>
          {t('hands.ask.no')}
        </button>
        <Expiry d={d} t={t} />
      </div>
      <p className="hl-only">
        <StrokeIcon name="lock" size={12} />
        {t('hands.ask.local')}
      </p>
    </div>
  );
}

/** Mac app cards that wait in a session `session` started, directly or through another one, or in a side chat. Its own cards are not here. */
export function childHandsAsks(session: Session, owner: Decision[], sessions: Session[]): { d: Decision; child: Session; app: HandsLeaseTarget }[] {
  const byId = new Map(sessions.map((s) => [s.id, s]));
  return owner.flatMap((d) => {
    const app = handsApp(d);
    const child = byId.get(d.session_id);
    let up = child;
    for (let i = 0; i < 32 && up && up.id !== session.id; i++) up = byId.get(up.parent || up.side_parent || '');
    return app && child && child.id !== session.id && up?.id === session.id ? [{ d, child, app }] : [];
  });
}

/** One line in the head's chat: who waits and for which app. It only opens that chat; the head never answers. */
export function HandsWaitRow({ head, child, app, d, onOpen, t }: { head: Session; child: Session; app: HandsLeaseTarget; d: Decision; onOpen: (d: Decision) => void; t: T }) {
  const line = t(isHandsLease(d) ? 'hands.wait.lease' : d.owner?.type === 'hands_handoff' ? 'hands.sign.wait' : d.owner?.type === 'hands_fill' ? 'hands.fill.wait' : 'hands.wait.step', { who: '\u0001', app: '\u0002' });
  return (
    <p className="hl-wait" role="status" data-hands-wait={d.id}>
      <span>
        {plain(sessionName(head))}
        <span className="hl-car">▸</span>
        {line.split(/([\u0001\u0002])/).map((part, i) => (part === '\u0001' ? <b key={i}>{plain(sessionName(child))}</b> : part === '\u0002' ? <b key={i}>{appName(app)}</b> : part))}
        {' · '}
        <button type="button" onClick={() => onOpen(d)}>
          {t('hands.wait.open')}
        </button>
      </span>
      <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      <i aria-hidden />
    </p>
  );
}
