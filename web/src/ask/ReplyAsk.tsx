// A question answered in the conversation (the core's Reply shape): its option chips and the owner's own words. Never a
// yes, and nothing here dismisses it: the question stays open until it is answered or its task moves on.
import { useState } from 'react';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import type { AskView, Session } from '../types';
import { askCore } from '../lead/lead';
import { plain } from '../chat/pending';
import { PLAIN } from '../plainText';
import { takesWords, useAsks } from './asks';
import './reply.css';

type Answer = { type: 'choose'; index: number } | { type: 'choose_with'; index: number; text: string };

/** One reply: the core's title, the agent's words apart, a chip per option and a line for the owner's own answer. */
export function ReplyAsk({ t, v }: { t: T; v: AskView }) {
  const [busy, setBusy] = useState(false);
  const [words, setWords] = useState('');
  const [error, setError] = useState<unknown>(null);
  const chips = v.actions.flatMap((a) => (a.type === 'choose' ? [a] : []));
  // `confirmed`: the whole question and every option are on screen here (the core refuses an off-card answer without it).
  const go = (answer: Answer) => {
    setBusy(true);
    setError(null);
    askCore({ op: 'answer', item: v.id, answer, confirmed: true }).catch((e) => (setBusy(false), setError(e)));
  };
  const send = () => words.trim() && go({ type: 'choose_with', index: chips.length, text: words.trim() });
  return (
    <div className="reply-ask" role="group" aria-label={plain(v.title)} data-item={v.id} data-reply-ask>
      <b>{plain(v.title)}</b>
      {v.says && <p className="says">{plain(v.says)}</p>}
      {chips.length > 0 && (
        <div className="opts">
          {chips.map((c) => (
            <button key={c.index} type="button" className="to-btn" disabled={busy} onClick={() => go({ type: 'choose', index: c.index })}>
              {plain(c.label)}
            </button>
          ))}
        </div>
      )}
      {v.actions.some((a) => a.type === 'words') && (
        <form className="words" onSubmit={(e) => (e.preventDefault(), send())}>
          <input {...PLAIN} type="text" value={words} maxLength={500} disabled={busy} aria-label={t('lead.task.answer')} placeholder={t('lead.task.answer')} onChange={(e) => setWords(e.target.value)} />
          <button type="submit" className="to-btn primary" disabled={busy || !words.trim()}>
            {t('room.send')}
          </button>
        </form>
      )}
      <ErrorLine t={t} error={error} />
    </div>
  );
}

/** The replies the session in front was asked to give (an item question it raised), in its conversation. */
export function ReplyAsks({ t, session }: { t: T; session: Session }) {
  const asks = useAsks().filter((v) => takesWords(v) && v.who.session === session.id);
  if (!asks.length) return null;
  return (
    <div className="cin reply-asks">
      {asks.map((v) => (
        <ReplyAsk key={v.id} t={t} v={v} />
      ))}
    </div>
  );
}
