// Ticket 1002 lane 2 (docs/design/home-chief-of-staff-1120.html frame 2; owner decision 11-20): the Home lead's Outbox
// card. One outward tool call per card, every argument shown (the core refuses any it would not show), bound by the
// core's hash. Send starts a 10 s Undo, as a mail app's undo send; then the core lets the Home lead make exactly that
// call once. Open by hand builds a new message (or event) from the same arguments instead; Discard is No. "New
// recipient" is the core's word (no earlier yes to that domain); the source line is the chief's own and says so.
import { useEffect, useState } from 'react';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import type { Key } from '../i18n';
import type { Answer } from '../queue/answer';
import { age } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision, OutboxEffect, OutboxLine } from '../types';
import { Avatar, hue } from './LeadHead';
import '../notes/notes.css';
import './lead.css';
import './outbox.css';

const DAY_MS = 24 * 60 * 60 * 1000;
const UNDO_MS = 10_000; // outbox.rs UNDO_MS
// Shown in this order; the core refuses any other key (outbox.rs `check`). Bodies go in the text block.
const FIELDS = ['from', 'to', 'cc', 'bcc', 'replyTo', 'subject', 'summary', 'startTime', 'endTime', 'timeZone', 'location', 'calendarId', 'replyThreadId'];
const BODIES = ['body', 'description'];
const HELPER_OPS = new Set(['calendar_create', 'calendar_move', 'reminder_add', 'reminder_complete', 'shortcut_run']);
const BODY_LABELS = new Set(['Body', 'Description', 'Notes', 'Input']);
const opOf = (tool: string) => tool.split('__').pop() ?? tool;
const list = (v: unknown): string[] => (Array.isArray(v) ? v.map(String) : []);
type File = { path: string; text?: string; target?: string; draft?: boolean };
// A command card (outbox.rs `COMMAND`): the exact line Send runs once, and the text of each file it names as the core
// read it, the program's too (it must be text). Files the program opens by itself are not on it, and the card says so.
// No Open by hand.
const files = (v: unknown): File[] => (Array.isArray(v) ? v.filter((f): f is File => typeof f?.path === 'string' && typeof f.text === 'string') : []);

const helperTitle = (op: string, a: Record<string, unknown>, t: T): string => {
  if (op === 'calendar_create') return t('outbox.card.titleEvent', { subject: plain(String(a.summary ?? '')) });
  if (op === 'calendar_move') return t('outbox.card.titleCalendarMove', { subject: plain(String(a.summary ?? a.eventId ?? '')) });
  if (op === 'reminder_add') return t('outbox.card.titleReminderAdd', { title: plain(String(a.title ?? '')) });
  if (op === 'reminder_complete') return t('outbox.card.titleReminderComplete', { title: plain(String(a.title ?? a.reminderId ?? '')) });
  return t('outbox.card.titleShortcutRun', { name: plain(String(a.name ?? '')) });
};

const formatMoney = ([minor, currency]: [number, string]): string => `${(minor / 100).toFixed(2)} ${plain(currency)}`;

const reversibleLabel = (effect: OutboxEffect, t: T): { text: string; warn: boolean } => {
  if (effect.reversible === 'Yes') return { text: t('outbox.effect.reversibleYes'), warn: false };
  if (effect.reversible === 'No') return { text: t('outbox.effect.reversibleNo'), warn: true };
  return { text: t('outbox.effect.reversibleUndo', { n: effect.reversible.Undo }), warn: false };
};

const isBodyLine = (line: OutboxLine) => line.value.includes('\n') || BODY_LABELS.has(line.label);

export function OutboxCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const ask = d.owner?.type === 'outward' ? d.owner : null;
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const [now, setNow] = useState(Date.now());
  const yes = ask?.yes_at;
  useEffect(() => {
    if (!yes) return;
    const id = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(id);
  }, [yes]);
  if (!ask) return null;
  const op = opOf(ask.tool);
  const helper = HELPER_OPS.has(ask.tool);
  const event = op === 'create_event';
  const command = ask.tool === 'Bash';
  const a = ask.args;
  const to = list(a.to);
  const subject = plain(String(a.subject ?? a.summary ?? ''));
  // A command card names every recipient it reaches (the draft's and its flags', `send_command.rs`), not To alone.
  const all = command ? [...to, ...list(a.cc), ...list(a.bcc)] : to;
  const name = plain(all.join(', '));
  const title = helper
    ? helperTitle(op, a, t)
    : command && !all.length
      ? t('outbox.card.titleCommand')
      : event
        ? t('outbox.card.titleEvent', { subject })
        : t(a.replyThreadId || /^re:/i.test(subject) ? 'outbox.card.titleReply' : 'outbox.card.titleMail', { name });
  const kindKey: Key = command ? 'outbox.card.kindCommand' : helper ? 'outbox.card.kindHelper' : event ? 'outbox.card.kindEvent' : 'outbox.card.kindMail';
  const actionKey: Key = command ? 'outbox.card.run' : helper ? 'outbox.card.approve' : event ? 'outbox.card.create' : 'outbox.card.send';
  const left = Math.max(1, Math.ceil((DAY_MS - (Date.now() - d.observed_at)) / 3_600_000));
  const undoLeft = yes ? Math.max(0, Math.ceil((UNDO_MS - (now - yes)) / 1000)) : 0;
  const isNew = (addr: string) => !!ask.new_domains?.includes(addr.split('@').pop()?.toLowerCase() ?? '');
  const send = async (answer: Answer) => {
    setErr('');
    setBusy(true);
    try {
      await onAnswer(d, answer, answer.type !== 'deny');
    } catch (e) {
      setErr(rawError(e));
    }
    setBusy(false);
  };
  const value = (v: unknown) => {
    if (Array.isArray(v))
      return list(v).map((addr, i) => (
        <span key={i} className="obx-addr">
          {i > 0 && ', '}
          {plain(addr)}
          {isNew(addr) && <span className="obx-new">{t('outbox.card.newRecipient')}</span>}
        </span>
      ));
    return plain(String(v));
  };
  const body = BODIES.map((k) => a[k]).find((v) => typeof v === 'string') as string | undefined;
  const structuredLines = helper ? (ask.lines ?? []) : [];
  const fieldLines = structuredLines.filter((l) => !isBodyLine(l));
  const bodyLines = structuredLines.filter(isBodyLine);
  const rev = ask.effect ? reversibleLabel(ask.effect, t) : null;
  return (
    <div className="deccard hosted mcard rcard obx" role="group" aria-label={title} data-item={d.id} data-outbox={op}>
      <div className="mc-head">
        <Avatar letter={ask.from} label={ask.from} c={hue(ask.from)} face={null} small />
        <b>{title}</b>
        <span className="obx-kind">{t(kindKey)}</span>
      </div>
      {command && (
        <>
          <dl className="obx-fields">
            <div className="obx-row">
              <dt>{t('outbox.field.command')}</dt>
              <dd>
                <code>{plain(String(a.command ?? ''))}</code>
              </dd>
            </div>
          </dl>
          {files(a.files).map((f, i) => (
            <div key={`${i}:${f.path}`}>
              <p className="obx-why obx-file">
                {/* A program named by a package manager's link shows the file the link runs. */}
                {f.target ? t('outbox.card.program', { path: plain(f.path), target: plain(f.target) }) : t(f.draft ? 'outbox.card.draftFile' : 'outbox.card.file', { path: plain(f.path) })}
              </p>
              <div className="obx-body" tabIndex={0}>
                {plain(f.text ?? '')}
              </div>
              <p className="obx-why">{t('outbox.card.lines', { n: plain(f.text ?? '').split('\n').length })}</p>
            </div>
          ))}
          <p className="obx-why">{t('outbox.card.filesOnly')}</p>
        </>
      )}
      {helper ? (
        <>
          {fieldLines.length > 0 && (
            <dl className="obx-fields">
              {fieldLines.map((line, i) => (
                <div key={`${i}:${line.label}`} className="obx-row">
                  <dt>{plain(line.label)}</dt>
                  <dd>{plain(line.value)}</dd>
                </div>
              ))}
            </dl>
          )}
          {bodyLines.map((line, i) => (
            <div key={`${i}:${line.label}`}>
              <p className="obx-why">{plain(line.label)}</p>
              <div className="obx-body" tabIndex={0}>
                {plain(line.value)}
              </div>
              <p className="obx-why">{t('outbox.card.lines', { n: plain(line.value).split('\n').length })}</p>
            </div>
          ))}
        </>
      ) : (
        <>
          <dl className="obx-fields">
            {FIELDS.filter((k) => k in a).map((k) => (
              <div key={k} className="obx-row">
                <dt>{t(`outbox.field.${k}` as Key)}</dt>
                <dd>{value(a[k])}</dd>
              </div>
            ))}
            {Array.isArray(a.headers) && (
              <div className="obx-row">
                <dt>{t('outbox.field.headers')}</dt>
                <dd>{list(a.headers).map((h, i) => <div key={i}>{plain(h)}</div>)}</dd>
              </div>
            )}
          </dl>
          {!command && body && (
            <>
              {/* Fable lane 2 review S3: the box shows its scrollbar and how long the text is, so a short first screen never
                  reads as the whole mail. */}
              <div className="obx-body" tabIndex={0}>
                {plain(body)}
              </div>
              <p className="obx-why">{t('outbox.card.lines', { n: plain(body).split('\n').length })}</p>
            </>
          )}
        </>
      )}
      {ask.effect && rev && (
        <div className="obx-effect" data-effect-target={ask.effect.target}>
          <span className={rev.warn ? 'obx-rev obx-rev-no' : 'obx-rev'}>{rev.text}</span>
          <span className="obx-target" title={t('outbox.effect.target')}>
            {plain(ask.effect.target)}
          </span>
          {ask.effect.money && (
            <span className="obx-money" data-effect-money="true">
              {t('outbox.effect.money')} {formatMoney(ask.effect.money)}
            </span>
          )}
        </div>
      )}
      <p className="obx-why">
        {[ask.source && t('outbox.card.source', { source: plain(ask.source) }), age(t, Date.now() - d.observed_at), t('outbox.card.expires', { n: left })].filter(Boolean).join(' · ')}
      </p>
      <ErrorLine t={t} error={err} className="dc-hint err" />
      <div className="dc-btns mc-btns">
        {yes ? (
          <>
            <span className="obx-sending" role="status">
              {t('outbox.card.sending', { n: undoLeft })}
            </span>
            <button type="button" className="b y" data-act="undo-outbox" disabled={busy || undoLeft === 0} onClick={() => void send({ type: 'deny' })}>
              {t('outbox.card.undo')}
            </button>
          </>
        ) : (
          <>
            <button type="button" className="b y" data-act="send-outbox" aria-label={`${t(actionKey)} · ${title}`} disabled={busy} onClick={() => void send({ type: 'allow_once' })}>
              {t(actionKey)}
            </button>
            {!command && !helper && (
              <button type="button" className="b" data-act="open-outbox" disabled={busy} onClick={() => void send({ type: 'choose', index: 1 })}>
                {t(event ? 'outbox.card.openCalendar' : 'outbox.card.open')}
              </button>
            )}
            <button type="button" className="b" data-act="discard" disabled={busy} onClick={() => void send({ type: 'deny' })}>
              {t('outbox.card.discard')}
            </button>
          </>
        )}
      </div>
    </div>
  );
}
