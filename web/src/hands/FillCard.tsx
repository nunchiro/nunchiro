// An agent asks for a saved password or a one-time code in one field of a Mac app (crates/nunchiro-core/src/hands/fill.rs).
// The owner picks the sign-in here and the helper writes it; neither the agent nor this page gets the value. The yes is
// the window's own call (`hands_fill_allow`), never `answer`, so only this Mac can give it.
import { useId, useState } from 'react';
import type { CoreClient } from '../api';
import { askOf } from '../ask/asks';
import { plain } from '../chat/pending';
import { AfterReading, Expiry, useSend } from '../decisions/StepCard';
import { ErrorLine, rawError } from '../errors';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { age } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision } from '../types';
import { itemName, useCardVault, useSecretSheet } from './secret';
import { sendHands } from './send';
import { VerifiedPlaceBanner } from './VerifiedPlace';
import './hands-lease.css';

export const isFill = (d: Decision) => d.owner?.type === 'hands_fill';

export function FillCard({ d, core, who, onAnswer, t }: { d: Decision; core: CoreClient; who: string; onAnswer: OnAnswer; t: T }) {
  const { err, busy, send } = useSend(d, onAnswer);
  const ask = d.owner?.type === 'hands_fill' ? d.owner : undefined;
  const mac = askOf(d.id)?.mac;
  const group = useId(); // the same card can also be in Decisions, and two groups of one name share one pick
  const [picked, setPicked] = useState('');
  const [filling, setFilling] = useState(false);
  const [refused, setRefused] = useState('');
  const fail = (e: unknown) => setRefused(rawError(e));
  const saved = useCardVault(core, d.id, !!ask && !mac, fail);
  const sheet = useSecretSheet(core, d, (item) => (setPicked(item.id), setRefused('')), fail);
  if (!ask) return null;
  const app = plain(ask.place.app_name || ask.place.bundle_id);
  const code = ask.kind === 'code';
  const items = (saved ?? []).filter((i) => (code ? i.has_totp : i.has_password));
  const item = items.find((i) => i.id === picked) ?? (items.length === 1 ? items[0] : undefined);
  const title = t(code ? 'hands.fill.code' : 'hands.fill.password', { who: plain(who), app });
  const off = busy || filling || !!mac;
  const fill = () => {
    if (!item) return;
    setRefused('');
    setFilling(true);
    sendHands(core, 'hands_fill_allow', { card_id: d.id, item: item.id }).catch((e) => (fail(e), setFilling(false)));
  };
  return (
    <div className="deccard hosted hl-card" role="group" aria-label={title} data-item={d.id} data-hands-fill={ask.kind} data-hands={ask.place.bundle_id}>
      <VerifiedPlaceBanner place={ask.place} t={t} />
      {ask.note && <p className="hl-bot">{t('hands.sign.agentSays', { note: plain(ask.note).replace(/\s+/g, ' ').slice(0, 200) })}</p>}
      <div className="hl-head hl-sign">
        <div>
          <b>{title}</b>
          {ask.field && <p className="hl-id">{t('hands.fill.field', { field: plain(ask.field) })}</p>}
        </div>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <AfterReading d={d} t={t} />
      {items.length > 0 && (
        <div className="hl-picks" role="radiogroup" aria-label={t('hands.fill.pick')}>
          {items.map((i) => (
            <label key={i.id} className="hl-read" data-vault-item={i.id}>
              <input type="radio" name={group} checked={item?.id === i.id} disabled={off} onChange={() => setPicked(i.id)} />
              <span>
                <b>{itemName(i)}</b>
                <small>{[i.origin ? plain(i.origin) : app, i.once && t('hands.fill.once')].filter(Boolean).join(' · ')}</small>
              </span>
            </label>
          ))}
        </div>
      )}
      <p className="hl-limit" role="status">
        {mac ? t('hands.ask.answerOn', { mac })
        : filling ? t('hands.fill.filling')
        : !saved && refused ? null // the list could not be read, so nothing is known of it
        : saved && !items.length ? t(code ? 'hands.fill.noCode' : 'hands.fill.none', { app })
        : t(ask.plain ? 'hands.fill.plain' : 'hands.fill.before', { app })}
      </p>
      <ErrorLine t={t} error={refused || err} className="dc-hint err" />
      <div className="dc-btns hl-btns">
        {items.length > 0 && (
          <button type="button" className="b y" data-act="yes" disabled={off || !item} onClick={fill}>
            {t(!code ? 'hands.fill.yes' : ask.plain ? 'hands.fill.yesPlain' : 'hands.fill.yesCode')}
          </button>
        )}
        <button type="button" className={items.length ? 'b' : 'b y'} data-act="add" disabled={off || sheet.open} onClick={sheet.start}>
          {t('hands.fill.add')}
        </button>
        <button type="button" className="b" data-act="no" disabled={busy || filling} onClick={() => void send({ type: 'deny' }, false)}>
          {t('hands.sign.notNow')}
        </button>
        <Expiry d={d} t={t} />
      </div>
      <p className="hl-only">
        <StrokeIcon name="lock" size={12} />
        {mac ? t('hands.ask.remote', { mac }) : t('hands.ask.local')}
      </p>
    </div>
  );
}
