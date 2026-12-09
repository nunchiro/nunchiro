// A bot proposes a custom portrait (`OwnerAsk::FaceOffer`): preview card for the owner.
// Nothing is written to `team/<bot>/face.{png,json}` before the owner presses Use portrait.
import { useState } from 'react';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import { Avatar, hue } from '../lead/LeadHead';
import { refreshTeam, useTeamNow } from '../lead/lead';
import type { Answer } from '../queue/answer';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision } from '../types';
import type { FaceSidecar } from './bots';
import { Face } from './Face';
import '../notes/notes.css';
import '../lead/lead.css';
import './bots.css';

export function FaceOfferCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const ask = d.owner?.type === 'face_offer' ? d.owner : null;
  const team = useTeamNow();
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  if (!ask) return null;
  const target = (team.bots ?? []).find((b) => b.id === ask.bot);
  const fallbackFace = target?.face ?? { shape: 'round', tile: 'slate' };
  const hasImageOffer = Boolean(ask.stage && ask.sha256);
  const drawnSidecar: FaceSidecar | undefined =
    !hasImageOffer && ask.accent && ask.extra ? { kind: 'drawn', v: 1, accent: ask.accent, extra: ask.extra } : undefined;
  const title = t('bots.faceOffer.title', { from: plain(ask.from), bot: plain(ask.bot_name) });
  const send = async (a: Answer) => {
    setErr('');
    setBusy(true);
    try {
      await onAnswer(d, a, a.type === 'allow_once');
      if (a.type === 'allow_once') void refreshTeam();
    } catch (e) {
      setErr(rawError(e));
      setBusy(false);
    }
  };
  return (
    <div className="deccard hosted mcard rcard" role="group" aria-label={title} data-item={d.id} data-face-offer={ask.bot}>
      <div className="mc-head">
        {target ? (
          <Face t={t} face={target.face} name={target.name} eyes="rest" size={20} botId={target.id} sidecar={team.faces?.[target.id]} />
        ) : (
          <Avatar letter={ask.from} label={ask.from} c={hue(ask.from)} face={null} small />
        )}
        <b>{title}</b>
      </div>
      <div className="rc-role face-offer-body">
        <Face
          t={t}
          face={fallbackFace}
          name={ask.bot_name}
          eyes="rest"
          size={56}
          offerStage={hasImageOffer ? (ask.stage ?? undefined) : undefined}
          offerSha256={hasImageOffer ? (ask.sha256 ?? undefined) : undefined}
          sidecar={drawnSidecar}
        />
        <div className="rc-words">
          <b>{plain(ask.bot_name)}</b>
          <p>{hasImageOffer ? t('bots.faceOffer.image') : t('bots.faceOffer.drawn', { accent: ask.accent ?? '', extra: ask.extra ?? '' })}</p>
        </div>
      </div>
      <ErrorLine t={t} error={err} className="dc-hint err" />
      <div className="dc-btns mc-btns">
        <button type="button" className="b y" data-act="use-portrait" disabled={busy} onClick={() => void send({ type: 'allow_once' })}>
          {t('bots.faceOffer.use')}
        </button>
        <button type="button" className="b" data-act="not-now" disabled={busy} onClick={() => void send({ type: 'deny' })}>
          {t('lead.roleCard.notNow')}
        </button>
        <span className="mc-quiet">{t('bots.faceOffer.quiet')}</span>
      </div>
    </div>
  );
}
