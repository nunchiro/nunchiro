// A question answered in the conversation (the core's Reply shape): its option chips and the owner's own words. Never a
// yes, and nothing here dismisses it: the question stays open until it is answered or its task moves on.
import { useState } from 'react';
import type { Boot } from '../api';
import { ErrorLine } from '../errors';
import type { Key, T } from '../i18n';
import type { AskView, Session } from '../types';
import { answerOnce } from '../queue/answer';
import { connectAndAnswer, plain } from '../chat/pending';
import { PLAIN } from '../plainText';
import { takesWords, useAsks } from './asks';
import './reply.css';

export type ReplyAnswer = { type: 'choose'; index: number } | { type: 'choose_with'; index: number; text: string };
/** Sends one answer with `confirmed` (the whole question and every option are on screen here; the core refuses an
 *  off-card answer without it). The parent owns the connection. */
export type SendReply = (item: string, answer: ReplyAnswer) => Promise<unknown>;
const wordsOf = (v: AskView) => ((v.body ?? []) as { type: string; text?: string }[]).flatMap((b) => (b.type === 'text' && b.text ? [b.text] : [])).join('\n');
/** Where the user's answers to task questions are. The core sends the answer's words along only when the user may have to
 *  send them again by hand. */
export function answerLines(t: T, list: AskView[]) {
  return list.filter((v) => v.shape === 'receipt' && v.id.startsWith('answer:')).map((v) => (
    <div key={v.id} role="status" className="reply-ask answer-line">
      <span>{plain(v.title)} · {plain(v.says ?? '')} — {t(`room.answer.${v.bound}` as Key)}</span>
      {wordsOf(v) && <p className="says">{plain(wordsOf(v))}</p>}
    </div>
  ));
}

/** One reply: the core's title, the agent's words apart, a chip per option and a line for the owner's own answer. The
 *  chat and Decisions show the same reply: `answerOnce` lets one of them send. Controls are never `disabled` while a
 *  send is out, so keyboard focus stays where it was when the send fails. */
export function ReplyAsk({ t, v, send }: { t: T; v: AskView; send: SendReply }) {
  const [busy, setBusy] = useState(false);
  const [words, setWords] = useState('');
  const [error, setError] = useState<unknown>(null);
  const chips = v.actions.flatMap((a) => (a.type === 'choose' ? [a] : []));
  const wordsAt = v.actions.flatMap((a) => (a.type === 'words' ? [a.index ?? chips.length] : []))[0] ?? chips.length;
  const go = (answer: ReplyAnswer) => {
    if (busy) return;
    const sent = answerOnce(v.id, () => send(v.id, answer));
    if (!sent) return; // already answered from the other place it is shown
    setBusy(true);
    setError(null);
    sent.catch((e) => (setBusy(false), setError(e)));
  };
  const submit = () => words.trim() && go({ type: 'choose_with', index: wordsAt, text: words.trim() });
  return (
    <div className="reply-ask" role="group" aria-label={plain(v.title)} data-item={v.id} data-reply-ask>
      <b>{plain(v.title)}</b>
      {v.says && <p className="says">{plain(v.says)}</p>}
      {chips.length > 0 && (
        <div className="opts">
          {chips.map((c) => (
            <button key={c.index} type="button" className="to-btn" aria-disabled={busy} onClick={() => go({ type: 'choose', index: c.index })}>
              {plain(c.label)}
            </button>
          ))}
        </div>
      )}
      {v.actions.some((a) => a.type === 'words') && (
        <form className="words" onSubmit={(e) => (e.preventDefault(), submit())}>
          <input {...PLAIN} type="text" value={words} maxLength={500} readOnly={busy} aria-label={t('lead.task.answer')} placeholder={t('lead.task.answer')} onChange={(e) => setWords(e.target.value)} />
          <button type="submit" className="to-btn primary" aria-disabled={busy || !words.trim()}>
            {t('room.send')}
          </button>
        </form>
      )}
      <ErrorLine t={t} error={error} />
    </div>
  );
}

/** The replies the session in front was asked to give (an item question it raised), in its conversation. A session's
 *  own prompt (an agent's question with a free-text row) also takes words, but the composer's docked card answers it
 *  with the guards of `plan()`; showing it here too would offer a second, unguarded answer surface. */
export function ReplyAsks({ t, session, boot }: { t: T; session: Session; boot: Boot }) {
  const asks = useAsks().filter((v) => takesWords(v) && v.who.session === session.id && !session.pending.some((d) => d.id === v.id));
  const lines = answerLines(t, useAsks().filter((v) => v.who.session === session.id));
  if (!asks.length && !lines.length) return null;
  return (
    <div className="cin reply-asks">
      {lines}
      {asks.map((v) => (
        <ReplyAsk key={v.id} t={t} v={v} send={(item, a) => connectAndAnswer(boot, item, a, true)} />
      ))}
    </div>
  );
}
