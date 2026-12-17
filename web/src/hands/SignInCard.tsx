// The owner does one thing by hand in a Mac app, such as a sign-in (crates/nunchiro-core/src/hands/signin.rs). The card
// shows where they would type as Nunchiro reads it now, and the agent's line apart. `I'll do it` is the window's own
// call (`hands_takeover`), so only this Mac can give it; the owner types only after the core said that the app is fenced.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { askOf } from '../ask/asks';
import { plain } from '../chat/pending';
import { AfterReading, Expiry, useSend } from '../decisions/StepCard';
import { ErrorLine, rawError } from '../errors';
import type { Key } from '../i18n';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { age } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision } from '../types';
import type { HandsOp, VerifiedPlace } from '../wire/hands.gen';
import { itemName, useCardVault } from './secret';
import { sendHands } from './send';
import { VerifiedPlaceBanner } from './VerifiedPlace';
import './hands-lease.css';

/** How often the address is read again: often while the owner types. */
const READ_MS = { held: 2000, waiting: 10_000 };
const KINDS = ['sign_in', 'code', 'captcha'];

type Now = { place: VerifiedPlace; moved: boolean; in_control: boolean };

export const isSignIn = (d: Decision) => d.owner?.type === 'hands_handoff';

export function SignInCard({ d, core, who, onAnswer, t }: { d: Decision; core: CoreClient; who: string; onAnswer: OnAnswer; t: T }) {
  const { err, busy, send } = useSend(d, onAnswer);
  const ask = d.owner?.type === 'hands_handoff' ? d.owner : undefined;
  const mac = askOf(d.id)?.mac;
  const bundle = ask?.place.bundle_id ?? '';
  const [now, setNow] = useState<Now | null>(null);
  const [unread, setUnread] = useState(false);
  const [doing, setDoing] = useState<HandsOp | null>(null);
  const [refused, setRefused] = useState('');
  const held = !!now?.in_control;
  const turn = useRef(0); // a read that started before a button was pressed says nothing about after it
  const target = { session_id: d.session_id, bundle_id: bundle };

  const read = useCallback(async () => {
    const mine = turn.current;
    const r = await sendHands(core, 'hands_sign_in_place', { session_id: d.session_id, bundle_id: bundle }).then(
      (r) => r as Now,
      () => null,
    );
    if (mine !== turn.current) return;
    if (r?.place) setNow(r);
    setUnread(!r?.place);
  }, [core, d.session_id, bundle]);
  useEffect(() => {
    if (!bundle || mac || doing) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let on = true;
    const loop = () => void read().then(() => on && (timer = setTimeout(loop, held ? READ_MS.held : READ_MS.waiting)));
    loop();
    return () => {
      on = false;
      clearTimeout(timer);
    };
  }, [read, bundle, mac, held, doing]);

  // While the owner has the app, Nunchiro Hands can show the code of a saved sign-in. Without one there is no button.
  const codes = (useCardVault(core, d.id, held && !!ask && !mac, () => {}) ?? []).filter((i) => i.has_totp);
  const [showing, setShowing] = useState(false);
  const showCode = (item: string) => {
    setRefused('');
    setShowing(true);
    sendHands(core, 'hands_code_panel', { ...target, item }).catch((e) => setRefused(rawError(e))).finally(() => setShowing(false));
  };

  if (!ask) return null;
  const seen = now?.place ?? ask.place;
  // What cannot be read now is never shown as if it still stood, also an app that had no website.
  const place: VerifiedPlace = unread ? { ...seen, web: { state: 'unread' } } : seen;
  const app = plain(place.app_name || place.bundle_id);
  const title = t(`hands.sign.${KINDS.includes(ask.kind) ? ask.kind : 'other'}` as Key, { who: plain(who), app });
  const off = busy || !!doing;
  // Also another address than the card came with: the page can change before the owner starts.
  const [from, to] = [ask.place.web?.site?.origin, place.web?.site?.origin];
  const moved = !!now?.moved || (!!from && !!to && from !== to);
  const run = (op: HandsOp) => {
    turn.current++;
    setRefused('');
    setDoing(op);
    sendHands(core, op, target)
      .then((r) => {
        const read = (r as Now).place ? (r as Now) : null;
        setNow(read);
        if (read) setUnread(false); // the takeover read the app itself
      })
      .catch((e) => setRefused(rawError(e)))
      .finally(() => setDoing(null));
  };
  return (
    <div className="deccard hosted hl-card" role="group" aria-label={title} data-item={d.id} data-hands-handoff={ask.kind} data-hands={bundle}>
      <VerifiedPlaceBanner place={place} moved={moved} t={t} />
      {ask.note && <p className="hl-bot">{t('hands.sign.agentSays', { note: plain(ask.note).replace(/\s+/g, ' ').slice(0, 200) })}</p>}
      <div className="hl-head hl-sign">
        <div>
          <b>{title}</b>
        </div>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <AfterReading d={d} t={t} />
      <p className="hl-limit" role="status">
        {mac ? t('hands.ask.answerOn', { mac }) : t(doing === 'hands_takeover' ? 'hands.sign.starting' : held ? 'hands.sign.during' : 'hands.sign.before', { app })}
      </p>
      <ErrorLine t={t} error={refused || err} className="dc-hint err" />
      <div className="dc-btns hl-btns">
        {held ? (
          <>
            <button type="button" className="b y" data-act="done" disabled={off || showing} onClick={() => run('hands_hand_back')}>
              {t('hands.sign.done')}
            </button>
            {codes.map((i) => (
              <button key={i.id} type="button" className="b" data-act="code" disabled={off || showing} onClick={() => showCode(i.id)}>
                {codes.length > 1 ? t('hands.secret.showCodeOf', { name: itemName(i) }) : t('hands.secret.showCode')}
              </button>
            ))}
          </>
        ) : (
          <>
            <button type="button" className="b y" data-act="takeover" disabled={off || !!mac} onClick={() => run('hands_takeover')}>
              {t('hands.sign.start')}
            </button>
            <button type="button" className="b" data-act="no" disabled={off} onClick={() => void send({ type: 'deny' }, false)}>
              {t('hands.sign.notNow')}
            </button>
            <Expiry d={d} t={t} />
          </>
        )}
      </div>
      <p className="hl-only">
        <StrokeIcon name="lock" size={12} />
        {mac ? t('hands.ask.remote', { mac }) : t('hands.ask.local')}
      </p>
    </div>
  );
}
